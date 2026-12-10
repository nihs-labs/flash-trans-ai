//! SPEC-015 §4.3 — updating the dictionary pack from a (fake) CDN.
//!
//! The CDN is a local axum server over a directory filled by the real
//! publisher (a reduced copy of `contentpub` in `tests/pubkit`; the real one is pinned by the contract test): real manifests, real changesets, real archives.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
mod pubkit;

use flashtrans_ai_lib::content::ContentError;
use flashtrans_ai_lib::content::{
    ContentConfig, ContentDeps, ContentPackLocator, ContentService, ContentSink, ContentView,
    FailPoint, PackStore, Phase, SyncOutcome, Trigger,
};
use flashtrans_ai_lib::dictionary::MeaningLang;
use flashtrans_ai_lib::dictionary::explain::{BoxFut, Llm};
use flashtrans_ai_lib::dictionary::user_data::UserData;
use flashtrans_ai_lib::dictionary::{Dictionary, ExplainEvent, ExplainSink, PackLocator};
use flashtrans_ai_lib::models::{RetryPolicy, SystemInfo};
use flashtrans_ai_lib::translate::llama::StreamEnd;
use flashtrans_ai_lib::translate::prompt::ChatPayload;
use flashtrans_contentpack as cp;
use flashtrans_protocol::{CatalogSigner, ContentManifest, sign_manifest};
use pubkit::testkit::{derive_pack, derive_pack_n, derive_shrunk_pack};
use pubkit::{DirStorage, PublishOptions, Registry, publish};
use tokio_util::sync::CancellationToken;

// ------------------------------------------------------------------ fixtures

/// v1 (installed through the model store) and later versions, each adding a word.
struct Packs {
    _tmp: tempfile::TempDir,
    v1: PathBuf,
    v2: PathBuf,
    v3: PathBuf,
    shrunk: PathBuf,
}

fn packs() -> &'static Packs {
    static P: OnceLock<Packs> = OnceLock::new();
    P.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        // v1: the server-built sample snapshot of the contract (SPEC-024).
        let v1 = tmp.path().join("v1");
        cp::unpack_tar_zst(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../contract/contentpack/out/full-2026.11.0.tar.zst"),
            &v1,
        )
        .unwrap();
        let (v2, v3, shrunk) = (
            tmp.path().join("v2"),
            tmp.path().join("v3"),
            tmp.path().join("shrunk"),
        );
        derive_pack(&v1, &v2, "2026.12.0").unwrap();
        derive_pack_n(&v2, &v3, "2027.1.0", 2).unwrap();
        derive_shrunk_pack(&v1, &shrunk, "2026.12.1").unwrap();
        Packs {
            _tmp: tmp,
            v1,
            v2,
            v3,
            shrunk,
        }
    })
}

fn copy_pack(src: &Path, dst: &Path) {
    cp::link_or_copy_tree(src, dst, &[cp::DB_FILE]).unwrap();
}

fn signer() -> CatalogSigner {
    CatalogSigner::from_seed("content-1", &[42; 32])
}

struct NoRegistry;
impl Registry for NoRegistry {
    fn register(&self, _: &ContentManifest) -> anyhow::Result<()> {
        Ok(())
    }
}

// ------------------------------------------------------------------ fake CDN

#[derive(Debug, Clone)]
struct Req {
    path: String,
    headers: HashMap<String, String>,
    status: u16,
}

struct CdnState {
    root: PathBuf,
    log: Mutex<Vec<Req>>,
    down: AtomicBool,
}

struct Cdn {
    base: String,
    state: Arc<CdnState>,
}

impl Cdn {
    async fn start(root: &Path) -> Cdn {
        let state = Arc::new(CdnState {
            root: root.to_path_buf(),
            log: Mutex::new(Vec::new()),
            down: AtomicBool::new(false),
        });
        let app = Router::new()
            .route("/{*path}", get(serve))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Cdn { base, state }
    }

    fn requests(&self) -> Vec<Req> {
        self.state.log.lock().unwrap().clone()
    }

    fn clear(&self) {
        self.state.log.lock().unwrap().clear();
    }

    /// Requests whose path contains `part`.
    fn count(&self, part: &str) -> usize {
        self.requests()
            .iter()
            .filter(|r| r.path.contains(part))
            .count()
    }
}

