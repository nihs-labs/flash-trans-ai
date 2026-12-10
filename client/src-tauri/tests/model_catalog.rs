//! Integration tests for SPEC-017 (app side): signed catalog from the server,
//! several sources per file, model lifecycle, sync before download.

mod support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use flashtrans_ai_lib::models::{
    Catalog, CatalogFetcher, FetcherConfig, ModelError, ModelKind, ModelState, ModelStatus,
    ModelStore, NetPolicy, StoreConfig, SyncOutcome,
};
use flashtrans_protocol::{CatalogSigner, SignedCatalog, TrustedKey};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

const KB: usize = 1024;

// ---------------------------------------------------------------- catalog server

#[derive(Clone)]
enum Answer {
    Envelope(String, u64),
    Status(u16),
}

#[derive(Default, Clone, Debug)]
struct SeenRequest {
    query: Option<String>,
    if_none_match: Option<String>,
    cookie: bool,
    header_names: Vec<String>,
}

struct CatState {
    answer: Mutex<Answer>,
    delay: Mutex<Duration>,
    seen: Mutex<Vec<SeenRequest>>,
    count: AtomicUsize,
}

struct CatalogServer {
    base: String,
    state: Arc<CatState>,
}

impl CatalogServer {
    async fn start(answer: Answer) -> Self {
        let state = Arc::new(CatState {
            answer: Mutex::new(answer),
            delay: Mutex::new(Duration::ZERO),
            seen: Mutex::new(Vec::new()),
            count: AtomicUsize::new(0),
        });
        let app = Router::new()
            .route("/catalog.signed.json", axum::routing::get(serve_catalog))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            state,
        }
    }

    fn set(&self, answer: Answer) {
        *self.state.answer.lock().unwrap() = answer;
    }

    fn delay(&self, d: Duration) {
        *self.state.delay.lock().unwrap() = d;
    }

    fn requests(&self) -> usize {
        self.state.count.load(Ordering::SeqCst)
    }

    fn seen(&self) -> Vec<SeenRequest> {
        self.state.seen.lock().unwrap().clone()
    }
}

async fn serve_catalog(
    State(s): State<Arc<CatState>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    s.count.fetch_add(1, Ordering::SeqCst);
    let delay = *s.delay.lock().unwrap();
    tokio::time::sleep(delay).await;
    let inm = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    s.seen.lock().unwrap().push(SeenRequest {
        query,
        if_none_match: inm.clone(),
        cookie: headers.contains_key(header::COOKIE),
        header_names: headers.keys().map(|k| k.as_str().to_string()).collect(),
    });
    match s.answer.lock().unwrap().clone() {
        Answer::Status(code) => StatusCode::from_u16(code).unwrap().into_response(),
        Answer::Envelope(body, version) => {
            let etag = format!("\"{version}\"");
            if inm.as_deref() == Some(etag.as_str()) {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            ([(header::ETAG, etag)], body).into_response()
        }
    }
}

// ---------------------------------------------------------------- builders

fn signer() -> CatalogSigner {
    CatalogSigner::from_seed("test", &[42; 32])
}

fn keys() -> Vec<TrustedKey> {
    vec![signer().trusted_key()]
}

/// A schema-2 model: `files` = (path, urls, bytes).
fn model(id: &str, files: &[(&str, Vec<String>, &[u8])]) -> Value {
    json!({
        "id": id, "version": "1", "name": format!("Model {id}"), "kind": "translate",
        "runtime": "llama.cpp", "languages": ["vi", "en"], "ram_required_mb": 100,
        "license": "Apache-2.0", "commercial_use": true,
        "files": files.iter().map(|(path, urls, bytes)| json!({
            "path": path, "urls": urls, "size": bytes.len(), "sha256": sha256_hex(bytes),
        })).collect::<Vec<_>>(),
    })
}

fn with_status(mut m: Value, status: &str, replaced_by: Option<&str>) -> Value {
    m["status"] = json!(status);
    if let Some(r) = replaced_by {
        m["replaced_by"] = json!(r);
    }
    m
}

/// The online envelope payload: schema 3 + `kind` (SPEC-056 AC-056-11, 72).
fn online(json: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(json) else {
        return json.to_string();
    };
    if v["schema"] == 2 {
        v["schema"] = json!(3);
        v["kind"] = json!("model-catalog");
    }
    v.to_string()
}

fn catalog_json(version: u64, models: &[Value]) -> String {
    json!({
        "schema": 2, "catalog_version": version, "allowed_hosts": ["127.0.0.1"], "models": models,
    })
    .to_string()
}

fn envelope(version: u64, models: &[Value]) -> Answer {
    let env = signer().sign(online(&catalog_json(version, models)).as_bytes());
    Answer::Envelope(serde_json::to_string(&env).unwrap(), version)
}

fn net() -> NetPolicy {
    NetPolicy {
        allow_loopback_http: true,
    }
}

fn parse(json: &str) -> Catalog {
    let (c, warnings) = Catalog::parse(json, net()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    c
}

struct Env {
    _dir: TempDir,
    root: PathBuf,
    files: FakeServer,
    api: CatalogServer,
    events: Arc<Recorder>,
}

async fn env() -> Env {
    let dir = TempDir::new().unwrap();
    Env {
        root: dir.path().join("models"),
        _dir: dir,
        files: FakeServer::start(ServerConfig::default()).await,
        api: CatalogServer::start(Answer::Status(404)).await,
        events: Arc::new(Recorder::default()),
    }
}

impl Env {
    fn fetcher_config(&self) -> FetcherConfig {
        let mut c = FetcherConfig::new(
            &self.api.base,
            keys(),
            self.root.join("catalog.signed.json"),
            vec!["127.0.0.1".into()],
        );
        c.net = net();
        c.timeout = Duration::from_secs(2);
        c
    }

    fn fetcher(&self, current: u64) -> Arc<CatalogFetcher> {
        Arc::new(CatalogFetcher::new(self.fetcher_config(), current))
    }

    fn open(&self, catalog: Catalog, tweak: impl FnOnce(&mut StoreConfig)) -> ModelStore {
        std::fs::create_dir_all(&self.root).unwrap();
        let mut config = StoreConfig::new(&self.root);
        config.retry = fast_retry();
        tweak(&mut config);
        ModelStore::open(
            catalog,
            Arc::new(FakeSystem::roomy()),
            self.events.clone(),
            config,
        )
        .unwrap()
    }

    /// Serves `bytes` and returns its URL.
    fn serve(&self, name: &str, bytes: &[u8]) -> String {
        self.files.add(name, bytes.to_vec())
    }

    fn missing(&self, name: &str) -> String {
        format!("{}/f/missing-{name}", self.files.base)
    }
}

fn view_status(store: &ModelStore, id: &str) -> Option<(ModelStatus, Option<String>)> {
    store
        .list()
        .into_iter()
        .find(|v| v.id == id)
        .map(|v| (v.status, v.replaced_by))
}

fn write_part(root: &Path, id: &str, path: &str, bytes: &[u8]) {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{path}.part")), bytes).unwrap();
}

// ---------------------------------------------------------------- 4.3 fetching

#[tokio::test]
async fn ac_017_11_fetches_verifies_caches_and_applies_newer_catalog() {
    let e = env().await;
    let a = data(1, KB);
    let b = data(2, KB);
    let a_url = e.serve("a.bin", &a);
    let b_url = e.serve("b.bin", &b);
    let local = parse(&catalog_json(
        1,
        &[model("a", &[("m.bin", vec![a_url.clone()], &a)])],
    ));
    let store = e.open(local, |_| {});
    let fetcher = e.fetcher(1);

    e.api.set(envelope(
        2,
        &[
            model("a", &[("m.bin", vec![a_url], &a)]),
            model("b", &[("m.bin", vec![b_url], &b)]),
        ],
    ));
    let SyncOutcome::Updated(catalog) = fetcher.sync(true).await else {
        panic!("expected a newer catalog");
    };
    assert_eq!(catalog.version, 2);
    store.apply_catalog(catalog);
    assert!(view_status(&store, "b").is_some());
    assert_eq!(e.events.catalog_changes.load(Ordering::SeqCst), 1);
    assert!(e.root.join("catalog.signed.json").is_file(), "cached");

    // Second sync: ETag matches → 304 → nothing to apply.
    assert!(matches!(fetcher.sync(true).await, SyncOutcome::UpToDate));
    let seen = e.api.seen();
    assert_eq!(seen[0].if_none_match.as_deref(), Some("\"1\""));
    assert_eq!(seen[1].if_none_match.as_deref(), Some("\"2\""));
    // No identifying data: no query string, no cookie, only generic headers.
    for r in &seen {
        assert_eq!(r.query, None);
        assert!(!r.cookie);
        for h in &r.header_names {
            assert!(
                [
                    "host",
                    "user-agent",
                    "accept",
                    "if-none-match",
                    "accept-encoding"
                ]
                .contains(&h.as_str()),
                "unexpected header {h}"
            );
        }
    }
}

/// SPEC-057 AC-057-15: the Store build turns the app update check off but the catalog (and content) sync, which only
/// moves data, works as before: the fetcher takes the same API base from the same config.
#[tokio::test]
async fn ac_057_15_store_build_still_syncs_the_catalog() {
    use flashtrans_ai_lib::distribution::Distribution;
    use flashtrans_ai_lib::update::UpdateConfig;
    let e = env().await;
    let a = data(1, KB);
    let a_url = e.serve("a.bin", &a);
    let cfg = UpdateConfig::new(&e.api.base, "1.3.0", true).with_distribution(Distribution::Store);
    assert!(
        cfg.store_managed && !cfg.enabled,
        "the app update check is off"
    );
    std::fs::create_dir_all(&e.root).unwrap();
    // The same construction as `open_model_store` in lib.rs.
    let mut fc = FetcherConfig::new(
        &cfg.api_base,
        keys(),
        e.root.join("catalog.signed.json"),
        vec!["127.0.0.1".into()],
    );
    fc.net = net();
    fc.timeout = Duration::from_secs(2);
    let fetcher = CatalogFetcher::new(fc, 1);
    assert!(fetcher.enabled());
    e.api
        .set(envelope(2, &[model("a", &[("m.bin", vec![a_url], &a)])]));
    let SyncOutcome::Updated(catalog) = fetcher.sync(true).await else {
        panic!("the Store build must still receive a newer catalog");
    };
    assert_eq!(catalog.version, 2);
    assert!(e.root.join("catalog.signed.json").is_file(), "cached");
}

#[tokio::test]
async fn ac_017_11_server_errors_keep_the_current_catalog() {
    let e = env().await;
    let fetcher = e.fetcher(1);
    e.api.set(Answer::Status(500));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));

    let mut down = e.fetcher_config();
    down.api_base = "http://127.0.0.1:9".into(); // nothing listens there
    let fetcher = CatalogFetcher::new(down, 1);
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
    assert!(!e.root.join("catalog.signed.json").exists());
}

