//! The update flow (SPEC-015 §3): manifest → verify → plan (delta or full) →
//! space check → download → verify → apply to a copy → verify hash → switch.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flashtrans_contentpack as cp;
use flashtrans_protocol::{
    ContentManifest, MAX_MANIFEST_BYTES, TrustedKey, compare_str, parse_trusted_keys, pick_delta,
    validate_manifest, verify_manifest,
};
use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use tokio_util::sync::CancellationToken;

use super::locator::effective_dir;
use super::pointer::{BaseId, PackStore, Pointer};
use super::{CHANNEL, ContentError, ContentView, MANIFEST_PATH, Phase};
use crate::dictionary::PackLocator;
use crate::models::catalog::HostPolicy;
use crate::models::download::{self, Downloader, Fetch};
use crate::models::{NetPolicy, RetryPolicy, SystemInfo};
use crate::net::{HttpClient, HttpOptions, Redirect};

/// AC-056-33: a pack URL on `github.com` must be `https://github.com/<repo>/releases/download/dict-<ver>/<file>`.
/// Other hosts (a test server) are left to the host allow-list.
pub fn pack_url_ok(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    if u.host_str() != Some(crate::net::GITHUB_HOST) {
        return true;
    }
    let prefix = format!("{}dict-", crate::release_source::relpath());
    let path = u.path();
    let tail = path.strip_prefix(prefix.as_str());
    u.scheme() == "https"
        && !url.to_ascii_lowercase().contains("%2e")
        && tail.is_some_and(|t| t.contains('/') && !t.contains("..") && !t.starts_with('/'))
}

/// Free disk kept on top of the copy and the download (AC-015-22).
pub const MARGIN_BYTES: u64 = 200 * 1024 * 1024;
/// Largest archive the app will fetch for one pack.
const MAX_FULL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Estimated unpacked size of a full pack, in multiples of the download.
const UNPACK_FACTOR: u64 = 3;

#[derive(Debug, Clone)]
pub struct ContentConfig {
    /// URL root of the content files; `None` = online updates are off.
    pub base_url: Option<String>,
    /// Content signing keys built into the app (not the catalog / update keys).
    pub keys: Vec<TrustedKey>,
    /// Hosts the app may fetch content from.
    pub hosts: Vec<String>,
    pub app_version: String,
    /// Plain `http://127.0.0.1` for tests and local development only.
    pub allow_loopback_http: bool,
    pub interval: Duration,
    pub margin_bytes: u64,
    pub retry: RetryPolicy,
    pub manifest_timeout: Duration,
}

impl ContentConfig {
    pub fn new(base_url: Option<&str>, keys: Vec<TrustedKey>, app_version: &str) -> Self {
        let base_url = base_url
            .map(|u| u.trim().trim_end_matches('/').to_string())
            .filter(|u| !u.is_empty());
        let hosts = base_url
            .as_deref()
            .and_then(|u| reqwest::Url::parse(u).ok())
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .into_iter()
            .collect();
        Self {
            base_url,
            keys,
            hosts,
            app_version: app_version.to_string(),
            allow_loopback_http: false,
            interval: Duration::from_secs(24 * 3600),
            margin_bytes: MARGIN_BYTES,
            retry: RetryPolicy::default(),
            manifest_timeout: Duration::from_secs(20),
        }
    }