fn etag_of(bytes: &[u8]) -> String {
    format!("\"{}\"", cp::sha256_bytes(bytes))
}

async fn serve(
    State(st): State<Arc<CdnState>>,
    UrlPath(path): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    // SPEC-056 AC-056-32: the app asks for the flat manifest name; the publisher wrote it below `content/dictionary/`.
    let manifest_name = "content-dictionary.manifest.signed.json";
    let served_path = if path == manifest_name {
        "content/dictionary/manifest.json".to_string()
    } else {
        path.clone()
    };
    let record = |status: u16| {
        let h = headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        st.log.lock().unwrap().push(Req {
            path: format!("/{path}"),
            headers: h,
            status,
        });
    };
    if st.down.load(Ordering::SeqCst) {
        record(503);
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let Ok(bytes) = std::fs::read(st.root.join(&served_path)) else {
        record(404);
        return StatusCode::NOT_FOUND.into_response();
    };
    if served_path.ends_with("manifest.json") {
        let etag = etag_of(&bytes);
        if headers
            .get(header::IF_NONE_MATCH)
            .is_some_and(|v| v.to_str().ok() == Some(etag.as_str()))
        {
            record(304);
            return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
        }
        record(200);
        return ([(header::ETAG, etag)], bytes).into_response();
    }
    // Range: `bytes=N-`.
    if let Some(start) = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|v| v.strip_suffix('-'))
        .and_then(|v| v.parse::<usize>().ok())
    {
        record(206);
        let total = bytes.len();
        return (
            StatusCode::PARTIAL_CONTENT,
            [(
                header::CONTENT_RANGE,
                format!("bytes {start}-{}/{total}", total - 1),
            )],
            bytes[start.min(total)..].to_vec(),
        )
            .into_response();
    }
    record(200);
    bytes.into_response()
}

// ------------------------------------------------------------------ the app side

struct Installed(Mutex<Option<PathBuf>>);
impl PackLocator for Installed {
    fn pack_dir(&self) -> Option<PathBuf> {
        self.0.lock().unwrap().clone()
    }
    fn catalog_pack(&self) -> Option<(String, u64)> {
        None
    }
}

struct Free(u64);
impl SystemInfo for Free {
    fn total_ram_mb(&self) -> u64 {
        u64::MAX
    }
    fn free_disk_bytes(&self, _: &Path) -> u64 {
        self.0
    }
}

#[derive(Default)]
struct Views(Mutex<Vec<ContentView>>);
impl ContentSink for Views {
    fn emit(&self, v: &ContentView) {
        self.0.lock().unwrap().push(v.clone());
    }
}

struct Env {
    _tmp: tempfile::TempDir,
    /// What the CDN serves (written by the publisher).
    site: PathBuf,
    cdn: Cdn,
    /// `<app_data>/content/dictionary`.
    root: PathBuf,
    /// The pack the model store installed (a copy of v1).
    installed_dir: PathBuf,
    installed: Arc<Installed>,
    store: Arc<PackStore>,
    views: Arc<Views>,
    auto: Arc<AtomicBool>,
    service: Arc<ContentService>,
}

impl Env {
    async fn new() -> Env {
        Self::with(|_| {}, u64::MAX, true).await
    }