#[tokio::test]
async fn ac_017_12_rejects_bad_signatures_rollbacks_oversize_and_foreign_hosts() {
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let good = || model("a", &[("m.bin", vec![url.clone()], &a)]);
    let fetcher = e.fetcher(5);

    // Signed by another key.
    let other = CatalogSigner::from_seed("test", &[7; 32]);
    let env_other = other.sign(catalog_json(6, &[good()]).as_bytes());
    e.api.set(Answer::Envelope(
        serde_json::to_string(&env_other).unwrap(),
        6,
    ));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));

    // Unknown key id.
    let unknown = CatalogSigner::from_seed("nope", &[42; 32]);
    let env_unknown = unknown.sign(catalog_json(6, &[good()]).as_bytes());
    e.api.set(Answer::Envelope(
        serde_json::to_string(&env_unknown).unwrap(),
        6,
    ));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));

    // Not an envelope at all.
    e.api.set(Answer::Envelope("{\"hello\":1}".into(), 6));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));

    // Older / same version: never go backwards.
    e.api.set(envelope(4, &[good()]));
    assert!(matches!(fetcher.sync(true).await, SyncOutcome::UpToDate));
    e.api.set(envelope(5, &[good()]));
    assert!(matches!(fetcher.sync(true).await, SyncOutcome::UpToDate));

    // Larger than 1MB.
    let big = SignedCatalog {
        key_id: "test".into(),
        payload: "A".repeat(1024 * 1024 + 10),
        signature: String::new(),
    };
    e.api
        .set(Answer::Envelope(serde_json::to_string(&big).unwrap(), 6));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
    assert!(!e.root.join("catalog.signed.json").exists());

    // Hosts beyond the built-in allow-list are dropped even if the catalog allows them.
    let json = json!({
        "schema": 2, "catalog_version": 6, "allowed_hosts": ["127.0.0.1", "evil.example"],
        "models": [
            good(),
            model("evil", &[("m.bin", vec!["https://evil.example/m.bin".to_string()], &a)]),
            model("mixed", &[("m.bin", vec!["https://evil.example/m.bin".to_string(), url.clone()], &a)]),
        ],
    })
    .to_string();
    let env_hosts = signer().sign(online(&json).as_bytes());
    e.api.set(Answer::Envelope(
        serde_json::to_string(&env_hosts).unwrap(),
        6,
    ));
    let SyncOutcome::Updated(c) = fetcher.sync(true).await else {
        panic!("valid catalog expected");
    };
    assert!(c.get("evil").is_none());
    assert_eq!(c.get("mixed").unwrap().files[0].urls, vec![url.clone()]);
    assert!(c.hosts.check("https://evil.example/x").is_err());
}

