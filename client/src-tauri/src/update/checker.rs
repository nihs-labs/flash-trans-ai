//! Version check, offline policy cache, release notes (SPEC-013).

use crate::net::{HostPolicy, HttpClient, HttpOptions, NetPolicy, Redirect};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::signed::{self, MAX_POLICY_BYTES, MAX_RELEASES_BYTES};
use crate::release_source;
use flashtrans_protocol::{
    Channel, Platform, ReleaseNote, TrustedKey, UpdateStatus, Version, VersionPolicy, compare,
    status,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Where and how to check (AC-013-13).
#[derive(Debug, Clone)]
pub struct UpdateConfig {
    /// Base URL of the static manifests (`.../releases/download/manifests`, no trailing `/`).
    pub api_base: String,
    /// Keys that may sign `version-policy.signed.json` (the catalog keys, ADR-023 §3).
    /// Empty = the policy is never accepted (the check does nothing).
    pub keys: Vec<TrustedKey>,
    pub platform: Option<Platform>,
    pub channel: Channel,
    pub current: Version,
    pub enabled: bool,
    pub timeout: Duration,
    /// Static download page (SPEC-016), validated https (AC-013-21).
    pub download_url: Option<String>,
    /// The Microsoft Store (MSIX) build: only the Store updates the app (SPEC-057). No version check, no stored
    /// policy is applied, nothing is written to the update state.
    pub store_managed: bool,
}

impl UpdateConfig {
    /// The release manifests of this build (SPEC-056 AC-056-01), the catalog keys as policy keys,
    /// runtime `FLASHTRANS_DISABLE_UPDATE_CHECK=1` to switch checks off, and the Releases page as
    /// the manual download page.
    pub fn from_env(current: &str) -> Self {
        let mut cfg = Self::new(
            release_source::manifest_base().trim_end_matches('/'),
            current,
            std::env::var("FLASHTRANS_DISABLE_UPDATE_CHECK")
                .ok()
                .as_deref()
                != Some("1"),
        );
        cfg.keys = crate::models::FetcherConfig::build_time_keys();
        let page = format!("{}/releases", release_source::gh());
        cfg.with_download_url(Some(&page))
            .with_distribution(crate::distribution::distribution())
    }

    /// SPEC-057 AC-057-11: in the Store build the Store does the updating, so every check is off.
    pub fn with_distribution(mut self, dist: crate::distribution::Distribution) -> Self {
        self.store_managed = dist.is_store();
        if self.store_managed {
            self.enabled = false;
        }
        self
    }

    /// Sets the download page; anything but a plain https URL is dropped (AC-013-21).
    pub fn with_download_url(mut self, url: Option<&str>) -> Self {
        self.download_url = url.and_then(download_url_checked);
        if url.is_some_and(|u| !u.trim().is_empty()) && self.download_url.is_none() {
            eprintln!("[update] ignoring download page URL: must be https");
        }
        self
    }

    pub fn new(api_base: &str, current: &str, enabled: bool) -> Self {
        let os = match std::env::consts::OS {
            "macos" => "darwin",
            other => other,
        };
        let api_base = api_base.trim_end_matches('/').to_string();
        let allowed = api_url_allowed(&api_base);
        if !allowed {
            eprintln!(
                "[update] refusing API base {api_base:?}: must be https (http only for localhost)"
            );
        }
        Self {
            api_base,
            keys: Vec::new(),
            platform: Platform::from_tauri(os, std::env::consts::ARCH),
            channel: Channel::Stable,
            current: Version::parse(current).unwrap_or_else(|_| Version::zero()),
            enabled: enabled && allowed,
            timeout: Duration::from_secs(5),
            download_url: None,
            store_managed: false,
        }
    }
}

/// HTTPS only; plain HTTP is accepted for a local dev server (AC-013-04).
pub fn api_url_allowed(url: &str) -> bool {
    match reqwest::Url::parse(url) {
        Ok(u) => {
            let local = matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
            u.username().is_empty()
                && u.password().is_none()
                && (u.scheme() == "https" || (u.scheme() == "http" && local))
        }
        Err(_) => false,
    }
}

/// The download page opened from the forced-update screen: https only, no
/// credentials, must have a host (AC-013-21).
pub fn download_url_checked(url: &str) -> Option<String> {
    let url = url.trim();
    let u = reqwest::Url::parse(url).ok()?;
    let ok = u.scheme() == "https"
        && u.host_str().is_some_and(|h| !h.is_empty())
        && u.username().is_empty()
        && u.password().is_none();
    ok.then(|| u.to_string())
}

/// Retry delays after consecutive failed checks: 1, 5, 15, then 60 min (AC-013-20).
const RETRY_BACKOFF_SECS: [u64; 4] = [60, 5 * 60, 15 * 60, 60 * 60];
/// While blocked, re-ask at least this often so a lowered `min_supported`
/// unblocks quickly (AC-013-20/23).
const REQUIRED_RECHECK: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Required,
    Available,
    UpToDate,
    /// Never reached the server and nothing cached (AC-013-10).
    Unknown,
}

/// The non-blank texts of a server notice, by language; `None` when there are none.
fn texts(t: &flashtrans_protocol::LocalizedText) -> Option<BTreeMap<String, String>> {
    let map: BTreeMap<String, String> =
        t.0.iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
    (!map.is_empty()).then_some(map)
}

/// What the UI renders.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateView {
    pub current: String,
    pub status: Status,
    pub latest: Option<String>,
    pub min_supported: Option<String>,
    /// Every language the server sent; the UI picks (SPEC-030 AC-030-36).
    pub message: Option<BTreeMap<String, String>>,
    pub release_notes: Option<BTreeMap<String, String>>,
    /// The user chose "Để sau" for this `latest` (AC-013-09).
    pub dismissed: bool,
    /// Set on the first launch after an update (AC-013-16).
    pub just_updated_from: Option<String>,
    /// Unix seconds of the last successful check, persisted (AC-013-20/21).
    pub last_checked_ok_at: Option<u64>,
    /// The latest check failed (network, timeout, 5xx, malformed) (AC-013-20).
    pub server_unreachable: bool,
    /// Download page for a manual update; `None` hides the button (AC-013-21).
    pub download_url: Option<String>,
}