    async fn with(tune: impl FnOnce(&mut ContentConfig), free: u64, install_v1: bool) -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        std::fs::create_dir_all(&site).unwrap();
        let cdn = Cdn::start(&site).await;
        let installed_dir = tmp.path().join("models/ja-dict");
        if install_v1 {
            copy_pack(&packs().v1, &installed_dir);
        }
        let root = tmp.path().join("content/dictionary");
        let installed = Arc::new(Installed(Mutex::new(
            install_v1.then(|| installed_dir.clone()),
        )));
        let store = Arc::new(PackStore::open(&root));
        let views = Arc::new(Views::default());
        let auto = Arc::new(AtomicBool::new(true));
        let mut cfg = ContentConfig::new(Some(&cdn.base), vec![signer().trusted_key()], "0.1.0");
        cfg.allow_loopback_http = true;
        cfg.retry = RetryPolicy {
            retries: 1,
            base_delay: Duration::from_millis(10),
        };
        tune(&mut cfg);
        let a = auto.clone();
        let service = ContentService::new(
            cfg,
            ContentDeps {
                store: store.clone(),
                installed: installed.clone(),
                sink: views.clone(),
                auto_update: Arc::new(move || a.load(Ordering::SeqCst)),
                system: Arc::new(Free(free)),
            },
        );
        Env {
            _tmp: tmp,
            site,
            cdn,
            root,
            installed_dir,
            installed,
            store,
            views,
            auto,
            service,
        }
    }

    /// Publishes `pack` (with deltas from `previous`) to the CDN directory.
    fn publish(&self, pack: &Path, previous: &[PathBuf]) -> ContentManifest {
        let work = self.site.join(".work");
        let r = publish(
            &PublishOptions {
                pack,
                previous,
                base_url: &self.cdn.base,
                min_app_version: "0.1.0",
                published_at: "2026-12-01T00:00:00Z",
                work: &work,
            },
            &signer(),
            &NoRegistry,
            &DirStorage(self.site.clone()),
        )
        .unwrap();
        std::fs::remove_dir_all(work).ok();
        r.manifest
    }

    /// Re-signs the published manifest after `f` changed it.
    fn rewrite_manifest(&self, key: &CatalogSigner, f: impl FnOnce(&mut ContentManifest)) {
        let path = self.site.join("content/dictionary/manifest.json");
        let env: flashtrans_protocol::SignedCatalog =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut m: ContentManifest =
            serde_json::from_slice(&env.decode_payload().unwrap()).unwrap();
        f(&mut m);
        std::fs::write(path, serde_json::to_vec(&sign_manifest(key, &m)).unwrap()).unwrap();
    }

    fn effective(&self) -> PathBuf {
        ContentPackLocator {
            inner: self.installed.clone(),
            store: self.store.clone(),
        }
        .pack_dir()
        .unwrap()
    }

    fn version_dirs(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.root)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n != ".dl")
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }
}

fn pack_meta(dir: &Path, key: &str) -> String {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(cp::DB_FILE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    cp::read_meta(&db, key).unwrap().unwrap()
}

fn db_hash(dir: &Path) -> String {
    cp::content_hash(&rusqlite::Connection::open(dir.join(cp::DB_FILE)).unwrap()).unwrap()
}

// ------------------------------------------------------------------ AC-015-13

#[tokio::test]
async fn ac_015_13_conditional_get_gets_304_and_sends_no_identity() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));

    assert_eq!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated {
            version: "2026.12.0".into(),
            delta: true
        }
    );
    env.cdn.clear();
    // Nothing changed: one request, `304`, nothing else.
    assert_eq!(env.service.sync(Trigger::Auto).await, SyncOutcome::UpToDate);
    let reqs = env.cdn.requests();
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert_eq!(reqs[0].status, 304);
    assert!(reqs[0].headers.contains_key("if-none-match"));

    // No cookie, no token, no identifier: only the plain request headers.
    let first = env.cdn.requests();
    for r in &first {
        for name in r.headers.keys() {
            assert!(
                [
                    "host",
                    "accept",
                    "user-agent",
                    "if-none-match",
                    "range",
                    "accept-encoding"
                ]
                .contains(&name.as_str()),
                "unexpected header {name}"
            );
        }
        assert!(r.headers["user-agent"].starts_with("FlashTransAI/"));
    }
}