#[tokio::test]
async fn ac_017_13_startup_uses_verified_newer_cache_else_builtin() {
    let e = env().await;
    std::fs::create_dir_all(&e.root).unwrap();
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let builtin = || {
        parse(&catalog_json(
            1,
            &[model("a", &[("m.bin", vec![url.clone()], &a)])],
        ))
    };
    let config = e.fetcher_config();

    // No cache → built-in.
    let (c, _) = CatalogFetcher::load_initial(&config, builtin());
    assert_eq!(c.version, 1);

    // Valid newer cache → cache.
    e.api.set(envelope(
        3,
        &[model("b", &[("m.bin", vec![url.clone()], &a)])],
    ));
    assert!(matches!(
        e.fetcher(1).sync(true).await,
        SyncOutcome::Updated(_)
    ));
    let (c, warnings) = CatalogFetcher::load_initial(&config, builtin());
    assert_eq!(c.version, 3);
    assert!(c.get("b").is_some());
    assert!(warnings.is_empty());

    // No trusted key → online catalog ignored entirely.
    let mut no_keys = config.clone();
    no_keys.keys.clear();
    let (c, _) = CatalogFetcher::load_initial(&no_keys, builtin());
    assert_eq!(c.version, 1);
    assert!(!CatalogFetcher::new(no_keys, 1).enabled());

    // Tampered cache → built-in with a warning.
    let mut env: SignedCatalog =
        serde_json::from_slice(&std::fs::read(&config.cache_path).unwrap()).unwrap();
    env.signature = env.payload.chars().rev().take(88).collect();
    std::fs::write(&config.cache_path, serde_json::to_vec(&env).unwrap()).unwrap();
    let (c, warnings) = CatalogFetcher::load_initial(&config, builtin());
    assert_eq!(c.version, 1);
    assert_eq!(warnings.len(), 1);

    // Garbage cache → built-in.
    std::fs::write(&config.cache_path, b"not json").unwrap();
    let (c, _) = CatalogFetcher::load_initial(&config, builtin());
    assert_eq!(c.version, 1);
}

#[test]
fn ac_017_14_reads_schema_1_and_schema_2() {
    let sha = "a".repeat(64);
    let v1 = json!({ "schema": 1, "allowed_hosts": ["hf.co"], "models": [{
        "id": "old", "version": "1", "name": "Old", "kind": "ocr", "runtime": "onnx",
        "languages": ["en"], "ram_required_mb": 1, "license": "MIT", "commercial_use": true,
        "files": [{ "path": "a.bin", "url": "https://hf.co/a", "size": 1, "sha256": sha }]
    }]})
    .to_string();
    let c = parse(&v1);
    assert_eq!(c.version, 0);
    let m = c.get("old").unwrap();
    assert_eq!(m.files[0].urls, vec!["https://hf.co/a".to_string()]);
    assert_eq!(m.status, ModelStatus::Active);

    let v2 = json!({ "schema": 2, "catalog_version": 9, "allowed_hosts": ["hf.co"], "models": [{
        "id": "new", "version": "1", "name": "New", "kind": "ocr", "runtime": "onnx",
        "languages": ["en"], "ram_required_mb": 1, "license": "MIT", "commercial_use": true,
        "status": "deprecated",
        "files": [{ "path": "a.bin", "urls": ["https://hf.co/a", "https://cdn.hf.co/a"],
                    "size": 1, "sha256": sha }]
    }]})
    .to_string();
    let c = parse(&v2);
    assert_eq!(c.version, 9);
    let m = c.get("new").unwrap();
    assert_eq!(m.files[0].urls.len(), 2);
    assert_eq!(m.status, ModelStatus::Deprecated);

    let v3 = v2.replace("\"schema\":2", "\"schema\":3");
    assert!(Catalog::parse(&v3, net()).is_err());
}

#[tokio::test]
async fn ac_017_15_applying_a_catalog_never_interrupts_downloads_or_files() {
    let e = env().await;
    e.files.configure(|c| {
        c.chunk_size = 8 * KB;
        c.chunk_delay = Duration::from_millis(20);
    });
    let a = data(1, 256 * KB);
    let b = data(2, KB);
    let a_url = e.serve("a.bin", &a);
    let b_url = e.serve("b.bin", &b);
    let ma = model("a", &[("m.bin", vec![a_url.clone()], &a)]);
    let mb = model("b", &[("m.bin", vec![b_url.clone()], &b)]);
    let store = e.open(parse(&catalog_json(1, &[ma.clone(), mb.clone()])), |_| {});

    store.download("b").unwrap();
    wait_installed(&store, "b").await;
    assert_eq!(store.active().translate.as_deref(), Some("b"));

    store.download("a").unwrap();
    wait_for(&store, "a", LONG, |s| {
        matches!(s, ModelState::Downloading { .. })
    })
    .await;

    let c = data(3, KB);
    let c_url = e.serve("c.bin", &c);
    let mc = model("c", &[("m.bin", vec![c_url], &c)]);
    store.apply_catalog(parse(&catalog_json(2, &[ma, mb, mc])));

    assert!(matches!(
        store.state("a"),
        Some(ModelState::Downloading { .. } | ModelState::Verifying)
    ));
    assert_eq!(store.state("c"), Some(ModelState::NotInstalled));
    wait_installed(&store, "a").await;
    assert_eq!(store.state("b"), Some(ModelState::Installed));
    assert_eq!(
        store.active().translate.as_deref(),
        Some("b"),
        "active unchanged"
    );
    assert_eq!(store.catalog().version, 2);
}

// ---------------------------------------------------------------- 4.4 sources

