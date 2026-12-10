//! Test support for SPEC-006: a scriptable local HTTP file server, fake system
//! info, an event recorder and catalog builders.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use flashtrans_ai_lib::models::{
    Catalog, EventSink, ModelState, ModelStore, NetPolicy, ProgressEvent, RetryPolicy, StoreConfig,
    SystemInfo,
};
use sha2::{Digest, Sha256};

// ---------- deterministic data ----------

pub fn data(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ---------- fake server ----------

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub support_range: bool,
    /// Answer HTTP 500 to this many upcoming requests.
    pub fail_next: usize,
    /// Answer HTTP 500 to every request.
    pub fail_always: bool,
    /// Answer HTTP 500 to every request after the first N.
    pub fail_after_requests: Option<usize>,
    /// Abort the connection after this many body bytes, for the next request only.
    pub drop_after_once: Option<usize>,
    pub chunk_size: usize,
    pub chunk_delay: Duration,
    /// Redirect every request to this URL.
    pub redirect_to: Option<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            support_range: true,
            fail_next: 0,
            fail_always: false,
            fail_after_requests: None,
            drop_after_once: None,
            chunk_size: 64 * 1024,
            chunk_delay: Duration::ZERO,
            redirect_to: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RequestLog {
    pub name: String,
    pub range: Option<String>,
}

struct ServerState {
    files: Mutex<HashMap<String, Vec<u8>>>,
    config: Mutex<ServerConfig>,
    log: Mutex<Vec<RequestLog>>,
    requests: AtomicUsize,
}

pub struct FakeServer {
    pub base: String,
    pub port: u16,
    state: Arc<ServerState>,
}

impl FakeServer {
    pub async fn start(config: ServerConfig) -> Self {
        let state = Arc::new(ServerState {
            files: Mutex::new(HashMap::new()),
            config: Mutex::new(config),
            log: Mutex::new(Vec::new()),
            requests: AtomicUsize::new(0),
        });
        let app = Router::new()
            .route("/f/{name}", axum::routing::get(serve))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            port,
            state,
        }
    }

    pub fn add(&self, name: &str, bytes: Vec<u8>) -> String {
        self.state.files.lock().unwrap().insert(name.into(), bytes);
        format!("{}/f/{name}", self.base)
    }

    pub fn configure(&self, f: impl FnOnce(&mut ServerConfig)) {
        f(&mut self.state.config.lock().unwrap());
    }

    pub fn log(&self) -> Vec<RequestLog> {
        self.state.log.lock().unwrap().clone()
    }

    pub fn request_count(&self) -> usize {
        self.state.requests.load(Ordering::SeqCst)
    }
}

async fn serve(
    State(s): State<Arc<ServerState>>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let nth = s.requests.fetch_add(1, Ordering::SeqCst) + 1;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    s.log.lock().unwrap().push(RequestLog {
        name: name.clone(),
        range: range.clone(),
    });

    let (cfg, drop_after) = {
        let mut c = s.config.lock().unwrap();
        let snapshot = c.clone();
        if c.fail_next > 0 {
            c.fail_next -= 1;
        }
        let drop_after = c.drop_after_once.take();
        (snapshot, drop_after)
    };
    if let Some(to) = cfg.redirect_to {
        return Redirect::temporary(&to).into_response();
    }
    let over_limit = cfg.fail_after_requests.is_some_and(|n| nth > n);
    if cfg.fail_always || cfg.fail_next > 0 || over_limit {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let Some(file) = s.files.lock().unwrap().get(&name).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let total = file.len();
    let start = match (&range, cfg.support_range) {
        (Some(r), true) => r
            .strip_prefix("bytes=")
            .and_then(|r| r.strip_suffix('-'))
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n < total),
        _ => None,
    };
    let body_bytes = Bytes::from(file).slice(start.unwrap_or(0)..);
    let len = body_bytes.len();

    let limit = drop_after.unwrap_or(usize::MAX);
    let chunk = cfg.chunk_size;
    let delay = cfg.chunk_delay;
    let stream = futures_util::stream::unfold(0usize, move |sent| {
        let body_bytes = body_bytes.clone();
        async move {
            if sent >= body_bytes.len() {
                return None;
            }
            if sent >= limit {
                let err = std::io::Error::other("connection dropped by test server");
                return Some((Err::<Bytes, _>(err), usize::MAX));
            }
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let end = (sent + chunk)
                .min(body_bytes.len())
                .min(limit.max(sent + 1));
            Some((Ok(body_bytes.slice(sent..end)), end))
        }
    });

    let mut resp = Response::new(Body::from_stream(stream));
    resp.headers_mut()
        .insert(header::CONTENT_LENGTH, len.to_string().parse().unwrap());
    if let Some(start) = start {
        *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
        let cr = format!("bytes {start}-{}/{total}", total - 1);
        resp.headers_mut()
            .insert(header::CONTENT_RANGE, cr.parse().unwrap());
    }
    if cfg.support_range {
        resp.headers_mut()
            .insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    }
    resp
}