    /// Build-time settings: the manifests of this release repo (SPEC-056 AC-056-32) and
    /// `FLASHTRANS_CONTENT_PUBKEYS` (`<key_id>:<base64>,…`). Missing or invalid keys switch
    /// online updates off. Files come from GitHub (`dict-<ver>` releases) through its asset
    /// hosts, so those hosts are allowed here too; the embedded allow-list (exact hosts + path)
    /// still applies on top in a release build.
    pub fn from_build(app_version: &str) -> Self {
        let keys = match option_env!("FLASHTRANS_CONTENT_PUBKEYS").map(parse_trusted_keys) {
            Some(Ok(k)) => k,
            Some(Err(e)) => {
                eprintln!("[content] ignoring FLASHTRANS_CONTENT_PUBKEYS: {e}");
                Vec::new()
            }
            None => Vec::new(),
        };
        let base = crate::release_source::manifest_base();
        let mut cfg = Self::new(Some(base.trim_end_matches('/')), keys, app_version);
        let mut hosts = vec![crate::net::GITHUB_HOST.to_string()];
        hosts.extend(crate::net::GITHUB_ASSET_HOSTS.iter().map(|h| h.to_string()));
        if cfg!(debug_assertions)
            && let Some(h) = cfg.hosts.first().cloned()
            && !hosts.contains(&h)
        {
            hosts.push(h);
        }
        cfg.hosts = hosts;
        cfg.allow_loopback_http = cfg!(debug_assertions);
        cfg
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// Start-up and the 24-hour timer: obeys "Tự động cập nhật dữ liệu".
    Auto,
    /// The "Kiểm tra cập nhật" button: always runs.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// No build-time URL / key.
    Disabled,
    /// Automatic updates are off and this was an automatic check.
    Skipped,
    /// No dictionary pack is installed: nothing to update.
    NotInstalled,
    /// Another sync is running.
    Busy,
    UpToDate,
    Updated {
        version: String,
        delta: bool,
    },
    /// The manifest was not trusted (signature, host, version…): ignored.
    Rejected(String),
    Failed(ContentError),
}

/// Test hook: stop at a point where a real app would be killed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailPoint {
    /// After the copy is fully built and verified, before the pointer moves.
    BeforeCommit,
}

pub trait ContentSink: Send + Sync {
    fn emit(&self, view: &ContentView);
}

pub struct ContentDeps {
    pub store: Arc<PackStore>,
    /// The pack installed through the model store (the base of the first delta).
    pub installed: Arc<dyn PackLocator>,
    pub sink: Arc<dyn ContentSink>,
    /// Current value of "Tự động cập nhật dữ liệu".
    pub auto_update: Arc<dyn Fn() -> bool + Send + Sync>,
    pub system: Arc<dyn SystemInfo>,
}