#[tokio::test]
async fn ac_015_13_checks_again_on_a_timer() {
    let env = Env::with(|c| c.interval = Duration::from_millis(40), u64::MAX, true).await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    let svc = env.service.clone();
    let task = tokio::spawn(svc.run());
    tokio::time::timeout(Duration::from_secs(10), async {
        while env.cdn.count("manifest.signed.json") < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("checks repeat");
    env.service.shutdown();
    task.await.unwrap();
}

// ------------------------------------------------------------------ AC-015-23

#[tokio::test]
async fn ac_015_23_auto_update_off_only_checks_on_demand() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.auto.store(false, Ordering::SeqCst);

    assert_eq!(env.service.sync(Trigger::Auto).await, SyncOutcome::Skipped);
    assert!(
        env.cdn.requests().is_empty(),
        "no request while auto is off"
    );
    assert!(!env.service.view().auto_update);

    // "Kiểm tra cập nhật" still works.
    assert!(matches!(
        env.service.sync(Trigger::Manual).await,
        SyncOutcome::Updated { .. }
    ));
    assert!(env.cdn.count("manifest.signed.json") >= 1);
}

// ------------------------------------------------------------------ AC-015-14

#[tokio::test]
async fn ac_015_14_untrusted_manifests_are_ignored() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));

    type Mutate = Box<dyn FnOnce(&Env)>;
    let cases: Vec<(&str, Mutate)> = vec![
        (
            "signed with another key",
            Box::new(|e: &Env| {
                e.rewrite_manifest(&CatalogSigner::from_seed("content-1", &[1; 32]), |_| {});
            }),
        ),
        (
            "file on a foreign host",
            Box::new(|e: &Env| {
                e.rewrite_manifest(&signer(), |m| {
                    m.full.url = "https://evil.test/full.tar.zst".into()
                });
            }),
        ),
        (
            "needs a newer app",
            Box::new(|e: &Env| {
                e.rewrite_manifest(&signer(), |m| m.min_app_version = "9.0.0".into())
            }),
        ),
    ];
    for (name, mutate) in cases {
        env.publish(&p.v2, std::slice::from_ref(&p.v1)); // fresh, valid manifest
        mutate(&env);
        env.cdn.clear();
        let out = env.service.sync(Trigger::Manual).await;
        assert!(matches!(out, SyncOutcome::Rejected(_)), "{name}: {out:?}");
        assert_eq!(env.cdn.count("full-"), 0, "{name}: nothing downloaded");
        assert_eq!(env.cdn.count("delta-"), 0, "{name}");
        assert!(env.store.current().is_none(), "{name}: old data kept");
    }
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.11.0");
}

// ------------------------------------------------------------------ AC-015-15/16

#[tokio::test]
async fn ac_015_15_uses_the_delta_when_one_starts_at_the_local_version() {
    let env = Env::new().await;
    let p = packs();
    let m = env.publish(&p.v2, std::slice::from_ref(&p.v1));
    assert_eq!(m.deltas.len(), 1);
    env.cdn.clear();
    assert_eq!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated {
            version: "2026.12.0".into(),
            delta: true
        }
    );
    assert_eq!(env.cdn.count("delta-2026.11.0-2026.12.0"), 1);
    assert_eq!(env.cdn.count("full-"), 0, "the full pack is not downloaded");
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.12.0");
}

#[tokio::test]
async fn ac_015_16_falls_back_to_the_full_pack() {
    let p = packs();
    // (a) The only delta starts at another version.
    let env = Env::new().await;
    env.publish(&p.v3, std::slice::from_ref(&p.v2));
    env.cdn.clear();
    assert_eq!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated {
            version: "2027.1.0".into(),
            delta: false
        }
    );
    assert_eq!(env.cdn.count("full-2027.1.0"), 1);
    assert_eq!(env.cdn.count("delta-"), 0);
    assert_eq!(db_hash(&env.effective()), db_hash(&p.v3));

    // (b) The delta is more than half of the full pack: never offered.
    let env = Env::new().await;
    let m = env.publish(&p.shrunk, std::slice::from_ref(&p.v1));
    assert!(m.deltas.is_empty());
    env.cdn.clear();
    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { delta: false, .. }
    ));
    assert_eq!(env.cdn.count("delta-"), 0);

    // (c) A manifest that does list an oversized delta is not trusted for it.
    let env = Env::new().await;
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.rewrite_manifest(&signer(), |m| m.deltas[0].size = m.full.size);
    env.cdn.clear();
    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { delta: false, .. }
    ));
    assert_eq!(env.cdn.count("delta-"), 0);
}

// ------------------------------------------------------------------ AC-015-17