#[tokio::test]
async fn ac_017_16_falls_back_to_the_next_source() {
    let e = env().await;
    let a = data(1, 32 * KB);
    let good = e.serve("a.bin", &a);
    let wrong = e.serve("wrong.bin", &data(9, 32 * KB));

    // Primary missing (404) → fallback.
    let m1 = model(
        "dead-primary",
        &[("m.bin", vec![e.missing("a"), good.clone()], &a)],
    );
    // Primary serves other bytes (checksum mismatch) → fallback.
    let m2 = model(
        "bad-primary",
        &[("m.bin", vec![wrong.clone(), good.clone()], &a)],
    );
    // Every source fails → failed with the last error.
    let m3 = model("all-bad", &[("m.bin", vec![e.missing("x"), wrong], &a)]);
    let store = e.open(parse(&catalog_json(1, &[m1, m2, m3])), |_| {});

    store.download("dead-primary").unwrap();
    wait_installed(&store, "dead-primary").await;
    store.download("bad-primary").unwrap();
    wait_installed(&store, "bad-primary").await;
    assert_eq!(
        std::fs::read(e.root.join("bad-primary").join("m.bin")).unwrap(),
        a
    );

    store.download("all-bad").unwrap();
    let s = wait_for(&store, "all-bad", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;
    assert_eq!(
        s,
        ModelState::Failed {
            error: ModelError::ChecksumMismatch {
                file: "m.bin".into()
            }
        }
    );
}

#[tokio::test]
async fn ac_017_16_resumes_the_part_file_on_the_fallback_source() {
    let e = env().await;
    let a = data(1, 64 * KB);
    let good = e.serve("a.bin", &a);
    write_part(&e.root, "m", "m.bin", &a[..20 * KB]);
    let store = e.open(
        parse(&catalog_json(
            1,
            &[model("m", &[("m.bin", vec![e.missing("m"), good], &a)])],
        )),
        |_| {},
    );
    store.resume("m").unwrap();
    wait_installed(&store, "m").await;
    let ranges: Vec<_> = e
        .files
        .log()
        .into_iter()
        .filter(|r| r.name == "a.bin")
        .map(|r| r.range)
        .collect();
    assert_eq!(ranges, vec![Some(format!("bytes={}-", 20 * KB))]);
}

#[tokio::test]
async fn ac_017_17_progress_reports_the_fallback_source() {
    let e = env().await;
    let a = data(1, 32 * KB);
    let good = e.serve("a.bin", &a);
    let store = e.open(
        parse(&catalog_json(
            1,
            &[model("m", &[("m.bin", vec![e.missing("m"), good], &a)])],
        )),
        |c| c.progress_interval = Duration::ZERO,
    );
    store.download("m").unwrap();
    wait_installed(&store, "m").await;
    let progress = e.events.progress_of("m");
    assert!(
        progress.iter().any(|(_, p)| p.source_index == 1),
        "{progress:?}"
    );
    assert!(progress.iter().all(|(_, p)| p.source_index <= 1));
}

// ---------------------------------------------------------------- 4.5 lifecycle

#[tokio::test]
async fn ac_017_18_deprecated_models_show_their_replacement_and_still_download() {
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let old = with_status(
        model("old", &[("m.bin", vec![url.clone()], &a)]),
        "deprecated",
        Some("new"),
    );
    let new = model("new", &[("m.bin", vec![url], &a)]);
    let store = e.open(parse(&catalog_json(1, &[old, new])), |_| {});
    assert_eq!(
        view_status(&store, "old"),
        Some((ModelStatus::Deprecated, Some("new".into())))
    );
    store.download("old").unwrap();
    wait_installed(&store, "old").await;
}

#[tokio::test]
async fn ac_017_19_retired_models_hidden_unless_on_disk_and_not_downloadable() {
    let e = env().await;
    let a = data(1, 16 * KB);
    let url = e.serve("a.bin", &a);
    let m = |id: &str| model(id, &[("m.bin", vec![url.clone()], &a)]);

    // `kept` is installed while active, then retired.
    let store = e.open(parse(&catalog_json(1, &[m("kept")])), |_| {});
    store.download("kept").unwrap();
    wait_installed(&store, "kept").await;
    drop(store);

    write_part(&e.root, "partial", "m.bin", &a[..KB]);
    let retired = |id: &str| with_status(m(id), "retired", None);
    let store = e.open(
        parse(&catalog_json(
            2,
            &[retired("gone"), retired("partial"), retired("kept")],
        )),
        |_| {},
    );

    // Nothing on disk → hidden, not downloadable.
    assert!(view_status(&store, "gone").is_none());
    assert_eq!(
        store.download("gone"),
        Err(ModelError::Retired { id: "gone".into() })
    );

    // Partial data → shown, resume refused, cancel allowed.
    assert_eq!(
        view_status(&store, "partial").map(|v| v.0),
        Some(ModelStatus::Retired)
    );
    assert_eq!(
        store.resume("partial"),
        Err(ModelError::Retired {
            id: "partial".into()
        })
    );
    store.cancel("partial").unwrap();
    assert!(view_status(&store, "partial").is_none());

    // Installed → shown, usable, deletable.
    assert_eq!(store.state("kept"), Some(ModelState::Installed));
    store.set_active(ModelKind::Translate, "kept").unwrap();
    assert!(store.active_installed(ModelKind::Translate).is_some());
    store.delete("kept").unwrap();
    assert!(view_status(&store, "kept").is_none());
}

#[tokio::test]
async fn ac_017_20_installed_models_survive_leaving_the_catalog() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url = e.serve("a.bin", &a);
    let ma = model("a", &[("m.bin", vec![url.clone()], &a)]);
    let mb = model("b", &[("m.bin", vec![url.clone()], &a)]);
    let store = e.open(parse(&catalog_json(1, &[ma.clone(), mb.clone()])), |_| {});
    store.download("a").unwrap();
    wait_installed(&store, "a").await;
    store.download("b").unwrap();
    wait_installed(&store, "b").await;
    assert_eq!(store.active().translate.as_deref(), Some("a"));

    // New catalog without `a`: still listed, installed, retired, still active.
    let c = model("c", &[("m.bin", vec![url.clone()], &a)]);
    store.apply_catalog(parse(&catalog_json(2, std::slice::from_ref(&c))));
    assert_eq!(
        view_status(&store, "a").map(|v| v.0),
        Some(ModelStatus::Retired)
    );
    assert_eq!(store.state("a"), Some(ModelState::Installed));
    assert_eq!(store.active().translate.as_deref(), Some("a"));
    assert!(e.root.join("a").join("m.bin").is_file());
    drop(store);

    // After a restart the entry comes from manifest.json.
    let store = e.open(parse(&catalog_json(2, std::slice::from_ref(&c))), |_| {});
    assert_eq!(store.state("a"), Some(ModelState::Installed));
    assert_eq!(store.active().translate.as_deref(), Some("a"));
    assert!(store.active_installed(ModelKind::Translate).is_some());
    drop(store);

    // An old manifest without `entry` falls back to the built-in entries.
    let manifest = e.root.join("b").join("manifest.json");
    let mut m: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    m.as_object_mut().unwrap().remove("entry");
    std::fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    let known = parse(&catalog_json(1, &[mb])).models;
    let store = e.open(parse(&catalog_json(2, &[c])), |cfg| {
        cfg.known_entries = known
    });
    assert_eq!(
        view_status(&store, "b").map(|v| v.0),
        Some(ModelStatus::Retired)
    );
    assert_eq!(store.state("b"), Some(ModelState::Installed));
}

// ---------------------------------------------------------------- 4.3 AC-22

#[tokio::test]
async fn ac_017_22_server_down_downloads_from_the_local_catalog() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url = e.serve("a.bin", &a);
    let store = e.open(
        parse(&catalog_json(1, &[model("a", &[("m.bin", vec![url], &a)])])),
        |_| {},
    );
    store.set_catalog_sync(e.fetcher(1));
    e.api.set(Answer::Status(503));
    store.download("a").unwrap();
    wait_installed(&store, "a").await;
    assert_eq!(e.api.requests(), 1, "synced once before downloading");
    assert_eq!(store.catalog().version, 1);
}

