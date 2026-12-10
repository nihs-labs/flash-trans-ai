//! SPEC-017 §6.8 (app side): a debug build may take the dictionary pack from a
//! local pack server (`http://127.0.0.1`); the release rule is unchanged.
//! Every network call here goes to a server on 127.0.0.1 with a random port.

mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use flashtrans_ai_lib::models::{
    BUILTIN_CATALOG, Catalog, CatalogFetcher, FetcherConfig, ModelKind, ModelState, ModelStore,
    NetPolicy, StoreConfig, SyncOutcome, dev_catalog_hosts,
};
use flashtrans_ai_lib::net::HostPolicy;
use flashtrans_protocol::{CatalogSigner, TrustedKey};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

const PACK_BASE: &str = "http://127.0.0.1:8788";

fn builtin() -> Catalog {
    Catalog::parse(BUILTIN_CATALOG, NetPolicy::default())
        .unwrap()
        .0
}

/// `Catalog::parse` reads schema 2; the online envelope is schema 3 + `kind` (SPEC-056).
fn v2(json: &str) -> String {
    json.replace("\"kind\":\"model-catalog\",", "")
        .replace("\"kind\":\"model-catalog\"", "")
        .replace("\"schema\":3", "\"schema\":2")
}

fn builtin_hosts() -> Vec<String> {
    builtin().hosts.allowed().to_vec()
}

fn signer() -> CatalogSigner {
    CatalogSigner::from_seed("test", &[42; 32])
}

fn keys() -> Vec<TrustedKey> {
    vec![signer().trusted_key()]
}

fn file_json(path: &str, bytes: &[u8], urls: &[String]) -> Value {
    json!({ "path": path, "size": bytes.len(), "sha256": sha256_hex(bytes), "urls": urls })
}

fn dict_entry(id: &str, files: Vec<Value>) -> Value {
    json!({
        "id": id, "version": "dev-1", "name": "Dev dictionary", "kind": "dictionary",
        "runtime": "sqlite", "languages": ["ja", "vi", "en"], "ram_required_mb": 256,
        "tiers": ["tiny", "lite", "standard", "plus", "max"],
        "license": "CC-BY-SA-4.0", "commercial_use": true, "status": "active",
        "files": files,
    })
}

fn pack_files(urls: bool) -> Vec<Value> {
    ["dict.sqlite", "unidic/dict.trie", "LICENSES/NOTICE.txt"]
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let urls = if urls {
                vec![format!("{PACK_BASE}/{p}")]
            } else {
                vec![]
            };
            file_json(p, &data(i as u64 + 1, 2048), &urls)
        })
        .collect()
}

/// A translate model with a valid https URL on a built-in host.
fn other_model() -> Value {
    let host = builtin_hosts()[0].clone();
    json!({
        "id": "other", "version": "1", "name": "Other", "kind": "translate",
        "runtime": "llama.cpp", "languages": ["vi", "en"], "ram_required_mb": 100,
        "license": "Apache-2.0", "commercial_use": true,
        "files": [file_json("m.bin", b"abc", &[format!("https://{host}/m.bin")])],
    })
}

fn payload_json(version: u64, allowed: &[&str], models: Vec<Value>) -> String {
    json!({
        "schema": 3, "kind": "model-catalog", "catalog_version": version, "allowed_hosts": allowed, "models": models,
    })
    .to_string()
}

fn envelope_json(version: u64, allowed: &[&str], models: Vec<Value>) -> String {
    let payload = payload_json(version, allowed, models);
    serde_json::to_string(&signer().sign(payload.as_bytes())).unwrap()
}

/// What `decode` does with the payload: the warnings of the parse under the
/// ceiling `dev_catalog_hosts(builtin, debug)` gives.
fn parse_warnings(payload: &str, debug: bool) -> (Catalog, Vec<String>) {
    let (hosts, net) = dev_catalog_hosts(&builtin_hosts(), debug);
    Catalog::parse_with_ceiling(&v2(payload), net, Some(&hosts)).unwrap()
}

// ---------------------------------------------------------------- catalog server

struct Api {
    base: String,
}