pub struct ContentService {
    cfg: ContentConfig,
    deps: ContentDeps,
    client: Option<HttpClient>,
    downloader: Option<Downloader>,
    run_lock: tokio::sync::Mutex<()>,
    view: Mutex<ContentView>,
    fail_point: Mutex<Option<FailPoint>>,
    token: CancellationToken,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn pack_version(dir: &Path) -> Option<String> {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(cp::DB_FILE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    cp::read_meta(&db, "version").ok().flatten()
}

impl ContentService {
    pub fn new(cfg: ContentConfig, deps: ContentDeps) -> Arc<Self> {
        let net = NetPolicy {
            allow_loopback_http: cfg.allow_loopback_http,
        };
        let policy = HostPolicy::new(cfg.hosts.clone(), net);
        let usable = cfg.base_url.is_some()
            && !cfg.keys.is_empty()
            && cfg
                .base_url
                .as_deref()
                .is_some_and(|b| policy.check(&format!("{b}/{MANIFEST_PATH}")).is_ok());
        let client = usable.then(|| {
            HttpClient::new(
                policy.clone(),
                HttpOptions {
                    connect_timeout: Duration::from_secs(10),
                    redirect: Redirect::Checked { max: 5 },
                    ..HttpOptions::default()
                },
            )
        });
        let downloader = client
            .as_ref()
            .and_then(|_| Downloader::new(policy, cfg.retry).ok());
        let view = ContentView {
            channel: CHANNEL,
            enabled: client.is_some(),
            auto_update: true,
            installed: false,
            version: None,
            updated_at: None,
            phase: Phase::Idle,
            target_version: None,
            download_bytes: None,
            done_bytes: 0,
            error: None,
        };
        Arc::new(Self {
            cfg,
            deps,
            client,
            downloader,
            run_lock: tokio::sync::Mutex::new(()),
            view: Mutex::new(view),
            fail_point: Mutex::new(None),
            token: CancellationToken::new(),
        })
    }

    #[doc(hidden)]
    pub fn set_fail_point(&self, point: Option<FailPoint>) {
        *lock(&self.fail_point) = point;
    }

    /// Stops a running download (app exit).
    pub fn shutdown(&self) {
        self.token.cancel();
    }

    /// Current state for the UI, with the installed version read fresh.
    pub fn view(&self) -> ContentView {
        self.refresh_installed();
        lock(&self.view).clone()
    }

    fn refresh_installed(&self) {
        let installed = self.deps.installed.pack_dir();
        let (version, updated_at) = match &installed {
            None => (None, None),
            Some(dir) => {
                let eff = effective_dir(&self.deps.store, dir);
                let updated = self
                    .deps
                    .store
                    .current()
                    .filter(|p| self.deps.store.dir_of(p) == eff)
                    .map(|p| p.updated_at);
                (pack_version(&eff), updated)
            }
        };
        let auto = (self.deps.auto_update)();
        let mut v = lock(&self.view);
        v.installed = installed.is_some();
        v.version = version;
        v.updated_at = updated_at;
        v.auto_update = auto;
    }

    fn update(&self, f: impl FnOnce(&mut ContentView)) {
        let snapshot = {
            let mut v = lock(&self.view);
            f(&mut v);
            v.clone()
        };
        self.deps.sink.emit(&snapshot);
    }

    /// Start-up then every `interval`: automatic checks (they obey the setting).
    pub async fn run(self: Arc<Self>) {
        loop {
            self.sync(Trigger::Auto).await;
            tokio::select! {
                () = tokio::time::sleep(self.cfg.interval) => {}
                () = self.token.cancelled() => return,
            }
        }
    }

    pub async fn sync(&self, trigger: Trigger) -> SyncOutcome {
        if self.client.is_none() {
            return SyncOutcome::Disabled;
        }
        if trigger == Trigger::Auto && !(self.deps.auto_update)() {
            return SyncOutcome::Skipped;
        }
        let Ok(_guard) = self.run_lock.try_lock() else {
            return SyncOutcome::Busy;
        };
        self.refresh_installed();
        self.update(|v| {
            v.phase = Phase::Checking;
            v.error = None;
            v.target_version = None;
            v.download_bytes = None;
            v.done_bytes = 0;
        });
        let outcome = self.sync_inner().await;
        self.refresh_installed();
        self.update(|v| {
            v.target_version = None;
            v.download_bytes = None;
            match &outcome {
                SyncOutcome::Failed(ContentError::Cancelled) => {
                    v.phase = Phase::Idle;
                    v.error = None;
                }
                SyncOutcome::Failed(e) => {
                    v.phase = Phase::Failed;
                    v.error = Some(e.clone());
                }
                _ => {
                    v.phase = Phase::Idle;
                    v.error = None;
                }
            }
        });
        outcome
    }

    async fn sync_inner(&self) -> SyncOutcome {
        let store = &self.deps.store;
        let Some(installed) = self.deps.installed.pack_dir() else {
            return SyncOutcome::NotInstalled;
        };
        let base_dir = effective_dir(store, &installed);
        let Some(local) = pack_version(&base_dir) else {
            return SyncOutcome::NotInstalled;
        };

        let mut state = store.load_state();
        let reply = match self
            .fetch_manifest(
                state
                    .etag
                    .as_deref()
                    .filter(|_| state.etag_for.as_deref() == Some(local.as_str())),
            )
            .await
        {
            Ok(r) => r,
            Err(e) => return SyncOutcome::Failed(e),
        };
        state.last_check = Some(now_secs());
        let (bytes, etag) = match reply {
            ManifestReply::NotModified => {
                store.save_state(&state);
                return SyncOutcome::UpToDate;
            }
            ManifestReply::Fresh { bytes, etag } => (bytes, etag),
        };
        let manifest = match self.check_manifest(&bytes) {
            Ok(m) => m,
            Err(why) => {
                eprintln!("[content] manifest ignored: {why}");
                return SyncOutcome::Rejected(why);
            }
        };
        match compare_str(&manifest.latest, &local) {
            Ok(std::cmp::Ordering::Greater) => {}
            Ok(_) => {
                state.etag = etag;
                state.etag_for = Some(local.clone());
                store.save_state(&state);
                return SyncOutcome::UpToDate;
            }
            Err(_) => {
                return SyncOutcome::Rejected(format!("unusable version {:?}", manifest.latest));
            }
        }

        match self.install(&manifest, &installed, &base_dir, &local).await {
            Ok(delta) => {
                state.etag = etag;
                state.etag_for = Some(manifest.latest.clone());
                store.save_state(&state);
                SyncOutcome::Updated {
                    version: manifest.latest,
                    delta,
                }
            }
            Err(e) => {
                store.save_state(&state);
                eprintln!("[content] update to {} failed: {e}", manifest.latest);
                SyncOutcome::Failed(e)
            }
        }
    }

    fn check_manifest(&self, bytes: &[u8]) -> Result<ContentManifest, String> {
        let m = verify_manifest(bytes, &self.cfg.keys).map_err(|e| e.to_string())?;
        if m.channel != CHANNEL {
            return Err(format!("wrong channel {:?}", m.channel));
        }
        validate_manifest(&m, &self.cfg.hosts, self.cfg.allow_loopback_http)
            .map_err(|e| e.join("; "))?;
        if m.full.size > MAX_FULL_BYTES {
            return Err("pack too large".into());
        }
        // AC-056-33: on github.com only this repo's `dict-<version>` releases.
        for url in std::iter::once(&m.full.url).chain(m.deltas.iter().map(|d| &d.url)) {
            if !pack_url_ok(url) {
                return Err(format!(
                    "pack url outside {}dict-*: {url}",
                    crate::release_source::relpath()
                ));
            }
        }
        match compare_str(&self.cfg.app_version, &m.min_app_version) {
            Ok(std::cmp::Ordering::Less) => {
                return Err(format!("needs app {} or newer", m.min_app_version));
            }
            Ok(_) => {}
            Err(_) => return Err("unreadable app version".into()),
        }
        Ok(m)
    }

    async fn fetch_manifest(&self, etag: Option<&str>) -> Result<ManifestReply, ContentError> {
        let client = self.client.as_ref().expect("checked by sync");
        let base = self.cfg.base_url.as_deref().unwrap_or_default();
        let net = |e: reqwest::Error| ContentError::Network {
            message: crate::net::NetError::from_reqwest(&e).to_string(),
        };
        // The only header we add: `If-None-Match`. No cookie, no identifier.
        let resp = client
            .send(
                reqwest::Method::GET,
                &format!("{base}/{MANIFEST_PATH}"),
                |req| {
                    let req = req.timeout(self.cfg.manifest_timeout);
                    match etag {
                        Some(t) => req.header(IF_NONE_MATCH, t),
                        None => req,
                    }
                },
            )
            .await
            .map_err(|e| ContentError::Network {
                message: e.to_string(),
            })?;
        match resp.status() {
            StatusCode::NOT_MODIFIED => return Ok(ManifestReply::NotModified),
            StatusCode::OK => {}
            s => {
                return Err(ContentError::Network {
                    message: format!("HTTP {s}"),
                });
            }
        }
        let etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut bytes = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(net)?;
            if bytes.len() + chunk.len() > MAX_MANIFEST_BYTES {
                return Err(ContentError::Network {
                    message: "manifest too large".into(),
                });
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(ManifestReply::Fresh { bytes, etag })
    }

    /// Delta when one fits, else (or when the delta turns out unusable) the
    /// full pack. Returns whether the delta was the one that worked.
    async fn install(
        &self,
        m: &ContentManifest,
        installed: &Path,
        base_dir: &Path,
        local: &str,
    ) -> Result<bool, ContentError> {
        let delta_ok = match pick_delta(m, local) {
            Some(d) => {
                // The pieces a changeset cannot carry must be the same.
                let base = base_dir.to_path_buf();
                let aux = tokio::task::spawn_blocking(move || cp::aux_hash(&base))
                    .await
                    .map_err(|e| ContentError::Io {
                        message: e.to_string(),
                    })?;
                aux.is_ok_and(|a| a == m.aux_hash).then_some(d)
            }
            None => None,
        };
        if let Some(d) = delta_ok {
            match self
                .attempt(m, installed, base_dir, Some((&d.url, d.size, &d.sha256)))
                .await
            {
                Ok(()) => return Ok(true),
                // Bad delta (checksum, hash after applying): fall back to the full pack.
                Err(ContentError::Verify { message }) => {
                    eprintln!("[content] delta unusable ({message}); fetching the full pack");
                }
                Err(e) => return Err(e),
            }
        }
        self.attempt(m, installed, base_dir, None).await?;
        Ok(false)
    }

    /// One try: `delta` = (url, size, sha256) or `None` for the full pack.
    async fn attempt(
        &self,
        m: &ContentManifest,
        installed: &Path,
        base_dir: &Path,
        delta: Option<(&String, u64, &String)>,
    ) -> Result<(), ContentError> {
        let store = &self.deps.store;
        let (url, size, sha) = match delta {
            Some((u, s, h)) => (u.as_str(), s, h.as_str()),
            None => (m.full.url.as_str(), m.full.size, m.full.sha256.as_str()),
        };

        // Space for the download, the copy and a margin (AC-015-22).
        let copy_bytes = match delta {
            Some(_) => std::fs::metadata(base_dir.join(cp::DB_FILE))
                .map(|x| x.len())
                .unwrap_or(0),
            None => m.full.size.saturating_mul(UNPACK_FACTOR),
        };
        let needed = size
            .saturating_add(copy_bytes)
            .saturating_add(self.cfg.margin_bytes);
        let available = self.deps.system.free_disk_bytes(store.root());
        if available < needed {
            return Err(ContentError::NoSpace { needed, available });
        }

        self.update(|v| {
            v.phase = Phase::Downloading;
            v.target_version = Some(m.latest.clone());
            v.download_bytes = Some(size);
            v.done_bytes = 0;
        });
        let part = self.download(url, size, sha).await?;

        self.update(|v| v.phase = Phase::Applying);
        let work = store.work_dir(&m.latest);
        let (base, part2, work2, manifest) = (
            base_dir.to_path_buf(),
            part.clone(),
            work.clone(),
            m.clone(),
        );
        let is_delta = delta.is_some();
        let built = tokio::task::spawn_blocking(move || {
            if is_delta {
                build_from_delta(&base, &part2, &work2, &manifest)
            } else {
                build_from_full(&part2, &work2, &manifest)
            }
        })
        .await
        .map_err(|e| ContentError::Io {
            message: e.to_string(),
        })?;
        if let Err(e) = built {
            let _ = std::fs::remove_dir_all(&work);
            return Err(e);
        }

        if *lock(&self.fail_point) == Some(FailPoint::BeforeCommit) {
            // Simulated crash: the copy stays on disk, the pointer is untouched.
            return Err(ContentError::Cancelled);
        }

        // Switch: the new folder takes its place, then the pointer moves (atomic).
        let target = store.version_dir(&m.latest);
        if target.exists() {
            std::fs::remove_dir_all(&target)?;
        }
        std::fs::rename(&work, &target)?;
        store.commit(Pointer {
            version: m.latest.clone(),
            dir: m.latest.clone(),
            updated_at: now_secs(),
            base: Some(BaseId::of(installed)),
        })?;
        // The download is used up.
        let _ = std::fs::remove_file(&part);
        Ok(())
    }

    /// Downloads into `.dl/<sha256>.part` (resumable, Range) and checks sha256.
    async fn download(&self, url: &str, size: u64, sha: &str) -> Result<PathBuf, ContentError> {
        let dir = self.deps.store.downloads_dir();
        std::fs::create_dir_all(&dir)?;
        let part = dir.join(format!("{sha}.part"));
        let downloader = self.downloader.as_ref().expect("checked by sync");
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut on_bytes = |done: u64| {
            if last.elapsed() >= Duration::from_millis(200) || done >= size {
                last = Instant::now();
                self.update(|v| v.done_bytes = done);
            }
        };
        match downloader
            .fetch_file(url, &part, size, &self.token, &mut on_bytes)
            .await
        {
            Ok(Fetch::Done) => {}
            Ok(Fetch::Cancelled) => return Err(ContentError::Cancelled),
            Err(e) => {
                return Err(ContentError::Network {
                    message: e.to_string(),
                });
            }
        }
        match download::sha256_file(&part, &self.token).await {
            Ok(Some(h)) if h == sha => Ok(part),
            Ok(Some(_)) => {
                let _ = std::fs::remove_file(&part);
                Err(ContentError::Verify {
                    message: "downloaded file does not match its sha256".into(),
                })
            }
            Ok(None) => Err(ContentError::Cancelled),
            Err(e) => Err(ContentError::Io {
                message: e.to_string(),
            }),
        }
    }
}

enum ManifestReply {
    NotModified,
    Fresh {
        bytes: Vec<u8>,
        etag: Option<String>,
    },
}

fn verify_err(e: impl std::fmt::Display) -> ContentError {
    ContentError::Verify {
        message: e.to_string(),
    }
}

/// Copy of the current pack + the changeset applied; the result must hash to
/// the manifest's `content_hash` (AC-015-18).
fn build_from_delta(
    base: &Path,
    part: &Path,
    work: &Path,
    m: &ContentManifest,
) -> Result<(), ContentError> {
    if work.exists() {
        std::fs::remove_dir_all(work)?;
    }
    cp::link_or_copy_tree(base, work, &[cp::DB_FILE]).map_err(verify_err)?;
    let raw = work.join("changeset.tmp");
    cp::unzstd_file(part, &raw).map_err(verify_err)?;
    let changeset = std::fs::read(&raw)?;
    std::fs::remove_file(&raw)?;
    cp::apply_changeset(&work.join(cp::DB_FILE), &changeset).map_err(verify_err)?;
    verify_pack(work, m, false)
}

fn build_from_full(part: &Path, work: &Path, m: &ContentManifest) -> Result<(), ContentError> {
    if work.exists() {
        std::fs::remove_dir_all(work)?;
    }
    cp::unpack_tar_zst(part, work).map_err(verify_err)?;
    verify_pack(work, m, true)
}

fn verify_pack(dir: &Path, m: &ContentManifest, check_aux: bool) -> Result<(), ContentError> {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(cp::DB_FILE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(verify_err)?;
    let hash = cp::content_hash(&db).map_err(verify_err)?;
    if hash != m.content_hash {
        return Err(verify_err("content hash does not match the manifest"));
    }
    if cp::read_meta(&db, "version")
        .map_err(verify_err)?
        .as_deref()
        != Some(m.latest.as_str())
    {
        return Err(verify_err("pack version does not match the manifest"));
    }
    if check_aux && cp::aux_hash(dir).map_err(verify_err)? != m.aux_hash {
        return Err(verify_err("pack files do not match the manifest"));
    }
    Ok(())
}

#[cfg(test)]
mod url_tests {
    use super::*;

    fn gh(rest: &str) -> String {
        format!("https://github.com/{}{rest}", crate::release_source::REPO)
    }

    #[test]
    fn ac_056_33_pack_urls_must_be_dict_releases_of_this_repo() {
        assert!(pack_url_ok(&gh(
            "/releases/download/dict-2026.12.0/full-2026.12.0.tar.zst"
        )));
        for bad in [
            gh("/releases/download/v1.3.0/full.tar.zst"),
            gh("/releases/download/manifests/full.tar.zst"),
            gh("/releases/download/dict-1/../../x"),
            gh("/releases/download/dict-%2e%2e/x"),
            "https://github.com/other/repo/releases/download/dict-1/f".to_string(),
            "http://github.com/x".to_string(),
            "not a url".to_string(),
        ] {
            assert!(!pack_url_ok(&bad), "{bad}");
        }
        // a non-GitHub host is left to the host allow-list
        assert!(pack_url_ok(
            "http://127.0.0.1:1/content/dictionary/full.tar.zst"
        ));
    }

    #[test]
    fn ac_056_32_manifest_is_a_flat_asset_name() {
        assert!(!MANIFEST_PATH.contains('/'));
        assert_eq!(MANIFEST_PATH, "content-dictionary.manifest.signed.json");
    }
}