#[tokio::test]
async fn ac_017_22_up_to_date_server_downloads_from_the_local_catalog() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url = e.serve("a.bin", &a);
    let ma = model("a", &[("m.bin", vec![url], &a)]);
    let store = e.open(parse(&catalog_json(4, std::slice::from_ref(&ma))), |_| {});
    store.set_catalog_sync(e.fetcher(4));
    e.api.set(envelope(4, &[ma]));
    store.download("a").unwrap();
    wait_installed(&store, "a").await;
    assert_eq!(e.api.seen()[0].if_none_match.as_deref(), Some("\"4\""));
    assert_eq!(e.events.catalog_changes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac_017_22_newer_server_catalog_is_applied_before_downloading() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let good = e.serve("a.bin", &a);
    // The local catalog only knows a dead link; the server knows the new one.
    let store = e.open(
        parse(&catalog_json(
            1,
            &[model("a", &[("m.bin", vec![e.missing("old")], &a)])],
        )),
        |_| {},
    );
    store.set_catalog_sync(e.fetcher(1));
    e.api
        .set(envelope(2, &[model("a", &[("m.bin", vec![good], &a)])]));
    store.download("a").unwrap();
    wait_installed(&store, "a").await;
    assert_eq!(store.catalog().version, 2);
    assert!(
        e.files.log().iter().all(|r| r.name == "a.bin"),
        "the dead local link was never tried"
    );
    assert!(e.root.join("catalog.signed.json").is_file());
}

#[tokio::test]
async fn ac_017_22_model_retired_on_the_server_is_not_downloaded() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url = e.serve("a.bin", &a);
    let ma = model("a", &[("m.bin", vec![url.clone()], &a)]);
    write_part(&e.root, "a", "m.bin", &a[..KB]);
    let store = e.open(parse(&catalog_json(1, std::slice::from_ref(&ma))), |_| {});
    store.set_catalog_sync(e.fetcher(1));
    e.api.set(envelope(2, &[with_status(ma, "retired", None)]));
    store.resume("a").unwrap();
    let s = wait_for(&store, "a", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;
    assert_eq!(
        s,
        ModelState::Failed {
            error: ModelError::Retired { id: "a".into() }
        }
    );
    assert!(e.files.log().is_empty(), "no file request");
    assert!(
        e.root.join("a").join("m.bin.part").is_file(),
        "partial data kept"
    );
    store.cancel("a").unwrap();
}

#[tokio::test]
async fn ac_017_22_queued_downloads_share_one_recent_sync() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let b = data(2, 8 * KB);
    let a_url = e.serve("a.bin", &a);
    let b_url = e.serve("b.bin", &b);
    let ma = model("a", &[("m.bin", vec![a_url], &a)]);
    let mb = model("b", &[("m.bin", vec![b_url], &b)]);
    let store = e.open(parse(&catalog_json(1, &[ma.clone(), mb.clone()])), |_| {});
    store.set_catalog_sync(e.fetcher(1));
    e.api.set(envelope(1, &[ma, mb]));
    store.download("a").unwrap();
    store.download("b").unwrap();
    wait_installed(&store, "a").await;
    wait_installed(&store, "b").await;
    assert_eq!(e.api.requests(), 1);
}

// ---------------------------------------------------------------- review fixes

#[tokio::test]
async fn ac_056_11_schema_2_or_wrong_kind_is_refused_and_nothing_is_cached() {
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let fetcher = e.fetcher(1);
    let base = catalog_json(2, &[model("a", &[("m.bin", vec![url.clone()], &a)])]);
    let sign = |v: Value| {
        let env = signer().sign(v.to_string().as_bytes());
        Answer::Envelope(serde_json::to_string(&env).unwrap(), 9)
    };
    // schema 2 without `kind` (an old dev server), another kind, and no kind at all
    let schema2: Value = serde_json::from_str(&base).unwrap();
    let base = online(&base);
    let mut wrong_kind: Value = serde_json::from_str(&base).unwrap();
    wrong_kind["kind"] = json!("version-policy");
    let mut no_kind: Value = serde_json::from_str(&base).unwrap();
    no_kind.as_object_mut().unwrap().remove("kind");
    for bad in [schema2, wrong_kind, no_kind] {
        e.api.set(sign(bad));
        assert!(matches!(
            fetcher.sync(true).await,
            SyncOutcome::Unavailable(_)
        ));
    }
    assert!(!e.root.join("catalog.signed.json").exists());
    // the real thing is accepted
    e.api.set(sign(serde_json::from_str(&base).unwrap()));
    assert!(matches!(fetcher.sync(true).await, SyncOutcome::Updated(_)));
}

#[tokio::test]
async fn ac_017_12_whole_catalog_must_be_valid_schema_2() {
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let fetcher = e.fetcher(1);
    let signed = |json: String| {
        let env = signer().sign(online(&json).as_bytes());
        Answer::Envelope(serde_json::to_string(&env).unwrap(), 9)
    };

    // Validly signed, but not JSON.
    e.api.set(signed("not json".into()));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));

    // Schema 1 is only for the built-in catalog.
    let v1 = catalog_json(2, &[model("a", &[("m.bin", vec![url.clone()], &a)])])
        .replace("\"schema\":2", "\"schema\":1");
    e.api.set(signed(v1));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));

    // One bad model (5 urls) rejects the whole catalog, not just that model.
    let urls: Vec<String> = (0..5).map(|i| format!("{url}?{i}")).collect();
    let bad = catalog_json(
        2,
        &[
            model("good", &[("m.bin", vec![url.clone()], &a)]),
            model("bad", &[("m.bin", urls, &a)]),
        ],
    );
    e.api.set(signed(bad));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
    assert!(!e.root.join("catalog.signed.json").exists());
}