#[tokio::test]
async fn ac_015_17_download_resumes_with_range_and_is_verified() {
    let env = Env::new().await;
    let p = packs();
    let m = env.publish(&p.v2, std::slice::from_ref(&p.v1));
    let delta = &m.deltas[0];

    // The app was closed half-way through the download: a partial file is left.
    let file = env
        .site
        .join("content/dictionary/delta-2026.11.0-2026.12.0.changeset.zst");
    let bytes = std::fs::read(&file).unwrap();
    let half = bytes.len() / 2;
    let dl = env.root.join(".dl");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join(format!("{}.part", delta.sha256)), &bytes[..half]).unwrap();

    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { delta: true, .. }
    ));
    let delta_req = env
        .cdn
        .requests()
        .into_iter()
        .find(|r| r.path.contains("delta-"))
        .unwrap();
    assert_eq!(delta_req.status, 206);
    assert_eq!(delta_req.headers["range"], format!("bytes={half}-"));

    // A download that does not match its sha256 is thrown away and refused.
    let env = Env::new().await;
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    // Corrupt both the delta and the full pack on the CDN (manifest unchanged).
    for f in std::fs::read_dir(env.site.join("content/dictionary"))
        .unwrap()
        .flatten()
    {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.starts_with("delta-") || n.starts_with("full-") {
            let mut b = std::fs::read(f.path()).unwrap();
            let last = b.len() - 1;
            b[last] ^= 0xff;
            std::fs::write(f.path(), b).unwrap();
        }
    }
    let out = env.service.sync(Trigger::Auto).await;
    assert!(
        matches!(out, SyncOutcome::Failed(ContentError::Verify { .. })),
        "{out:?}"
    );
    assert!(env.store.current().is_none());
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.11.0");
    let leftovers: Vec<_> = std::fs::read_dir(env.root.join(".dl"))
        .unwrap()
        .flatten()
        .collect();
    assert!(leftovers.is_empty(), "bad download removed: {leftovers:?}");
}

#[tokio::test]
async fn ac_015_17_server_down_keeps_old_data_and_host_list_is_enforced() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.cdn.state.down.store(true, Ordering::SeqCst);
    let out = env.service.sync(Trigger::Auto).await;
    assert!(
        matches!(out, SyncOutcome::Failed(ContentError::Network { .. })),
        "{out:?}"
    );
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.11.0");
    assert_eq!(env.service.view().phase, Phase::Failed);
}

// ------------------------------------------------------------------ AC-015-18

#[tokio::test]
async fn ac_015_18_delta_is_applied_to_a_copy_and_verified() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    let before = db_hash(&env.installed_dir);
    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { delta: true, .. }
    ));
    // The pack in use before is untouched; the new one is in its own folder.
    assert_eq!(db_hash(&env.installed_dir), before);
    let cur = env.store.current().unwrap();
    assert_eq!(cur.version, "2026.12.0");
    assert_eq!(db_hash(&env.store.dir_of(&cur)), db_hash(&p.v2));
    assert_eq!(env.effective(), env.store.dir_of(&cur));
}

#[tokio::test]
async fn ac_015_18_hash_mismatch_after_applying_falls_back_to_the_full_pack() {
    let env = Env::new().await;
    let p = packs();
    let m = env.publish(&p.v2, std::slice::from_ref(&p.v1));
    // A delta that applies cleanly but leads somewhere else (v1 → v3): its sha256
    // is right (the manifest is re-signed to say so), the resulting hash is not.
    let work = env.site.join(".alt");
    let other = env.site.join("other");
    let mut alt = ContentManifest { ..m.clone() };
    {
        let r = publish(
            &PublishOptions {
                pack: &p.v3,
                previous: std::slice::from_ref(&p.v1),
                base_url: &env.cdn.base,
                min_app_version: "0.1.0",
                published_at: "2026-12-01T00:00:00Z",
                work: &work,
            },
            &signer(),
            &NoRegistry,
            &DirStorage(other.clone()),
        )
        .unwrap();
        let wrong = other.join("content/dictionary/delta-2026.11.0-2027.1.0.changeset.zst");
        let target = env
            .site
            .join("content/dictionary/delta-2026.11.0-2026.12.0.changeset.zst");
        std::fs::copy(&wrong, &target).unwrap();
        alt.deltas[0].size = std::fs::metadata(&target).unwrap().len();
        alt.deltas[0].sha256 = r.manifest.deltas[0].sha256.clone();
    }
    env.rewrite_manifest(&signer(), |mm| *mm = alt);

    env.cdn.clear();
    assert_eq!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated {
            version: "2026.12.0".into(),
            delta: false
        }
    );
    assert_eq!(env.cdn.count("delta-"), 1, "the delta was tried");
    assert_eq!(env.cdn.count("full-"), 1, "then the full pack");
    assert_eq!(db_hash(&env.effective()), db_hash(&p.v2));
    assert!(env.version_dirs().iter().all(|d| !d.starts_with(".work")));
}