pub trait UpdateSink: Send + Sync {
    fn status(&self, view: &UpdateView);
}

/// Blocks app features while an update is required (AC-013-05).
pub trait Gate: Send + Sync {
    fn set_blocked(&self, blocked: bool);
}

#[derive(Debug, Clone, Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum UpdateError {
    #[error("network error: {message}")]
    Network { message: String },
    #[error("bad response from server")]
    BadResponse,
    #[error("updater not configured in this build")]
    NotConfigured,
    #[error("install failed: {message}")]
    Install { message: String },
    /// The updater found nothing for this machine (the UI words it, SPEC-030).
    #[error("the server has no update for this machine")]
    NoUpdate,
    /// The manifest named a package outside the allow-list (SPEC-027 AC-027-37).
    #[error("update source is not allowed")]
    InvalidSource,
    #[error("could not open the download page: {message}")]
    Open { message: String },
    /// Installed from a `.deb` (not an AppImage): the updater cannot replace it
    /// in place, so the download page is opened instead (SPEC-022 AC-022-41).
    #[error("installed from a package: update by downloading the new package")]
    PackageManaged,
    /// The Microsoft Store build: the Store updates it, the app never does (SPEC-057 AC-057-13).
    #[error("this build is updated by the Microsoft Store")]
    StoreManaged,
    /// Installed from the per-machine `.msi` (Program Files): the updater would add a second per-user NSIS
    /// install, so the download page is opened instead (SPEC-022 AC-022-62).
    #[error("installed from an msi package: ask the administrator to install the new msi")]
    MsiManaged,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Persisted {
    policy: Option<VersionPolicy>,
    /// `policy_version` of the stored policy: a policy that is not newer is refused (AC-056-22).
    #[serde(default)]
    policy_version: Option<u64>,
    /// Versions the policy blocks outright (AC-056-21).
    #[serde(default)]
    blocked: Vec<Version>,
    fetched_at: Option<u64>,
    dismissed_version: Option<String>,
    last_seen_release: Option<String>,
    #[serde(default)]
    releases: Vec<ReleaseNote>,
}