#[tokio::test]
async fn ac_017_15_an_older_catalog_never_replaces_a_newer_one() {
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let ma = model("a", &[("m.bin", vec![url.clone()], &a)]);
    let mb = model("b", &[("m.bin", vec![url], &a)]);
    let store = e.open(parse(&catalog_json(1, std::slice::from_ref(&ma))), |_| {});
    store.apply_catalog(parse(&catalog_json(4, &[ma.clone(), mb])));
    store.apply_catalog(parse(&catalog_json(3, std::slice::from_ref(&ma))));
    store.apply_catalog(parse(&catalog_json(4, &[ma])));
    assert_eq!(store.catalog().version, 4);
    assert!(view_status(&store, "b").is_some());
    assert_eq!(e.events.catalog_changes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn ac_017_20_same_id_with_other_files_keeps_the_installed_model() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let other = data(2, 16 * KB);
    let a_url = e.serve("a.bin", &a);
    let other_url = e.serve("other.bin", &other);
    let store = e.open(
        parse(&catalog_json(
            1,
            &[model("a", &[("m.bin", vec![a_url], &a)])],
        )),
        |_| {},
    );
    store.download("a").unwrap();
    wait_installed(&store, "a").await;

    // A later catalog (wrongly) redefines `a` with different bytes.
    let redefined = catalog_json(2, &[model("a", &[("m.bin", vec![other_url], &other)])]);
    store.apply_catalog(parse(&redefined));
    assert_eq!(store.state("a"), Some(ModelState::Installed));
    assert_eq!(
        view_status(&store, "a").map(|v| v.0),
        Some(ModelStatus::Retired)
    );
    let (entry, _) = store.active_installed(ModelKind::Translate).unwrap();
    assert_eq!(entry.files[0].size, 8 * KB as u64);
    drop(store);

    // Same after a restart: never `broken`, never locked.
    let store = e.open(parse(&redefined), |_| {});
    assert_eq!(store.state("a"), Some(ModelState::Installed));
    assert_eq!(store.active().translate.as_deref(), Some("a"));
}

#[tokio::test]
async fn ac_017_20_partial_download_of_a_dropped_online_model_stays_cancellable() {
    let e = env().await;
    e.files.configure(|c| {
        c.chunk_size = 4 * KB;
        c.chunk_delay = Duration::from_millis(30);
    });
    let a = data(1, 256 * KB);
    let url = e.serve("a.bin", &a);
    // `online` exists only in an online catalog (not built in, no `known_entries`).
    let store = e.open(
        parse(&catalog_json(
            2,
            &[model("online", &[("m.bin", vec![url], &a)])],
        )),
        |_| {},
    );
    store.download("online").unwrap();
    wait_for(
        &store,
        "online",
        LONG,
        |s| matches!(s, ModelState::Downloading { downloaded_bytes, .. } if *downloaded_bytes > 0),
    )
    .await;
    store.pause("online").unwrap();
    wait_for(&store, "online", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;
    drop(store);

    // Restart with a catalog that no longer has it.
    let store = e.open(parse(&catalog_json(3, &[])), |_| {});
    assert_eq!(
        view_status(&store, "online").map(|v| v.0),
        Some(ModelStatus::Retired)
    );
    assert_eq!(
        store.resume("online"),
        Err(ModelError::Retired {
            id: "online".into()
        })
    );
    store.cancel("online").unwrap();
    assert!(!e.root.join("online").exists(), "disk space freed");
}

#[tokio::test]
async fn ac_017_22_concurrent_syncs_share_one_request() {
    let e = env().await;
    let fetcher = e.fetcher(1);
    e.api.delay(Duration::from_millis(200));
    e.api.set(envelope(1, &[]));
    let (x, y) = tokio::join!(fetcher.sync(false), fetcher.sync(false));
    assert!(matches!(x, SyncOutcome::UpToDate));
    assert!(matches!(y, SyncOutcome::UpToDate));
    assert_eq!(e.api.requests(), 1);
}

#[tokio::test]
async fn ac_017_22_model_is_queued_during_sync_and_can_be_paused() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url = e.serve("a.bin", &a);
    let store = e.open(
        parse(&catalog_json(1, &[model("a", &[("m.bin", vec![url], &a)])])),
        |_| {},
    );
    store.set_catalog_sync(e.fetcher(1));
    e.api.delay(Duration::from_secs(3));
    store.download("a").unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(store.state("a"), Some(ModelState::Queued), "syncing");
    let started = std::time::Instant::now();
    store.pause("a").unwrap();
    wait_for(&store, "a", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(e.files.log().is_empty());
}

#[tokio::test]
async fn ac_017_22_sync_before_download_times_out_after_5s_and_uses_local() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url = e.serve("a.bin", &a);
    let store = e.open(
        parse(&catalog_json(1, &[model("a", &[("m.bin", vec![url], &a)])])),
        |_| {},
    );
    let defaults = FetcherConfig::new("https://api.example", keys(), PathBuf::new(), vec![]);
    assert_eq!(defaults.timeout, Duration::from_secs(5));
    assert_eq!(defaults.background_timeout, Duration::from_secs(10));
    let mut cfg = e.fetcher_config();
    cfg.timeout = Duration::from_millis(300); // stands in for the 5s production value
    store.set_catalog_sync(Arc::new(CatalogFetcher::new(cfg, 1)));
    e.api.delay(Duration::from_secs(5));
    e.api.set(envelope(2, &[]));
    store.download("a").unwrap();
    wait_installed(&store, "a").await;
    assert_eq!(store.catalog().version, 1);
}

// ------------------------------------------------------------ SPEC-026 static checks

fn builtin_json() -> Value {
    serde_json::from_str(flashtrans_ai_lib::models::BUILTIN_CATALOG).unwrap()
}

const NEW_MODELS: [&str; 7] = [
    "hy-mt2-1.8b-q4km",
    "hy-mt2-7b-q4km",
    "hy-mt2-30b-a3b-q4km",
    "gemma-4-e2b-q4km",
    "gemma-4-12b-q4km",
    "translategemma-12b-q4km",
    "qwen3-30b-a3b-2507-q4km",
];

#[test]
fn ac_026_17_new_models_are_pinned_to_a_commit_with_real_hashes() {
    let cat = builtin_json();
    let models = cat["models"].as_array().unwrap();
    for id in NEW_MODELS {
        let m = models
            .iter()
            .find(|m| m["id"] == id)
            .unwrap_or_else(|| panic!("missing {id}"));
        for f in m["files"].as_array().unwrap() {
            assert!(f["size"].as_u64().unwrap() > 0, "{id}");
            let sha = f["sha256"].as_str().unwrap();
            assert!(
                sha.len() == 64
                    && sha
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{id}"
            );
            for u in f["urls"].as_array().unwrap() {
                let u = u.as_str().unwrap();
                if let Some(rest) = u.strip_prefix("https://huggingface.co/") {
                    let parts: Vec<&str> = rest.split('/').collect();
                    // <owner>/<repo>/resolve/<sha 40 hex>/<file>
                    assert!(parts.len() >= 5 && parts[2] == "resolve", "{u}");
                    let rev = parts[3];
                    assert!(
                        rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()),
                        "{u}"
                    );
                }
            }
        }
    }
    // No existing model is left on a moving reference either.
    let all = flashtrans_ai_lib::models::BUILTIN_CATALOG;
    assert!(!all.contains("/resolve/main/"));
}

#[test]
fn ac_026_19_no_excluded_license_and_no_commercial_recommendation() {
    let cat = builtin_json();
    for m in cat["models"].as_array().unwrap() {
        let text = format!("{} {} {}", m["id"], m["name"], m["license"]).to_lowercase();
        for banned in ["aya", "cc-by-nc", "hunyuan-mt-7b", "hy-mt1.5", "seed-x"] {
            assert!(!text.contains(banned), "{text} contains {banned}");
        }
        if m["commercial_use"] == false {
            assert!(
                m["recommended_tiers"]
                    .as_array()
                    .is_none_or(|a| a.is_empty()),
                "{}",
                m["id"]
            );
        }
    }
}