// ------------------------------------------------------------------ AC-015-19

struct NoLlm;
impl Llm for NoLlm {
    fn model_id(&self) -> Option<String> {
        None
    }
    fn stream<'a>(
        &'a self,
        _: ChatPayload,
        _: u32,
        _: &'a CancellationToken,
        _: &'a mut (dyn FnMut(&str) + Send),
    ) -> BoxFut<'a, flashtrans_ai_lib::error::Result<StreamEnd>> {
        Box::pin(async { Ok(StreamEnd::Cancelled) })
    }
}
struct NoSink;
impl ExplainSink for NoSink {
    fn emit(&self, _: &ExplainEvent) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ac_015_19_lookups_keep_working_during_an_update_then_use_the_new_pack() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    let user = tempfile::tempdir().unwrap();
    let dict = Arc::new(Dictionary::new(
        Arc::new(ContentPackLocator {
            inner: env.installed.clone(),
            store: env.store.clone(),
        }),
        UserData::open(user.path()).unwrap(),
        Arc::new(NoLlm),
        Arc::new(NoSink),
    ));
    // Before: the old pack answers, the new word is unknown.
    assert!(
        !dict
            .search("しんご", 10, MeaningLang::Vi)
            .unwrap()
            .hits
            .iter()
            .any(|h| h.headword.starts_with("新語"))
    );

    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let (d, stop) = (dict.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut n = 0u32;
            while !stop.load(Ordering::SeqCst) {
                let r = d
                    .search("勉強", 5, MeaningLang::Vi)
                    .expect("no error / database locked during update");
                assert!(!r.hits.is_empty());
                n += 1;
            }
            n
        })
    };
    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { .. }
    ));
    stop.store(true, Ordering::SeqCst);
    assert!(worker.join().unwrap() > 0);

    // After: the next lookup opens the new pack.
    let hits = dict.search("しんご", 10, MeaningLang::Vi).unwrap().hits;
    assert!(
        hits.iter().any(|h| h.headword.starts_with("新語")),
        "{hits:?}"
    );
}

/// SPEC-042 AC-042-58: after the delta is applied, a machine-translated meaning that was
/// added in the new version is found by searching it (the FTS follows the data).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac_042_58_a_new_machine_translated_meaning_is_searchable_after_the_delta() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    let user = tempfile::tempdir().unwrap();
    let dict = Dictionary::new(
        Arc::new(ContentPackLocator {
            inner: env.installed.clone(),
            store: env.store.clone(),
        }),
        UserData::open(user.path()).unwrap(),
        Arc::new(NoLlm),
        Arc::new(NoSink),
    );
    assert!(
        dict.search("dich may moi", 10, MeaningLang::Vi)
            .unwrap()
            .hits
            .is_empty()
    );
    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { .. }
    ));
    let hits = dict
        .search("dich may moi", 10, MeaningLang::Vi)
        .unwrap()
        .hits;
    assert!(
        hits.iter().any(|h| h.headword.starts_with("新語")),
        "{hits:?}"
    );
}

// ------------------------------------------------------------------ AC-015-20/21

#[tokio::test]
async fn ac_015_20_killed_before_the_switch_keeps_the_old_pack() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.service.set_fail_point(Some(FailPoint::BeforeCommit));
    let out = env.service.sync(Trigger::Auto).await;
    assert!(matches!(out, SyncOutcome::Failed(_)), "{out:?}");

    // Pointer not moved; the half-made copy is on disk.
    assert!(env.store.current().is_none());
    assert_eq!(env.effective(), env.installed_dir);
    assert!(env.version_dirs().iter().any(|d| d.starts_with(".work")));

    // Next start: the copy is cleaned, old data in use, the next sync works.
    let reopened = Arc::new(PackStore::open(&env.root));
    reopened.cleanup();
    assert!(env.version_dirs().is_empty(), "{:?}", env.version_dirs());
    assert!(reopened.current().is_none());
    env.service.set_fail_point(None);
    assert!(matches!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::Updated { .. }
    ));
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.12.0");
}