/// `<settings>/version-policy.signed.json`, next to the state file (AC-056-21).
fn signed_policy_path(state: &std::path::Path) -> PathBuf {
    state
        .parent()
        .map(|d| d.join("version-policy.signed.json"))
        .unwrap_or_else(|| PathBuf::from("version-policy.signed.json"))
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

struct Inner {
    p: Persisted,
    just_updated_from: Option<Version>,
    /// Consecutive failed checks, drives the retry backoff (AC-013-20).
    failures: u32,
}

pub struct UpdateChecker {
    cfg: UpdateConfig,
    path: PathBuf,
    client: Option<HttpClient>,
    sink: Arc<dyn UpdateSink>,
    gate: Arc<dyn Gate>,
    inner: Mutex<Inner>,
}

/// Reads a body of at most `cap` bytes; `None` when longer or unreadable.
async fn read_capped(resp: reqwest::Response, cap: usize) -> Option<Vec<u8>> {
    if resp.content_length().is_some_and(|n| n > cap as u64) {
        return None;
    }
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.ok()?;
        if body.len() + chunk.len() > cap {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl UpdateChecker {
    /// Loads cached state and applies a cached "required" immediately, so going
    /// offline does not bypass a mandatory update (AC-013-11).
    pub fn open(
        cfg: UpdateConfig,
        path: impl Into<PathBuf>,
        sink: Arc<dyn UpdateSink>,
        gate: Arc<dyn Gate>,
    ) -> Self {
        let path = path.into();
        let mut p: Persisted = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // AC-057-12: the Store build ignores any policy stored by an NSIS install (shared data folder).
        if cfg.store_managed {
            p.policy = None;
            p.policy_version = None;
            p.blocked = Vec::new();
        }
        // AC-056-21: the policy in use is the stored signed envelope, verified again at start-up.
        if !cfg.keys.is_empty() && !cfg.store_managed {
            match std::fs::read(signed_policy_path(&path))
                .ok()
                .and_then(|b| signed::parse_policy(&b, &cfg.keys, None).ok())
            {
                Some(acc) => {
                    p.policy = Some(acc.policy);
                    p.policy_version = Some(acc.policy_version);
                    p.blocked = acc.blocked;
                }
                None => {
                    p.policy = None;
                    p.policy_version = None;
                    p.blocked = Vec::new();
                }
            }
        }
        let just_updated_from = match p.last_seen_release.as_deref().map(Version::parse) {
            // The Store tells its users about new versions itself (no "what is new" dialog here).
            _ if cfg.store_managed => None,
            Some(Ok(seen)) if compare(&seen, &cfg.current).is_lt() => Some(seen),
            Some(_) => None,
            None => {
                // Fresh install: nothing to announce (AC-013-16).
                p.last_seen_release = Some(cfg.current.to_string());
                None
            }
        };
        let client = HostPolicy::for_api(&cfg.api_base, NetPolicy::default()).map(|policy| {
            HttpClient::new(
                policy,
                HttpOptions {
                    timeout: Some(cfg.timeout),
                    // GitHub answers with a redirect to its asset host: followed up to 10 steps, each
                    // step checked against the allow-list (AC-056-04).
                    redirect: Redirect::Checked { max: 10 },
                    user_agent: format!("FlashTransAI/{}", cfg.current),
                    ..HttpOptions::default()
                },
            )
        });
        let me = Self {
            cfg,
            path,
            client,
            sink,
            gate,
            inner: Mutex::new(Inner {
                p,
                just_updated_from,
                failures: 0,
            }),
        };
        // The Store build never writes the update state (AC-057-12).
        me.persist(&me.lock().p);
        let view = me.view();
        me.gate.set_blocked(view.status == Status::Required);
        me
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn persist(&self, p: &Persisted) {
        if self.cfg.store_managed {
            return;
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(p) {
            let mut tmp = self.path.as_os_str().to_owned();
            tmp.push(".tmp");
            let tmp = PathBuf::from(tmp);
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    pub fn view(&self) -> UpdateView {
        let g = self.lock();
        let policy = g.p.policy.as_ref();
        let blocked =
            g.p.blocked
                .iter()
                .any(|b| compare(b, &self.cfg.current).is_eq());
        let st = match policy.map(|pol| status(&self.cfg.current, pol)) {
            None => Status::Unknown,
            Some(_) if blocked => Status::Required,
            Some(UpdateStatus::Required) => Status::Required,
            Some(UpdateStatus::Available) => Status::Available,
            Some(UpdateStatus::UpToDate) => Status::UpToDate,
        };
        let latest = policy
            .and_then(|p| p.latest.as_ref())
            .map(|v| v.to_string());
        UpdateView {
            current: self.cfg.current.to_string(),
            status: st,
            dismissed: latest.is_some() && g.p.dismissed_version == latest,
            latest,
            min_supported: policy.map(|p| p.min_supported.to_string()),
            message: policy.and_then(|p| texts(&p.message)),
            release_notes: policy.and_then(|p| texts(&p.release_notes)),
            just_updated_from: g.just_updated_from.as_ref().map(|v| v.to_string()),
            last_checked_ok_at: g.p.fetched_at,
            server_unreachable: g.failures > 0,
            download_url: self.download_url().map(str::to_string),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.cfg.api_base)
    }

    /// Asks the server once. Network or format errors keep the cached policy
    /// (AC-013-10/12) and count towards the retry backoff (AC-013-20); a valid
    /// answer replaces the policy, also when it lifts a block (AC-013-23).
    pub async fn check_now(&self) -> UpdateView {
        let mut ok = true;
        if self.cfg.enabled
            && let Some(platform) = self.cfg.platform
        {
            ok = false;
            let _ = platform; // the manifest is the same for every platform (AC-056-07: no query)
            let url = self.url("/version-policy.signed.json");
            let res = match &self.client {
                Some(c) => c.send(reqwest::Method::GET, &url, |r| r).await,
                None => Err(crate::net::NetError::host_not_allowed(url.clone())),
            };
            match res {
                Ok(r) if r.status().is_success() => {
                    match read_capped(r, MAX_POLICY_BYTES).await {
                        Some(body) => {
                            let stored = self.lock().p.policy_version;
                            match signed::parse_policy(&body, &self.cfg.keys, stored) {
                                Ok(acc) => {
                                    let mut g = self.lock();
                                    g.p.policy = Some(acc.policy);
                                    g.p.policy_version = Some(acc.policy_version);
                                    g.p.blocked = acc.blocked;
                                    g.p.fetched_at = Some(now());
                                    self.persist(&g.p);
                                    write_atomic(&signed_policy_path(&self.path), &body);
                                    ok = true;
                                }
                                // A replay of an older policy is not a network failure.
                                Err(e @ signed::Reject::Rollback { .. }) => {
                                    eprintln!("[update] ignoring version policy: {e}");
                                    ok = true;
                                }
                                Err(e) => eprintln!("[update] ignoring version policy: {e}"),
                            }
                        }
                        None => eprintln!("[update] version policy too large or unreadable"),
                    }
                }
                Ok(r) => eprintln!("[update] version policy: HTTP {}", r.status()),
                Err(e) => eprintln!("[update] version policy unreachable: {e}"),
            }
        }
        {
            let mut g = self.lock();
            g.failures = if ok { 0 } else { g.failures.saturating_add(1) };
        }
        let view = self.view();
        self.gate.set_blocked(view.status == Status::Required);
        self.sink.status(&view);
        view
    }

    /// Checks now, then again after every [`Self::interval`] (AC-013-03).
    /// `sleep` waits for the given delay and returns `false` to stop (tests).
    pub async fn run<S, F>(self: std::sync::Arc<Self>, mut sleep: S)
    where
        S: FnMut(Duration) -> F,
        F: std::future::Future<Output = bool>,
    {
        loop {
            self.check_now().await;
            if !sleep(self.interval()).await {
                break;
            }
        }
    }

    /// Delay until the next check: the server's interval clamped to 1–24 h
    /// (AC-013-03); after failures 1, 5, 15, then 60 min, never above the
    /// normal interval; at most 5 min while an update is required (AC-013-20).
    pub fn interval(&self) -> Duration {
        let (hours, failures) = {
            let g = self.lock();
            let hours =
                g.p.policy
                    .as_ref()
                    .map(|p| p.check_interval_hours)
                    .unwrap_or(6)
                    .clamp(1, 24);
            (hours, g.failures)
        };
        let mut d = Duration::from_secs(hours as u64 * 3600);
        if failures > 0 {
            let i = (failures as usize - 1).min(RETRY_BACKOFF_SECS.len() - 1);
            d = d.min(Duration::from_secs(RETRY_BACKOFF_SECS[i]));
        }
        if self.view().status == Status::Required {
            d = d.min(REQUIRED_RECHECK);
        }
        d
    }

    /// Validated download page, if this build has one (AC-013-21).
    pub fn download_url(&self) -> Option<&str> {
        // No "download from the website" in the Store build (AC-057-13).
        self.cfg
            .download_url
            .as_deref()
            .filter(|_| !self.cfg.store_managed)
    }

    /// The Store build: the Store updates the app (SPEC-057).
    pub fn store_managed(&self) -> bool {
        self.cfg.store_managed
    }

    /// "Để sau" for `version` (AC-013-09).
    pub fn dismiss(&self, version: &str) -> UpdateView {
        {
            let mut g = self.lock();
            g.p.dismissed_version = Some(version.to_string());
            self.persist(&g.p);
        }
        let v = self.view();
        self.sink.status(&v);
        v
    }

    /// Closes the "Đã cập nhật" dialog for good (AC-013-16).
    pub fn mark_seen(&self) -> UpdateView {
        {
            let mut g = self.lock();
            g.p.last_seen_release = Some(self.cfg.current.to_string());
            g.just_updated_from = None;
            self.persist(&g.p);
        }
        self.view()
    }

    /// Release notes in `(after, upto]`, newest first. Falls back to the cache
    /// when the server cannot be reached (AC-013-19).
    pub async fn releases(
        &self,
        after: Option<&str>,
        upto: Option<&str>,
    ) -> Result<Vec<ReleaseNote>, UpdateError> {
        let parse = |s: Option<&str>| s.and_then(|v| Version::parse(v).ok());
        let (after_v, upto_v) = (parse(after), parse(upto));
        let in_range = |n: &ReleaseNote| {
            after_v
                .as_ref()
                .is_none_or(|a| compare(&n.version, a).is_gt())
                && upto_v
                    .as_ref()
                    .is_none_or(|u| compare(&n.version, u).is_le())
        };

        let fetched = match (&self.client, self.cfg.enabled) {
            (Some(c), true) => {
                match c
                    .send(reqwest::Method::GET, &self.url("/releases.json"), |r| r)
                    .await
                {
                    Ok(r) if r.status().is_success() => {
                        match read_capped(r, MAX_RELEASES_BYTES).await {
                            Some(body) => match signed::parse_releases(&body) {
                                Ok(list) => Some(list),
                                Err(e) => {
                                    eprintln!("[update] ignoring releases.json: {e}");
                                    None
                                }
                            },
                            None => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };

        let mut g = self.lock();
        if g.p.releases.is_empty() {
            // Nothing stored yet: start from the notes built into this binary (AC-056-29).
            g.p.releases = signed::embedded_releases();
        }
        if let Some(list) = fetched {
            for note in list {
                g.p.releases
                    .retain(|n| compare(&n.version, &note.version).is_ne());
                g.p.releases.push(note);
            }
            g.p.releases.sort_by(|a, b| compare(&b.version, &a.version));
            self.persist(&g.p);
        } else if g.p.releases.iter().all(|n| !in_range(n)) {
            return Err(UpdateError::Network {
                message: "could not load the release notes".into(),
            });
        }
        Ok(g.p
            .releases
            .iter()
            .filter(|n| in_range(n))
            .cloned()
            .collect())
    }

    pub fn current(&self) -> &Version {
        &self.cfg.current
    }

    /// A URL on the API host, for resolving the proxy of the manifest request.
    pub fn api_base_probe(&self) -> String {
        format!("{}/", self.cfg.api_base)
    }

    pub fn api_base(&self) -> &str {
        &self.cfg.api_base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::{Query, State};
    use axum::http::HeaderMap;
    use axum::routing::get;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Sink(Mutex<Vec<UpdateView>>);
    impl UpdateSink for Sink {
        fn status(&self, v: &UpdateView) {
            self.0.lock().unwrap().push(v.clone());
        }
    }
    #[derive(Default)]
    struct FakeGate(Mutex<Vec<bool>>);
    impl Gate for FakeGate {
        fn set_blocked(&self, b: bool) {
            self.0.lock().unwrap().push(b);
        }
    }
    impl FakeGate {
        fn last(&self) -> Option<bool> {
            self.0.lock().unwrap().last().copied()
        }
    }

    type SeenRequests = Arc<Mutex<Vec<(String, HashMap<String, String>, HeaderMap)>>>;

    #[derive(Clone, Default)]
    struct Srv {
        policy: Arc<Mutex<Option<String>>>,
        releases: Arc<Mutex<Option<String>>>,
        seen: SeenRequests,
    }

    async fn serve(srv: Srv) -> String {
        async fn policy(
            State(s): State<Srv>,
            Query(q): Query<HashMap<String, String>>,
            h: HeaderMap,
        ) -> axum::response::Response {
            s.seen.lock().unwrap().push(("policy".into(), q, h));
            match s.policy.lock().unwrap().clone() {
                Some(body) => ([("content-type", "application/json")], body).into_response(),
                None => axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        async fn releases(
            State(s): State<Srv>,
            Query(q): Query<HashMap<String, String>>,
            h: HeaderMap,
        ) -> axum::response::Response {
            s.seen.lock().unwrap().push(("releases".into(), q, h));
            match s.releases.lock().unwrap().clone() {
                Some(body) => ([("content-type", "application/json")], body).into_response(),
                None => axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        use axum::response::IntoResponse;
        let app = Router::new()
            .route("/version-policy.signed.json", get(policy))
            .route("/releases.json", get(releases))
            .with_state(srv);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    /// A signed version policy (AC-056-21); `policy_version` grows with every call so a later
    /// answer is always newer (AC-056-22).
    fn policy_json(min: &str, latest: Option<&str>, hours: u32) -> String {
        static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let v = VERSION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let payload = serde_json::json!({
            "kind": "version-policy", "schema": 1, "policy_version": v,
            "issued_at": "2026-12-10T00:00:00Z",
            "latest": latest.unwrap_or(min), "min_supported": min,
            "blocked": [], "check_interval_hours": hours.clamp(1, 24),
            "messages": {"vi": "Cập nhật để dùng model mới", "en": "Update"},
        });
        let env = test_signer().sign(&serde_json::to_vec(&payload).unwrap());
        serde_json::to_string(&env).unwrap()
    }

    fn test_signer() -> flashtrans_protocol::CatalogSigner {
        flashtrans_protocol::CatalogSigner::from_seed("t", &[7; 32])
    }

    struct Env {
        _dir: tempfile::TempDir,
        path: PathBuf,
        sink: Arc<Sink>,
        gate: Arc<FakeGate>,
    }
    fn env() -> Env {
        let d = tempfile::TempDir::new().unwrap();
        Env {
            path: d.path().join("update-state.json"),
            _dir: d,
            sink: Arc::new(Sink::default()),
            gate: Arc::new(FakeGate::default()),
        }
    }
    impl Env {
        fn open(&self, api: &str, current: &str) -> UpdateChecker {
            let mut cfg = UpdateConfig::new(api, current, true);
            cfg.keys = vec![test_signer().trusted_key()];
            cfg.platform = Some(Platform::MacosAarch64);
            UpdateChecker::open(cfg, &self.path, self.sink.clone(), self.gate.clone())
        }
    }

    impl Env {
        fn open_store(&self, api: &str, current: &str) -> UpdateChecker {
            let mut cfg = UpdateConfig::new(api, current, true)
                .with_distribution(crate::distribution::Distribution::Store);
            cfg.keys = vec![test_signer().trusted_key()];
            cfg.platform = Some(Platform::MacosAarch64);
            UpdateChecker::open(cfg, &self.path, self.sink.clone(), self.gate.clone())
        }
    }

    #[tokio::test]
    async fn ac_057_11_store_build_sends_no_request_in_24_hours() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("9.0.0", Some("9.0.0"), 1));
        *srv.releases.lock().unwrap() = Some("[]".into());
        let api = serve(srv.clone()).await;
        let e = env();
        let c = Arc::new(e.open_store(&api, "1.0.0"));
        assert!(c.store_managed());
        // 24 hours of fake time: the loop checks, then waits `interval()` until the day is over.
        let waited = Arc::new(Mutex::new(Duration::ZERO));
        let w = waited.clone();
        c.clone()
            .run(move |d| {
                let w = w.clone();
                async move {
                    let mut g = w.lock().unwrap();
                    *g += d;
                    *g < Duration::from_secs(24 * 3600)
                }
            })
            .await;
        assert!(*waited.lock().unwrap() >= Duration::from_secs(24 * 3600));
        // Release notes (`releases.json`) are not fetched either.
        let _ = c.releases(None, None).await;
        assert!(srv.seen.lock().unwrap().is_empty(), "no request at all");
        // Nothing "available" / "required" reaches the frontend.
        let views = e.sink.0.lock().unwrap();
        assert!(!views.is_empty());
        assert!(views.iter().all(|v| v.status == Status::Unknown));
        assert!(views.iter().all(|v| v.download_url.is_none()));
    }

    #[tokio::test]
    async fn ac_057_12_store_build_ignores_a_stored_required_policy() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("9.0.0", Some("9.0.0"), 1));
        let api = serve(srv.clone()).await;
        let e = env();
        // An NSIS run on the same data folder stored a policy that blocks this version.
        let direct = e.open(&api, "1.0.0");
        assert_eq!(direct.check_now().await.status, Status::Required);
        drop(direct);
        let before = std::fs::read(&e.path).unwrap();
        let seen_before = srv.seen.lock().unwrap().len();
        let store = e.open_store(&api, "1.0.0");
        let v = store.view();
        assert_eq!(v.status, Status::Unknown, "not blocked");
        assert_eq!(e.gate.last(), Some(false), "no feature is gated");
        let skip = e.sink.0.lock().unwrap().len();
        assert_eq!(store.check_now().await.status, Status::Unknown);
        assert!(
            e.sink.0.lock().unwrap()[skip..]
                .iter()
                .all(|v| v.status == Status::Unknown)
        );
        assert_eq!(e.gate.last(), Some(false));
        assert_eq!(
            std::fs::read(&e.path).unwrap(),
            before,
            "state file untouched"
        );
        assert_eq!(srv.seen.lock().unwrap().len(), seen_before);
    }

    #[test]
    fn ac_013_02_status_table() {
        let pol = |min: &str, latest: Option<&str>| VersionPolicy {
            min_supported: Version::parse(min).unwrap(),
            latest: latest.map(|l| Version::parse(l).unwrap()),
            ..VersionPolicy::default()
        };
        let v = |s: &str| Version::parse(s).unwrap();
        assert_eq!(
            status(&v("0.1.0"), &pol("0.2.0", Some("0.3.1"))),
            UpdateStatus::Required
        );
        assert_eq!(
            status(&v("0.2.0"), &pol("0.2.0", Some("0.3.1"))),
            UpdateStatus::Available
        );
        assert_eq!(
            status(&v("0.3.1"), &pol("0.2.0", Some("0.3.1"))),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            status(&v("0.4.0"), &pol("0.2.0", Some("0.3.1"))),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            status(&v("0.3.0"), &pol("0.0.0", None)),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            status(&v("0.3.0-beta.1"), &pol("0.3.0", None)),
            UpdateStatus::Required
        );
    }

    #[tokio::test]
    async fn ac_013_03_checks_and_clamps_interval() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.1.0"), 0));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.1.0");
        assert_eq!(
            c.interval(),
            Duration::from_secs(6 * 3600),
            "default before first answer"
        );
        c.check_now().await;
        assert_eq!(c.interval(), Duration::from_secs(3600), "0h clamped to 1h");
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", None, 99));
        c.check_now().await;
        assert_eq!(c.interval(), Duration::from_secs(24 * 3600));
    }

    #[tokio::test]
    async fn ac_013_03_run_loop_rechecks_on_the_interval() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", None, 2));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = Arc::new(e.open(&api, "0.1.0"));
        let slept = Arc::new(Mutex::new(Vec::new()));
        let s2 = slept.clone();
        c.clone()
            .run(move |d| {
                let s2 = s2.clone();
                async move {
                    s2.lock().unwrap().push(d);
                    s2.lock().unwrap().len() < 3
                }
            })
            .await;
        assert_eq!(
            srv.seen.lock().unwrap().len(),
            3,
            "checked at start + after each interval"
        );
        assert!(
            slept
                .lock()
                .unwrap()
                .iter()
                .all(|d| *d == Duration::from_secs(2 * 3600))
        );
    }

    #[test]
    fn ac_013_04_only_https_or_local_http_api() {
        assert!(api_url_allowed("https://example.org"));
        assert!(api_url_allowed("http://127.0.0.1:8787"));
        assert!(api_url_allowed("http://localhost:8787"));
        assert!(!api_url_allowed("http://example.org"));
        assert!(!api_url_allowed("https://user:pw@example.org"));
        assert!(!api_url_allowed("not a url"));
        assert!(!UpdateConfig::new("http://evil.example", "0.1.0", true).enabled);
    }

    #[tokio::test]
    async fn ac_013_04_redirects_are_not_followed() {
        use axum::response::Redirect;
        let app = Router::new().route(
            "/version-policy.signed.json",
            get(|| async { Redirect::temporary("https://evil.test/elsewhere") }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let e = env();
        let v = e.open(&format!("http://{addr}"), "0.1.0").check_now().await;
        assert_eq!(v.status, Status::Unknown);
    }

    #[tokio::test]
    async fn ac_056_07_request_carries_no_query_cookie_or_identity() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", None, 6));
        let api = serve(srv.clone()).await;
        let e = env();
        e.open(&api, "0.1.0").check_now().await;
        let seen = srv.seen.lock().unwrap();
        let (_, q, h) = &seen[0];
        assert!(q.is_empty(), "no query string added by the app: {q:?}");
        assert_eq!(h["user-agent"], "FlashTransAI/0.1.0");
        assert!(h.get("cookie").is_none());
        assert!(h.get("authorization").is_none());
        let allowed = ["host", "user-agent", "accept", "accept-encoding"];
        for name in h.keys() {
            assert!(allowed.contains(&name.as_str()), "unexpected header {name}");
        }
    }

    #[tokio::test]
    async fn ac_013_05_required_blocks_app_features() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 6));
        let api = serve(srv).await;
        let e = env();
        let v = e.open(&api, "0.1.0").check_now().await;
        assert_eq!(v.status, Status::Required);
        assert_eq!(e.gate.last(), Some(true));
        let m = v.message.as_ref().expect("message");
        assert_eq!(m["vi"], "Cập nhật để dùng model mới");
        assert_eq!(m["en"], "Update");
        assert_eq!(v.min_supported.as_deref(), Some("0.2.0"));
    }

    #[tokio::test]
    async fn ac_013_09_dismiss_hides_until_a_newer_version() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.3.1"), 6));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.2.0");
        assert_eq!(c.check_now().await.status, Status::Available);
        assert!(c.dismiss("0.3.1").dismissed);
        // persisted across restarts
        let c = e.open(&api, "0.2.0");
        assert!(c.check_now().await.dismissed);
        // a newer release shows the banner again
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.4.0"), 6));
        assert!(!c.check_now().await.dismissed);
        assert_eq!(e.gate.last(), Some(false));
    }

    #[tokio::test]
    async fn ac_013_10_unreachable_server_without_cache_does_not_block() {
        let e = env();
        let v = e.open("http://127.0.0.1:9", "0.1.0").check_now().await;
        assert_eq!(v.status, Status::Unknown);
        assert_eq!(e.gate.last(), Some(false));
    }

    #[tokio::test]
    async fn ac_013_11_cached_required_still_blocks_offline() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 6));
        let api = serve(srv).await;
        let e = env();
        e.open(&api, "0.1.0").check_now().await;

        let offline = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(
            e.gate.last(),
            Some(true),
            "blocked on open, before any network"
        );
        assert_eq!(offline.check_now().await.status, Status::Required);
    }

    #[tokio::test]
    async fn ac_013_12_malformed_response_keeps_old_policy() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.2.0"), 6));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.1.0");
        assert_eq!(c.check_now().await.status, Status::Available);
        *srv.policy.lock().unwrap() = Some(r#"{"min_supported": 42}"#.into());
        let v = c.check_now().await;
        assert_eq!(v.status, Status::Available);
        assert_eq!(v.latest.as_deref(), Some("0.2.0"));
        assert_eq!(e.gate.last(), Some(false), "never blocked by garbage");
    }

    #[tokio::test]
    async fn ac_013_13_config_disabled_skips_network() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("9.0.0", None, 6));
        let api = serve(srv.clone()).await;
        let e = env();
        let mut cfg = UpdateConfig::new(&api, "0.1.0", false);
        cfg.platform = Some(Platform::MacosAarch64);
        let c = UpdateChecker::open(cfg, &e.path, e.sink.clone(), e.gate.clone());
        assert_eq!(c.check_now().await.status, Status::Unknown);
        assert!(srv.seen.lock().unwrap().is_empty());

        let dev = UpdateConfig::new("http://127.0.0.1:8787/", "0.1.0", true);
        assert_eq!(dev.api_base, "http://127.0.0.1:8787");
        assert_eq!(dev.current.to_string(), "0.1.0");
        let from_env = UpdateConfig::from_env("0.1.0");
        // AC-056-01: the manifests of the release repo; the Releases page for a manual download.
        assert_eq!(
            from_env.api_base,
            crate::release_source::manifest_base().trim_end_matches('/')
        );
        assert_eq!(
            from_env.download_url.as_deref(),
            Some(format!("{}/releases", crate::release_source::gh()).as_str())
        );
    }

    #[test]
    fn ac_013_16_announces_once_after_update_not_on_fresh_install() {
        let e = env();
        let fresh = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(fresh.view().just_updated_from, None, "fresh install");
        drop(fresh);

        let upgraded = e.open("http://127.0.0.1:9", "0.3.1");
        assert_eq!(upgraded.view().just_updated_from.as_deref(), Some("0.1.0"));
        upgraded.mark_seen();
        assert_eq!(upgraded.view().just_updated_from, None);
        drop(upgraded);

        let again = e.open("http://127.0.0.1:9", "0.3.1");
        assert_eq!(again.view().just_updated_from, None, "shown only once");
    }

    #[tokio::test]
    async fn ac_013_19_release_notes_fall_back_to_cache() {
        let srv = Srv::default();
        let note = |v: &str| {
            serde_json::json!({"version": v, "date": "2026-11-18",
                "items": [{"kind": "fixed", "text": {"vi": "Sửa lỗi", "en": "Fixed", "ja": "修正"}}]})
        };
        *srv.releases.lock().unwrap() = Some(
            serde_json::json!({"schema": 1, "releases": [note("0.3.1"), note("0.2.0")]})
                .to_string(),
        );
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.1.0");
        let got = c.releases(Some("0.1.0"), Some("0.3.1")).await.unwrap();
        assert_eq!(
            got.iter()
                .map(|n| n.version.to_string())
                .collect::<Vec<_>>(),
            ["0.3.1", "0.2.0"]
        );
        assert!(
            srv.seen.lock().unwrap()[0].1.is_empty(),
            "no query (AC-056-07)"
        );

        *srv.releases.lock().unwrap() = None; // server down
        let cached = c.releases(Some("0.2.0"), Some("0.3.1")).await.unwrap();
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].version.to_string(), "0.3.1");

        let e2 = env();
        let empty = e2.open(&api, "0.1.0");
        // AC-056-29: nothing stored and no network: the notes built into the app.
        let embedded = empty.releases(None, None).await.unwrap();
        assert!(!embedded.is_empty());
    }

    const MIN: u64 = 60;

    /// Runs the loop until `n` sleeps, calling `between(i)` before each wake-up.
    async fn run_sleeps(
        c: &Arc<UpdateChecker>,
        n: usize,
        between: impl Fn(usize) + Send + Sync + 'static,
    ) -> Vec<Duration> {
        let slept = Arc::new(Mutex::new(Vec::new()));
        let s2 = slept.clone();
        let between = Arc::new(between);
        c.clone()
            .run(move |d| {
                let (s2, between) = (s2.clone(), between.clone());
                async move {
                    let i = {
                        let mut s = s2.lock().unwrap();
                        s.push(d);
                        s.len()
                    };
                    between(i);
                    i < n
                }
            })
            .await;
        slept.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn ac_013_20_failed_checks_back_off_then_reset_on_success() {
        let srv = Srv::default(); // 503 until a policy is set
        let api = serve(srv.clone()).await;
        let e = env();
        let c = Arc::new(e.open(&api, "0.1.0"));
        let s = srv.clone();
        let slept = run_sleeps(&c, 7, move |i| {
            if i == 5 {
                *s.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.1.0"), 2));
            }
        })
        .await;
        let mins: Vec<u64> = slept.iter().map(|d| d.as_secs() / MIN).collect();
        assert_eq!(
            mins,
            [1, 5, 15, 60, 60, 120, 120],
            "backoff, then normal 2 h"
        );
        let v = c.view();
        assert!(!v.server_unreachable);
        assert!(v.last_checked_ok_at.is_some());
    }

    #[tokio::test]
    async fn ac_013_20_backoff_never_exceeds_normal_interval_and_counts_malformed() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.1.0"), 1));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.1.0");
        let ok = c.check_now().await;
        assert!(!ok.server_unreachable);
        let ok_at = ok.last_checked_ok_at.expect("set on success");

        *srv.policy.lock().unwrap() = Some("not json".into());
        let v = c.check_now().await;
        assert!(v.server_unreachable, "malformed counts as a failure");
        assert_eq!(v.last_checked_ok_at, Some(ok_at), "kept from last success");
        assert_eq!(c.interval(), Duration::from_secs(MIN));
        for _ in 0..6 {
            c.check_now().await;
        }
        assert_eq!(
            c.interval(),
            Duration::from_secs(3600),
            "capped at 1 h interval"
        );

        // Persisted: a restart still knows when the last good check was.
        let reopened = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(reopened.view().last_checked_ok_at, Some(ok_at));
        assert!(
            !reopened.view().server_unreachable,
            "not known yet before a check"
        );
        assert!(
            reopened.check_now().await.server_unreachable,
            "connection refused"
        );
    }

    #[tokio::test]
    async fn ac_013_20_timeout_counts_as_failure() {
        let app = Router::new().route(
            "/version-policy.signed.json",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                "{}"
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let e = env();
        let mut cfg = UpdateConfig::new(&format!("http://{addr}"), "0.1.0", true);
        cfg.platform = Some(Platform::MacosAarch64);
        cfg.timeout = Duration::from_millis(100);
        let c = UpdateChecker::open(cfg, &e.path, e.sink.clone(), e.gate.clone());
        assert!(c.check_now().await.server_unreachable);
        assert_eq!(c.interval(), Duration::from_secs(MIN));
    }

    #[tokio::test]
    async fn ac_013_20_required_rechecks_at_most_every_5_minutes() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 24));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = Arc::new(e.open(&api, "0.1.0"));
        let s = srv.clone();
        let slept = run_sleeps(&c, 6, move |i| {
            if i == 2 {
                *s.policy.lock().unwrap() = None; // server goes down
            }
        })
        .await;
        let mins: Vec<u64> = slept.iter().map(|d| d.as_secs() / MIN).collect();
        assert_eq!(mins, [5, 5, 1, 5, 5, 5]);
        assert_eq!(c.view().status, Status::Required);
    }

    #[test]
    fn ac_013_21_download_url_must_be_https() {
        assert_eq!(
            download_url_checked("https://example.org/download").as_deref(),
            Some("https://example.org/download")
        );
        assert!(download_url_checked(" https://example.org ").is_some());
        assert_eq!(download_url_checked("http://example.org/download"), None);
        assert_eq!(download_url_checked("http://127.0.0.1/download"), None);
        assert_eq!(download_url_checked("javascript:alert(1)"), None);
        assert_eq!(download_url_checked("file:///etc/passwd"), None);
        assert_eq!(download_url_checked("https://u:p@example.org/"), None);
        assert_eq!(download_url_checked(""), None);
        assert_eq!(download_url_checked("not a url"), None);

        let cfg = UpdateConfig::new("https://example.org", "0.1.0", true);
        assert_eq!(cfg.download_url, None, "absent → button hidden");
        let cfg = cfg.with_download_url(Some("http://example.org/download"));
        assert_eq!(cfg.download_url, None, "non-https rejected");
        let cfg = cfg.with_download_url(Some("https://example.org/download"));
        assert_eq!(
            cfg.download_url.as_deref(),
            Some("https://example.org/download")
        );
        let e = env();
        let c = UpdateChecker::open(cfg, &e.path, e.sink.clone(), e.gate.clone());
        assert_eq!(
            c.view().download_url.as_deref(),
            Some("https://example.org/download")
        );
        assert_eq!(c.download_url(), Some("https://example.org/download"));
    }

    #[tokio::test]
    async fn ac_013_21_required_and_unreachable_stays_blocked_with_last_ok_time() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 6));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.1.0");
        let ok_at = c.check_now().await.last_checked_ok_at;
        *srv.policy.lock().unwrap() = None;
        let v = c.check_now().await;
        assert_eq!(v.status, Status::Required);
        assert!(v.server_unreachable);
        assert_eq!(v.last_checked_ok_at, ok_at);
        assert_eq!(e.gate.last(), Some(true));
    }

    #[tokio::test]
    async fn ac_013_22_unreachable_keeps_cached_status_without_blocking() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.3.1"), 6));
        let api = serve(srv.clone()).await;
        let e = env();
        e.open(&api, "0.2.0").check_now().await;

        let offline = e.open("http://127.0.0.1:9", "0.2.0");
        let v = offline.check_now().await;
        assert_eq!(v.status, Status::Available, "banner keeps cached state");
        assert_eq!(v.latest.as_deref(), Some("0.3.1"));
        assert!(v.server_unreachable);
        assert_eq!(e.gate.last(), Some(false), "app keeps working");
        assert_eq!(
            e.sink.0.lock().unwrap().last().map(|v| v.status),
            Some(Status::Available)
        );
    }

    #[tokio::test]
    async fn ac_013_23_lowered_min_supported_unblocks_and_overwrites_cache() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 6));
        let api = serve(srv.clone()).await;
        let e = env();
        e.open(&api, "0.1.0").check_now().await;

        // Restart offline: blocked by the cached policy.
        *srv.policy.lock().unwrap() = None;
        let c = e.open(&api, "0.1.0");
        assert_eq!(e.gate.last(), Some(true));
        assert!(c.check_now().await.server_unreachable);
        assert_eq!(e.gate.last(), Some(true));

        // Server fixes the mistake.
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.3.1"), 6));
        let v = c.check_now().await;
        assert_eq!(v.status, Status::Available);
        assert!(!v.server_unreachable);
        assert_eq!(e.gate.last(), Some(false), "unblocked immediately");
        let emitted = e.sink.0.lock().unwrap().last().cloned().unwrap();
        assert_eq!(emitted.status, Status::Available, "update://status emitted");
        assert_eq!(emitted.min_supported.as_deref(), Some("0.0.0"));

        // Cache overwritten: offline restart is no longer blocked.
        let again = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(e.gate.last(), Some(false));
        assert_eq!(again.view().min_supported.as_deref(), Some("0.0.0"));
    }

    #[tokio::test]
    async fn ac_056_21_signed_policy_file_is_stored_and_verified_again_at_start() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 6));
        let api = serve(srv).await;
        let e = env();
        e.open(&api, "0.1.0").check_now().await;
        let file = signed_policy_path(&e.path);
        assert!(file.is_file(), "stored next to the state file");
        let offline = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(offline.view().status, Status::Required);
        // tampered file: no policy is trusted any more
        std::fs::write(&file, b"{}").unwrap();
        let tampered = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(tampered.view().status, Status::Unknown);
    }

    #[tokio::test]
    async fn ac_056_16_a_404_is_a_network_failure_with_backoff_and_a_later_200_applies() {
        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.2.0"), 6));
        let api = serve(srv.clone()).await;
        let e = env();
        let c = e.open(&api, "0.1.0");
        assert_eq!(c.check_now().await.status, Status::Available);
        // the asset is being replaced: 404
        *srv.policy.lock().unwrap() = None;
        let v = c.check_now().await;
        assert!(v.server_unreachable);
        assert_eq!(v.status, Status::Available, "the stored policy is kept");
        assert_eq!(c.interval(), Duration::from_secs(MIN));
        let mut steps = vec![c.interval().as_secs()];
        for _ in 0..4 {
            c.check_now().await;
            steps.push(c.interval().as_secs());
        }
        assert_eq!(
            steps,
            [60, 300, 900, 3600, 3600],
            "1, 5, 15, 60 min, then 60"
        );
        *srv.policy.lock().unwrap() = Some(policy_json("0.0.0", Some("0.3.0"), 6));
        let v = c.check_now().await;
        assert!(!v.server_unreachable);
        assert_eq!(v.latest.as_deref(), Some("0.3.0"));
    }

    #[tokio::test]
    async fn ac_056_24_no_policy_and_no_network_is_normal_but_a_stored_required_still_blocks() {
        let e = env();
        let fresh = e.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(fresh.check_now().await.status, Status::Unknown);
        assert_ne!(e.gate.last(), Some(true), "never blocked without a policy");

        let srv = Srv::default();
        *srv.policy.lock().unwrap() = Some(policy_json("0.2.0", Some("0.3.1"), 6));
        let api = serve(srv).await;
        let e2 = env();
        e2.open(&api, "0.1.0").check_now().await;
        let offline = e2.open("http://127.0.0.1:9", "0.1.0");
        assert_eq!(offline.check_now().await.status, Status::Required);
    }
}