impl Api {
    async fn start(body: String) -> Self {
        let state = Arc::new(Mutex::new(body));
        async fn serve(State(s): State<Arc<Mutex<String>>>) -> Response {
            let body = s.lock().unwrap().clone();
            ([(header::CONTENT_TYPE, "application/json")], body).into_response()
        }
        let app = Router::new()
            .route("/catalog.signed.json", axum::routing::get(serve))
            .fallback(|| async { StatusCode::NOT_FOUND })
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            base: format!("http://127.0.0.1:{port}"),
        }
    }
}

struct Sync {
    _dir: TempDir,
    cache: PathBuf,
    config: FetcherConfig,
    fetcher: CatalogFetcher,
}

/// Builds a fetcher the way `open_model_store` does, with `debug` deciding the policy.
async fn syncer(body: String, debug: bool) -> Sync {
    let api = Api::start(body).await;
    let dir = TempDir::new().unwrap();
    let cache = dir.path().join("catalog.signed.json");
    let b = builtin();
    let (hosts, net) = dev_catalog_hosts(&b.hosts.allowed(), debug);
    let mut config = FetcherConfig::new(&api.base, keys(), cache.clone(), hosts);
    config.net = net;
    config.timeout = Duration::from_secs(2);
    Sync {
        _dir: dir,
        cache,
        fetcher: CatalogFetcher::new(config.clone(), b.version),
        config,
    }
}

// ---------------------------------------------------------------- AC-017-25..28

#[tokio::test]
async fn ac_017_25_debug_accepts_a_dictionary_pack_on_loopback() {
    let version = builtin().version + 1;
    let models = vec![dict_entry("ja-dict-dev-aaaaaaaa", pack_files(true))];
    let (_, warnings) =
        parse_warnings(&payload_json(version, &["127.0.0.1"], models.clone()), true);
    assert!(warnings.is_empty(), "{warnings:#?}");
    let body = envelope_json(version, &["127.0.0.1"], models);
    let s = syncer(body, true).await;
    let SyncOutcome::Updated(c) = s.fetcher.sync(true).await else {
        panic!("the catalog should be accepted");
    };
    assert_eq!(c.version, version);
    let e = c.get("ja-dict-dev-aaaaaaaa").expect("dictionary entry");
    assert_eq!(e.kind, ModelKind::Dictionary);
    assert_eq!(e.files.len(), 3);
    for f in &e.files {
        assert_eq!(f.urls, vec![format!("{PACK_BASE}/{}", f.path)]);
    }
    assert!(c.hosts.allowed().iter().any(|h| h == "127.0.0.1"));
    assert!(s.cache.exists());
}

#[tokio::test]
async fn ac_017_26_debug_still_drops_localhost_and_lan_hosts() {
    let version = builtin().version + 1;
    let mut files = pack_files(true);
    files.push(file_json(
        "extra1.bin",
        b"x",
        &["http://localhost:8788/x".to_string()],
    ));
    files.push(file_json(
        "extra2.bin",
        b"y",
        &["https://192.168.1.10/y".to_string()],
    ));
    let hf = builtin_hosts()[0].clone();
    let allowed = ["127.0.0.1", "localhost", "192.168.1.10", hf.as_str()];
    let models = vec![dict_entry("ja-dict-dev-bbbbbbbb", files), other_model()];
    // One warning per dropped host and per dropped URL, then one for the entry.
    let (_, warnings) = parse_warnings(&payload_json(version, &allowed, models.clone()), true);
    let count = |needle: &str| warnings.iter().filter(|w| w.contains(needle)).count();
    assert_eq!(count("is not allowed by the app"), 2, "{warnings:#?}");
    assert_eq!(count("host localhost is not allowed"), 1, "{warnings:#?}");
    assert_eq!(
        count("host 192.168.1.10 is not allowed"),
        1,
        "{warnings:#?}"
    );
    assert_eq!(count("http://localhost:8788/x"), 1, "{warnings:#?}");
    assert_eq!(count("https://192.168.1.10/y"), 1, "{warnings:#?}");
    assert_eq!(count("ja-dict-dev-bbbbbbbb"), 3, "{warnings:#?}");
    assert_eq!(warnings.len(), 5, "{warnings:#?}");
    let body = envelope_json(version, &allowed, models);
    let s = syncer(body, true).await;
    let SyncOutcome::Updated(c) = s.fetcher.sync(true).await else {
        panic!("the catalog should be accepted");
    };
    // Files without any URL left make the entry invalid, so it is dropped.
    assert!(c.get("ja-dict-dev-bbbbbbbb").is_none());
    assert!(c.get("other").is_some());
    for h in ["localhost", "192.168.1.10"] {
        assert!(!c.hosts.allowed().iter().any(|a| a == h), "{h}");
    }
}