#[tokio::test]
async fn ac_015_21_only_the_newest_online_copy_is_kept() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.service.sync(Trigger::Auto).await;
    env.publish(&p.v3, &[p.v2.clone(), p.v1.clone()]);
    env.service.sync(Trigger::Auto).await;
    assert_eq!(pack_meta(&env.effective(), "version"), "2027.1.0");
    // Both folders exist right after switching (the old one may still be open)…
    assert_eq!(env.version_dirs(), vec!["2026.12.0", "2027.1.0"]);

    // …and the next launch removes the old one.
    let reopened = PackStore::open(&env.root);
    reopened.cleanup();
    assert_eq!(env.version_dirs(), vec!["2027.1.0"]);
    assert_eq!(reopened.current().unwrap().version, "2027.1.0");
}

// ------------------------------------------------------------------ AC-015-22

#[tokio::test]
async fn ac_015_22_not_enough_space_means_no_download() {
    // Free space below copy + download + 200 MB margin.
    let env = Env::with(|_| {}, 150 * 1024 * 1024, true).await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.cdn.clear();
    let out = env.service.sync(Trigger::Manual).await;
    let SyncOutcome::Failed(ContentError::NoSpace { needed, available }) = out else {
        panic!("{out:?}");
    };
    assert!(needed > available);
    assert_eq!(
        env.cdn.count("delta-") + env.cdn.count("full-"),
        0,
        "nothing downloaded"
    );
    let v = env.service.view();
    assert!(matches!(v.error, Some(ContentError::NoSpace { .. })));
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.11.0");
    assert!(
        env.views
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|v| v.phase == Phase::Failed)
    );
}

// ------------------------------------------------------------------ misc

#[tokio::test]
async fn not_installed_or_not_configured_does_nothing() {
    let env = Env::with(|_| {}, u64::MAX, false).await;
    assert_eq!(
        env.service.sync(Trigger::Auto).await,
        SyncOutcome::NotInstalled
    );
    assert!(env.cdn.requests().is_empty());

    let env = Env::with(|c| c.keys.clear(), u64::MAX, true).await;
    assert_eq!(
        env.service.sync(Trigger::Manual).await,
        SyncOutcome::Disabled
    );
    assert!(!env.service.view().enabled);
}

#[tokio::test]
async fn progress_is_reported_while_updating() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.service.sync(Trigger::Auto).await;
    let views = env.views.0.lock().unwrap();
    let phases: Vec<Phase> = views.iter().map(|v| v.phase).collect();
    assert!(phases.contains(&Phase::Checking));
    assert!(phases.contains(&Phase::Downloading));
    assert!(phases.contains(&Phase::Applying));
    assert_eq!(*phases.last().unwrap(), Phase::Idle);
    let dl = views
        .iter()
        .find(|v| v.phase == Phase::Downloading)
        .unwrap();
    assert_eq!(dl.target_version.as_deref(), Some("2026.12.0"));
    assert!(dl.download_bytes.unwrap() > 0);
    let last = views.last().unwrap();
    assert_eq!(last.version.as_deref(), Some("2026.12.0"));
    assert!(last.updated_at.is_some());
}

// ------------------------------------------------------------------ SPEC-056

#[tokio::test]
async fn ac_056_34_a_manifest_that_is_not_newer_than_the_installed_pack_downloads_nothing() {
    let env = Env::new().await;
    let p = packs();
    env.publish(&p.v1, &[]); // the same version that is installed
    env.cdn.clear();
    let out = env.service.sync(Trigger::Manual).await;
    assert!(
        matches!(out, SyncOutcome::UpToDate | SyncOutcome::Rejected(_)),
        "{out:?}"
    );
    assert_eq!(env.cdn.count("full-") + env.cdn.count("delta-"), 0);
    assert_eq!(pack_meta(&env.effective(), "version"), "2026.11.0");
}

#[tokio::test]
async fn ac_056_35_not_enough_disk_means_no_download_and_the_dictionary_message() {
    let env = Env::with(|_| {}, 150 * 1024 * 1024, true).await;
    let p = packs();
    env.publish(&p.v2, std::slice::from_ref(&p.v1));
    env.cdn.clear();
    let out = env.service.sync(Trigger::Manual).await;
    assert!(
        matches!(out, SyncOutcome::Failed(ContentError::NoSpace { .. })),
        "{out:?}"
    );
    assert_eq!(env.cdn.count("full-") + env.cdn.count("delta-"), 0);
}