#[test]
fn ac_026_34_unmeasured_models_are_not_suggested_and_say_so() {
    let cat = builtin_json();
    for id in NEW_MODELS {
        let m = cat["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .unwrap();
        // A model measured later (ADR-017: Hy-MT2 1.8B) leaves this check; the
        // Max-tier models cannot be measured on the 16 GB reference machine.
        if m["evaluated"] == true {
            assert!(
                !id.contains("30b"),
                "{id}: Max-tier model marked as measured"
            );
            continue;
        }
        assert_eq!(m["evaluated"], false, "{id}");
        assert_eq!(m["recommended_tiers"], serde_json::json!([]), "{id}");
        assert!(
            m["description"]
                .as_str()
                .unwrap()
                .contains("Chưa đo trên máy tham chiếu"),
            "{id}"
        );
    }
}

#[test]
fn ac_026_06_builtin_catalog_passes_the_shared_validation() {
    let whole: flashtrans_protocol::ModelCatalog =
        serde_json::from_str(flashtrans_ai_lib::models::BUILTIN_CATALOG).unwrap();
    flashtrans_protocol::validate_catalog(&whole).expect("valid schema 2 catalog");
    // 16 GB-class and 64 GB-class machines each get exactly one suggested translate model.
    let (cat, _) = Catalog::parse(
        flashtrans_ai_lib::models::BUILTIN_CATALOG,
        NetPolicy::default(),
    )
    .unwrap();
    for tier in flashtrans_ai_lib::models::Tier::ALL {
        let n = cat
            .models
            .iter()
            .filter(|m| m.kind == ModelKind::Translate && m.recommended_tiers().contains(&tier))
            .count();
        assert_eq!(n, 1, "{tier:?}");
    }
}

/// The `ModelEntry` of the app before SPEC-026 (only lite / standard).
#[derive(serde::Deserialize)]
#[allow(dead_code)]
struct OldEntry {
    id: String,
    version: String,
    name: String,
    kind: String,
    runtime: String,
    languages: Vec<String>,
    ram_required_mb: u64,
    #[serde(default)]
    recommended_for: Vec<OldTier>,
    license: String,
    commercial_use: bool,
    #[serde(default)]
    description: String,
    files: Vec<Value>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum OldTier {
    Lite,
    Standard,
}

#[derive(serde::Deserialize)]
#[allow(dead_code)]
struct OldRoot {
    schema: u32,
    allowed_hosts: Vec<String>,
    models: Vec<Value>,
}

#[test]
fn ac_026_05_older_apps_can_still_read_the_built_in_catalog() {
    let root: OldRoot = serde_json::from_str(flashtrans_ai_lib::models::BUILTIN_CATALOG).unwrap();
    assert!(root.schema == 2 && !root.allowed_hosts.is_empty());
    for (i, m) in root.models.into_iter().enumerate() {
        let e: OldEntry = serde_json::from_value(m).unwrap_or_else(|e| panic!("model #{i}: {e}"));
        assert!(
            e.recommended_for
                .iter()
                .all(|t| matches!(t, OldTier::Lite | OldTier::Standard))
        );
    }
}

#[test]
fn ac_026_03_and_ac_026_04_new_fields_win_over_the_legacy_hint() {
    let m = |extra: Value| -> Catalog {
        let mut base = json!({
            "id": "x", "version": "1", "name": "x", "kind": "translate", "runtime": "llama.cpp",
            "languages": ["vi"], "ram_required_mb": 100, "license": "MIT", "commercial_use": true,
            "files": [{ "path": "a.gguf", "url": "http://127.0.0.1/a", "size": 1, "sha256": "0".repeat(64) }],
        });
        for (k, v) in extra.as_object().unwrap() {
            base[k] = v.clone();
        }
        parse(&catalog_json(1, &[base]))
    };
    use flashtrans_ai_lib::models::Tier::*;
    let c = m(json!({ "recommended_for": ["lite"] }));
    assert_eq!(c.models[0].tiers(), vec![Tiny, Lite]);
    assert_eq!(c.models[0].recommended_tiers(), vec![Tiny, Lite]);
    let c = m(json!({ "recommended_for": ["standard"] }));
    assert_eq!(c.models[0].recommended_tiers(), vec![Standard, Plus, Max]);
    let c = m(json!({}));
    assert!(c.models[0].tiers().is_empty() && c.models[0].recommended_tiers().is_empty());
    let c = m(
        json!({ "recommended_for": ["lite"], "tiers": ["max"], "recommended_tiers": ["max"], "evaluated": true }),
    );
    assert_eq!(c.models[0].tiers(), vec![Max]);
    assert_eq!(c.models[0].recommended_tiers(), vec![Max]);
}

#[test]
fn ac_026_04_recommended_for_is_ignored_when_new_fields_exist() {
    let (c, _) = Catalog::parse(
        &catalog_json(
            1,
            &[json!({
                "id": "x", "version": "1", "name": "x", "kind": "translate", "runtime": "llama.cpp",
                "languages": ["vi"], "ram_required_mb": 100, "license": "MIT", "commercial_use": true,
                "recommended_for": ["standard"], "tiers": ["lite"], "recommended_tiers": [], "evaluated": true,
                "files": [{ "path": "a.gguf", "url": "http://127.0.0.1/a", "size": 1, "sha256": "0".repeat(64) }],
            })],
        ),
        net(),
    )
    .unwrap();
    assert!(c.models[0].recommended_tiers().is_empty());
    assert_eq!(
        c.models[0].tiers(),
        vec![flashtrans_ai_lib::models::Tier::Lite]
    );
}

#[test]
fn ac_026_06_invalid_entries_are_dropped_by_the_app() {
    let model = |extra: Value| {
        let mut base = json!({
            "id": "x", "version": "1", "name": "x", "kind": "translate", "runtime": "llama.cpp",
            "languages": ["vi"], "ram_required_mb": 100, "license": "MIT", "commercial_use": true,
            "files": [{ "path": "a.gguf", "url": "http://127.0.0.1/a", "size": 1, "sha256": "0".repeat(64) }],
        });
        for (k, v) in extra.as_object().unwrap() {
            base[k] = v.clone();
        }
        base
    };
    for bad in [
        json!({ "tiers": ["huge"] }),
        json!({ "tiers": ["lite"], "recommended_tiers": ["max"] }),
        json!({ "tiers": ["lite"], "recommended_tiers": ["lite"], "evaluated": false }),
        json!({ "prompt_family": "llama" }),
        json!({ "min_app_version": "one" }),
    ] {
        let (c, w) = Catalog::parse(&catalog_json(1, &[model(bad.clone())]), net()).unwrap();
        assert!(c.models.is_empty() && w.len() == 1, "{bad}: {w:?}");
    }
}

fn envelope_with_policy(version: u64, models: &[Value], policy: Value) -> Answer {
    let mut json: Value = serde_json::from_str(&catalog_json(version, models)).unwrap();
    json["hardware_policy"] = policy;
    let env = signer().sign(online(&json.to_string()).as_bytes());
    Answer::Envelope(serde_json::to_string(&env).unwrap(), version)
}

fn policy_json(headroom: u64) -> Value {
    json!({
        "tier_max_ram_mb": { "tiny": 4096, "lite": 8192, "standard": 16384, "plus": 32768 },
        "ram_headroom_mb": headroom,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_52_54_56_policy_sync_keeps_cache_on_bad_policy_and_sends_nothing_about_the_machine()
{
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let models = [model("a", &[("m.bin", vec![url], &a)])];
    let local = parse(&catalog_json(1, &models));
    let store = e.open(local, |_| {});
    let fetcher = e.fetcher(1);

    // AC-026-52: the server's policy replaces the built-in one.
    e.api
        .set(envelope_with_policy(2, &models, policy_json(2048)));
    let SyncOutcome::Updated(catalog) = fetcher.sync(true).await else {
        panic!("expected a newer catalog");
    };
    assert_eq!(catalog.policy.ram_headroom_mb, 2048);
    store.apply_catalog(catalog);
    assert_eq!(e.events.catalog_changes.load(Ordering::SeqCst), 1);

    // AC-026-54: an invalid policy is refused and the cached catalog stays.
    let cached = std::fs::read(e.root.join("catalog.signed.json")).unwrap();
    e.api
        .set(envelope_with_policy(3, &models, policy_json(999_999)));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
    let mut bad = policy_json(1024);
    bad["tier_max_ram_mb"]["lite"] = 100.into();
    e.api.set(envelope_with_policy(4, &models, bad));
    assert!(matches!(
        fetcher.sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
    assert_eq!(
        std::fs::read(e.root.join("catalog.signed.json")).unwrap(),
        cached
    );
    assert_eq!(store.catalog().policy.ram_headroom_mb, 2048);

    // AC-026-56: the requests carry nothing about the machine; all identical
    // except for the ETag, whatever the hardware (the fetcher never sees it).
    let seen = e.api.seen();
    assert!(seen.len() >= 3);
    for r in &seen {
        assert_eq!(r.query, None);
        assert!(!r.cookie);
        for h in &r.header_names {
            assert!(
                [
                    "host",
                    "user-agent",
                    "accept",
                    "if-none-match",
                    "accept-encoding"
                ]
                .contains(&h.as_str()),
                "unexpected header {h}"
            );
        }
    }
}

// ---------------------------------------------------------------- SPEC-056 (static catalog on GitHub)

#[tokio::test]
async fn ac_056_12_new_catalog_moves_a_model_to_another_source_without_reinstalling() {
    let e = env().await;
    let a = data(1, 8 * KB);
    let url_a = e.serve("a.bin", &a);
    let url_b = e.serve("b.bin", &a);
    let store = e.open(
        parse(&catalog_json(
            1,
            &[model("m", &[("m.bin", vec![url_a], &a)])],
        )),
        |_| {},
    );
    store.set_catalog_sync(e.fetcher(1));
    e.api
        .set(envelope(2, &[model("m", &[("m.bin", vec![url_b], &a)])]));
    store.download("m").unwrap();
    wait_installed(&store, "m").await;
    assert_eq!(store.catalog().version, 2);
    let log = e.files.log();
    assert!(log.iter().all(|r| r.name == "b.bin"), "0 requests to A");
    assert!(!log.is_empty());
}

#[tokio::test]
async fn ac_056_13_a_partial_download_resumes_from_the_new_source_with_a_range() {
    let e = env().await;
    let a = data(1, 64 * KB);
    let url_a = e.missing("a-blocked");
    let url_b = e.serve("b.bin", &a);
    write_part(&e.root, "m", "m.bin", &a[..20 * KB]);
    let store = e.open(
        parse(&catalog_json(
            1,
            &[model("m", &[("m.bin", vec![url_a], &a)])],
        )),
        |_| {},
    );
    store.set_catalog_sync(e.fetcher(1));
    e.api
        .set(envelope(2, &[model("m", &[("m.bin", vec![url_b], &a)])]));
    store.resume("m").unwrap();
    wait_installed(&store, "m").await;
    let ranges: Vec<_> = e
        .files
        .log()
        .into_iter()
        .filter(|r| r.name == "b.bin")
        .map(|r| r.range)
        .collect();
    assert_eq!(ranges, vec![Some(format!("bytes={}-", 20 * KB))]);
}

#[tokio::test]
async fn ac_056_14_sync_before_download_asks_the_static_catalog_once() {
    let e = env().await;
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let ma = model("a", &[("m.bin", vec![url.clone()], &a)]);
    let mb = model("b", &[("m.bin", vec![url], &a)]);
    let store = e.open(parse(&catalog_json(1, &[ma.clone(), mb.clone()])), |_| {});
    store.set_catalog_sync(e.fetcher(1));
    e.api.set(envelope(2, &[ma, mb]));
    store.download("a").unwrap();
    store.download("b").unwrap();
    wait_installed(&store, "a").await;
    wait_installed(&store, "b").await;
    // The fake serves only `/catalog.signed.json`: a request to the old path would have got a 404.
    assert_eq!(e.api.requests(), 1, "one recent sync is shared");
    assert_eq!(store.catalog().version, 2);
}

#[tokio::test]
async fn ac_056_15_no_network_at_start_uses_the_cache_or_the_built_in_catalog() {
    let e = env().await;
    std::fs::create_dir_all(&e.root).unwrap();
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let builtin = parse(&catalog_json(
        1,
        &[model("a", &[("m.bin", vec![url.clone()], &a)])],
    ));
    let mut offline = e.fetcher_config();
    offline.api_base = "http://127.0.0.1:9".into();
    // no cache: the built-in catalog, no error
    let (c, w) = CatalogFetcher::load_initial(&offline, builtin.clone());
    assert_eq!((c.version, w.len()), (1, 0));
    assert!(matches!(
        CatalogFetcher::new(offline.clone(), 1).sync(true).await,
        SyncOutcome::Unavailable(_)
    ));
    // a valid newer cache is used even while offline
    e.api
        .set(envelope(3, &[model("b", &[("m.bin", vec![url], &a)])]));
    assert!(matches!(
        e.fetcher(1).sync(true).await,
        SyncOutcome::Updated(_)
    ));
    let (c, _) = CatalogFetcher::load_initial(&offline, builtin);
    assert_eq!(c.version, 3);
}

#[tokio::test]
async fn ac_056_17_broken_or_schema_2_cache_falls_back_and_is_overwritten_by_the_next_sync() {
    let e = env().await;
    std::fs::create_dir_all(&e.root).unwrap();
    let a = data(1, KB);
    let url = e.serve("a.bin", &a);
    let models = [model("a", &[("m.bin", vec![url], &a)])];
    let builtin = parse(&catalog_json(1, &models));
    let config = e.fetcher_config();
    // an old dev server's schema 2 envelope (no `kind`)
    let old = signer().sign(catalog_json(9, &models).as_bytes());
    std::fs::write(&config.cache_path, serde_json::to_vec(&old).unwrap()).unwrap();
    let (c, _) = CatalogFetcher::load_initial(&config, builtin.clone());
    assert_eq!(c.version, 1, "schema 2 cache is ignored");
    std::fs::write(&config.cache_path, b"{broken").unwrap();
    let (c, _) = CatalogFetcher::load_initial(&config, builtin.clone());
    assert_eq!(c.version, 1);
    // the next sync downloads again and overwrites the cache
    e.api.set(envelope(4, &models));
    assert!(matches!(
        e.fetcher(1).sync(true).await,
        SyncOutcome::Updated(_)
    ));
    let (c, _) = CatalogFetcher::load_initial(&config, builtin);
    assert_eq!(c.version, 4);
}