// ---------- fake system / events ----------

pub struct FakeSystem {
    pub ram_mb: u64,
    pub free_disk: u64,
    pub arch: &'static str,
    pub os: &'static str,
    pub cores: u32,
    pub features: Vec<&'static str>,
}

impl FakeSystem {
    pub fn roomy() -> Self {
        Self {
            ram_mb: 16 * 1024,
            free_disk: u64::MAX / 2,
            arch: "aarch64",
            os: "macos",
            cores: 8,
            features: vec!["neon"],
        }
    }

    pub fn with_ram(ram_mb: u64) -> Self {
        Self {
            ram_mb,
            ..Self::roomy()
        }
    }

    pub fn x86(features: &[&'static str]) -> Self {
        Self {
            arch: "x86_64",
            os: "linux",
            features: features.to_vec(),
            ..Self::roomy()
        }
    }
}

impl SystemInfo for FakeSystem {
    fn total_ram_mb(&self) -> u64 {
        self.ram_mb
    }
    fn free_disk_bytes(&self, _path: &Path) -> u64 {
        self.free_disk
    }
    fn arch(&self) -> String {
        self.arch.to_string()
    }
    fn os(&self) -> String {
        self.os.to_string()
    }
    fn physical_cores(&self) -> u32 {
        self.cores
    }
    fn cpu_features(&self) -> Vec<String> {
        self.features.iter().map(|s| s.to_string()).collect()
    }
}

#[derive(Default)]
pub struct Recorder {
    pub states: Mutex<Vec<(String, ModelState)>>,
    pub progress: Mutex<Vec<(Instant, ProgressEvent)>>,
    /// Number of `catalog_changed` events (SPEC-017).
    pub catalog_changes: AtomicUsize,
    /// Number of `active_changed` events (a model became active by itself, SPEC-038 AC-038-66).
    pub active_changes: AtomicUsize,
}

impl Recorder {
    pub fn states_of(&self, id: &str) -> Vec<String> {
        self.states
            .lock()
            .unwrap()
            .iter()
            .filter(|(i, _)| i == id)
            .map(|(_, s)| s.name().to_string())
            .collect()
    }

    pub fn progress_of(&self, id: &str) -> Vec<(Instant, ProgressEvent)> {
        self.progress
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| p.id == id)
            .cloned()
            .collect()
    }

    /// Index of the first (id, state-name) event, for ordering assertions.
    pub fn position(&self, id: &str, state: &str) -> Option<usize> {
        self.states
            .lock()
            .unwrap()
            .iter()
            .position(|(i, s)| i == id && s.name() == state)
    }
}

impl EventSink for Recorder {
    fn state_changed(&self, id: &str, state: &ModelState, _version: u64) {
        self.states
            .lock()
            .unwrap()
            .push((id.to_string(), state.clone()));
    }
    fn progress(&self, event: &ProgressEvent) {
        self.progress
            .lock()
            .unwrap()
            .push((Instant::now(), event.clone()));
    }
    fn catalog_changed(&self) {
        self.catalog_changes.fetch_add(1, Ordering::SeqCst);
    }
    fn active_changed(&self) {
        self.active_changes.fetch_add(1, Ordering::SeqCst);
    }
}