#[tokio::test]
async fn ac_017_27_release_rejects_the_whole_envelope_with_http_urls() {
    let version = builtin().version + 1;
    let body = envelope_json(
        version,
        &["127.0.0.1"],
        vec![dict_entry("ja-dict-dev-aaaaaaaa", pack_files(true))],
    );
    let s = syncer(body, false).await;
    match s.fetcher.sync(true).await {
        SyncOutcome::Unavailable(why) => {
            assert!(why.contains("invalid catalog"), "{why}");
            assert!(why.contains("not an https url"), "{why}");
        }
        other => panic!("expected Unavailable, got {other:?}"),
    }
    assert!(!s.cache.exists());
    // The catalog in use and its version stay the built-in ones.
    let (c, _) = CatalogFetcher::load_initial(&s.config, builtin());
    assert_eq!(c.version, builtin().version);
    assert!(c.models.iter().all(|m| m.kind != ModelKind::Dictionary));
    assert!(!c.hosts.allowed().iter().any(|h| h == "127.0.0.1"));
    // The same envelope is refused again: nothing was applied or remembered.
    assert!(matches!(
        s.fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
}

#[tokio::test]
async fn ac_017_28_release_keeps_the_host_ceiling_for_https_loopback() {
    let version = builtin().version + 1;
    let files: Vec<Value> = ["dict.sqlite", "unidic/dict.trie", "LICENSES/NOTICE.txt"]
        .iter()
        .map(|p| file_json(p, b"zz", &[format!("https://127.0.0.1:8788/{p}")]))
        .collect();
    let models = vec![dict_entry("ja-dict-dev-cccccccc", files)];
    let (_, warnings) = parse_warnings(
        &payload_json(version, &["127.0.0.1"], models.clone()),
        false,
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("host 127.0.0.1 is not allowed by the app")),
        "{warnings:#?}"
    );
    let body = envelope_json(version, &["127.0.0.1"], models);
    let s = syncer(body, false).await;
    let SyncOutcome::Updated(c) = s.fetcher.sync(true).await else {
        panic!("the envelope is valid and should be accepted");
    };
    assert!(c.get("ja-dict-dev-cccccccc").is_none());
    assert!(!c.hosts.allowed().iter().any(|h| h == "127.0.0.1"));
}

// ---------------------------------------------------------------- AC-017-29, 30

struct Pack {
    _dir: TempDir,
    root: PathBuf,
    server: FakeServer,
    catalog: Catalog,
}

async fn pack() -> Pack {
    let server = FakeServer::start(ServerConfig::default()).await;
    let contents: [(&str, &str, Vec<u8>); 3] = [
        ("dict.sqlite", "dict-sqlite", data(1, 3000)),
        ("unidic/dict.trie", "dict-trie", data(2, 2000)),
        ("LICENSES/NOTICE.txt", "notice", data(3, 500)),
    ];
    let files: Vec<Value> = contents
        .iter()
        .map(|(path, name, bytes)| file_json(path, bytes, &[server.add(name, bytes.clone())]))
        .collect();
    let json = json!({
        "schema": 3, "kind": "model-catalog", "catalog_version": 5, "allowed_hosts": ["127.0.0.1"],
        "models": [dict_entry("ja-dict-dev-dddddddd", files)],
    })
    .to_string();
    let (catalog, warnings) = Catalog::parse(
        &v2(&json),
        NetPolicy {
            allow_loopback_http: true,
        },
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let dir = TempDir::new().unwrap();
    Pack {
        root: dir.path().join("models"),
        _dir: dir,
        server,
        catalog,
    }
}

fn open(p: &Pack, debug: bool) -> ModelStore {
    let (hosts, net) = dev_catalog_hosts(&builtin_hosts(), debug);
    let mut config = StoreConfig::new(&p.root);
    config.retry = fast_retry();
    config.download_hosts = Some(HostPolicy::new(hosts, net));
    ModelStore::open(
        p.catalog.clone(),
        Arc::new(FakeSystem::roomy()),
        Arc::new(Recorder::default()),
        config,
    )
    .unwrap()
}

fn any_part_file(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let path = e.path();
        path.to_string_lossy().ends_with(".part") || any_part_file(&path)
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_017_29_debug_downloads_the_pack_from_loopback() {
    let p = pack().await;
    let store = open(&p, true);
    store.download("ja-dict-dev-dddddddd").unwrap();
    wait_installed(&store, "ja-dict-dev-dddddddd").await;

    let dir = p.root.join("ja-dict-dev-dddddddd");
    assert_eq!(
        std::fs::read(dir.join("dict.sqlite")).unwrap(),
        data(1, 3000)
    );
    assert_eq!(
        std::fs::read(dir.join("unidic/dict.trie")).unwrap(),
        data(2, 2000)
    );
    assert_eq!(
        std::fs::read(dir.join("LICENSES/NOTICE.txt")).unwrap(),
        data(3, 500)
    );
    let (entry, path) = store
        .active_installed(ModelKind::Dictionary)
        .expect("dictionary is active");
    assert_eq!(entry.id, "ja-dict-dev-dddddddd");
    assert_eq!(path, dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_017_30_release_refuses_the_pack_host_without_any_request() {
    let p = pack().await;
    let store = open(&p, false);
    store.download("ja-dict-dev-dddddddd").unwrap();
    let state = wait_for(&store, "ja-dict-dev-dddddddd", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;
    let ModelState::Failed { error } = state else {
        panic!("expected failed, got {state:?}");
    };
    let text = format!("{error} {error:?}").to_ascii_lowercase();
    assert!(text.contains("127.0.0.1"), "{text}");
    assert!(
        text.contains("not allowed") || text.contains("notallowed"),
        "{text}"
    );
    assert_eq!(p.server.request_count(), 0);
    assert!(!any_part_file(&p.root));
}

// ---------------------------------------------------------------- AC-017-31

/// Source of `path` without its `#[cfg(test)]` module.
fn production_source(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    match text.find("#[cfg(test)]") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
}

#[test]
fn ac_017_31_one_call_decides_every_dev_host_rule() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

    // The loopback literal lives in one place under `src/models/`.
    let mut holders = Vec::new();
    for entry in std::fs::read_dir(src.join("models")).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "rs")
            && production_source(&path).contains("127.0.0.1")
        {
            holders.push(path.file_name().unwrap().to_string_lossy().to_string());
        }
    }
    assert_eq!(holders, vec!["dev_hosts.rs".to_string()]);
    let hosts_src = production_source(&src.join("models/dev_hosts.rs"));
    assert_eq!(hosts_src.matches("127.0.0.1").count(), 1, "one const");

    // `open_model_store` calls it once and feeds all three consumers from it.
    let lib = std::fs::read_to_string(src.join("lib.rs")).unwrap();
    let start = lib.find("fn open_model_store").unwrap();
    let body = &lib[start..start + lib[start..].find("\n}\n").unwrap()];
    assert_eq!(
        body.matches("dev_catalog_hosts(").count(),
        1,
        "exactly one call"
    );
    assert!(body.contains("cfg!(debug_assertions)"));
    assert!(body.contains("hosts.clone()"), "ceiling from the call");
    assert!(
        body.contains("fetcher_config.net = net"),
        "net from the call"
    );
    assert!(
        body.contains("HostPolicy::new(hosts, net)"),
        "download hosts from the call"
    );
    assert!(!body.contains("127.0.0.1"));
}