// ---------- catalog builders ----------

#[derive(Clone)]
pub struct FileSpec {
    pub path: String,
    pub url: String,
    pub bytes: Vec<u8>,
    /// Override the catalog checksum (to simulate corruption).
    pub sha256: Option<String>,
}

impl FileSpec {
    pub fn new(path: &str, url: String, bytes: Vec<u8>) -> Self {
        Self {
            path: path.into(),
            url,
            bytes,
            sha256: None,
        }
    }
}

#[derive(Clone)]
pub struct ModelSpec {
    pub id: String,
    pub kind: &'static str,
    pub ram_required_mb: u64,
    pub recommended_for: Vec<&'static str>,
    pub commercial_use: bool,
    /// Extra catalog fields (`tiers`, `runtime`, …), merged over the defaults.
    pub extra: serde_json::Value,
    pub files: Vec<FileSpec>,
}

impl ModelSpec {
    pub fn new(id: &str, kind: &'static str, files: Vec<FileSpec>) -> Self {
        Self {
            id: id.into(),
            kind,
            ram_required_mb: 1000,
            recommended_for: vec![],
            commercial_use: true,
            extra: serde_json::json!({}),
            files,
        }
    }
}

pub fn catalog_json(models: &[ModelSpec]) -> String {
    let models: Vec<_> = models
        .iter()
        .map(|m| {
            let mut v = serde_json::json!({
                "id": m.id, "version": "1", "name": format!("Model {}", m.id),
                "kind": m.kind, "runtime": "llama.cpp", "languages": ["vi", "en", "ja"],
                "ram_required_mb": m.ram_required_mb, "recommended_for": m.recommended_for,
                "license": "Apache-2.0", "commercial_use": m.commercial_use,
                "description": "test model",
                "files": m.files.iter().map(|f| serde_json::json!({
                    "path": f.path, "url": f.url, "size": f.bytes.len(),
                    "sha256": f.sha256.clone().unwrap_or_else(|| sha256_hex(&f.bytes)),
                })).collect::<Vec<_>>(),
            });
            for (k, x) in m.extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        })
        .collect();
    serde_json::json!({ "schema": 1, "allowed_hosts": ["127.0.0.1"], "models": models }).to_string()
}

pub fn fast_retry() -> RetryPolicy {
    RetryPolicy {
        retries: 3,
        base_delay: Duration::from_millis(10),
    }
}

pub fn open_store(
    root: &Path,
    models: &[ModelSpec],
    sys: FakeSystem,
    recorder: Arc<Recorder>,
    tweak: impl FnOnce(&mut StoreConfig),
) -> ModelStore {
    let (catalog, warnings) = Catalog::parse(
        &catalog_json(models),
        NetPolicy {
            allow_loopback_http: true,
        },
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut config = StoreConfig::new(root);
    config.retry = fast_retry();
    tweak(&mut config);
    ModelStore::open(catalog, Arc::new(sys), recorder, config).unwrap()
}

/// Polls until `pred` holds for the model's state, or panics after `timeout`.
pub async fn wait_for(
    store: &ModelStore,
    id: &str,
    timeout: Duration,
    pred: impl Fn(&ModelState) -> bool,
) -> ModelState {
    let deadline = Instant::now() + timeout;
    loop {
        let s = store.state(id).expect("model exists");
        if pred(&s) {
            return s;
        }
        if Instant::now() > deadline {
            panic!("timed out waiting for {id}; last state: {s:?}");
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

pub const LONG: Duration = Duration::from_secs(20);

pub async fn wait_installed(store: &ModelStore, id: &str) {
    wait_for(store, id, LONG, |s| {
        assert!(
            !matches!(s, ModelState::Failed { .. }),
            "{id} failed: {s:?}"
        );
        *s == ModelState::Installed
    })
    .await;
}

pub fn downloaded(s: &ModelState) -> u64 {
    match s {
        ModelState::Downloading {
            downloaded_bytes, ..
        }
        | ModelState::Paused {
            downloaded_bytes, ..
        } => *downloaded_bytes,
        _ => 0,
    }
}
