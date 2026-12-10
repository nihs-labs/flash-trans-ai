//! Signed model catalog from the project server (SPEC-017 §4.3, ADR-005).
//!
//! The server only publishes metadata; files still come from their sources.
//! The catalog is accepted only when its Ed25519 signature checks out with a
//! key built into the app and its `catalog_version` is newer than the one in
//! use. Whatever goes wrong, the app keeps the catalog it has (cache or
//! built-in), so a server outage never blocks downloads (AC-22).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, Instant};

use flashtrans_protocol::{
    MAX_SIGNED_CATALOG_BYTES, ModelCatalog, SignedCatalog, TrustedKey, parse_trusted_keys,
    validate_catalog_with, verify_signed,
};
use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};

use super::catalog::{Catalog, HostPolicy, NetPolicy};
use super::state::write_atomic;
use super::store::CatalogSync;
use crate::net::{HttpClient, HttpOptions, Redirect};

/// File name of the cached envelope inside `<app_data>/models/`.
pub const CACHE_FILE: &str = "catalog.signed.json";
/// The signed catalog on the `manifests` release (SPEC-056 AC-056-10).
pub const CATALOG_PATH: &str = "/catalog.signed.json";
/// Schema of the online envelope: schema 2 plus `kind` (SPEC-056 §6.3, AC-056-72).
pub const ONLINE_SCHEMA: u64 = 3;
pub const CATALOG_KIND: &str = "model-catalog";

#[derive(Debug, Clone)]
pub struct FetcherConfig {
    /// Server base URL (shared with the version check, SPEC-013).
    pub api_base: String,
    /// Keys built into the app. Empty = online catalog disabled (AC-13).
    pub keys: Vec<TrustedKey>,
    /// Where the last accepted envelope is stored.
    pub cache_path: PathBuf,
    /// The built-in host allow-list: the ceiling for every catalog (AC-12).
    pub ceiling: Vec<String>,
    pub net: NetPolicy,
    /// Timeout of the sync before a download (AC-22: 5s).
    pub timeout: Duration,
    /// Timeout of the startup / periodic sync (AC-11: 10s).
    pub background_timeout: Duration,
    /// A successful sync this recent makes the pre-download sync a no-op.
    pub fresh_for: Duration,
}

impl FetcherConfig {
    pub fn new(
        api_base: &str,
        keys: Vec<TrustedKey>,
        cache_path: PathBuf,
        ceiling: Vec<String>,
    ) -> Self {
        Self {
            api_base: api_base.trim_end_matches('/').to_string(),
            keys,
            cache_path,
            ceiling,
            net: NetPolicy::default(),
            timeout: Duration::from_secs(5),
            background_timeout: Duration::from_secs(10),
            fresh_for: Duration::from_secs(60),
        }
    }

    /// Trusted keys from the build-time `FLASHTRANS_CATALOG_PUBKEYS`
    /// (`<key_id>:<base64>,…`). Unset or invalid = no online catalog.
    pub fn build_time_keys() -> Vec<TrustedKey> {
        match option_env!("FLASHTRANS_CATALOG_PUBKEYS").map(parse_trusted_keys) {
            Some(Ok(keys)) => keys,
            Some(Err(e)) => {
                eprintln!("[models] ignoring FLASHTRANS_CATALOG_PUBKEYS: {e}");
                Vec::new()
            }
            None => Vec::new(),
        }
    }
}

/// Result of one sync.
#[derive(Debug)]
pub enum SyncOutcome {
    /// A newer, verified catalog (already written to the cache).
    Updated(Catalog),
    /// The local catalog matches the server (304, same or older version).
    UpToDate,
    /// The server could not be used; keep the local catalog.
    Unavailable(String),
    /// No trusted key built in, or the API URL is not allowed.
    Disabled,
}

struct FetchState {
    version: u64,
    last_ok: Option<Instant>,
}

pub struct CatalogFetcher {
    config: FetcherConfig,
    client: Option<HttpClient>,
    /// Serializes syncs: concurrent callers wait for the one in flight and
    /// then see it as fresh (AC-22).
    state: tokio::sync::Mutex<FetchState>,
}

impl CatalogFetcher {
    /// `current_version` is the version of the catalog the store opened with.
    pub fn new(config: FetcherConfig, current_version: u64) -> Self {
        let client = if config.keys.is_empty() {
            None
        } else {
            HostPolicy::for_api(&config.api_base, config.net).map(|p| {
                HttpClient::new(
                    p,
                    HttpOptions {
                        // GitHub redirects to its asset host: up to 10 checked steps (AC-056-04).
                        redirect: Redirect::Checked { max: 10 },
                        ..HttpOptions::default()
                    },
                )
            })
        };
        Self {
            config,
            client,
            state: tokio::sync::Mutex::new(FetchState {
                version: current_version,
                last_ok: None,
            }),
        }
    }

    pub fn enabled(&self) -> bool {
        self.client.is_some()
    }

    /// The catalog to open the store with (AC-13): the cached envelope when it
    /// verifies and is newer than `builtin`, else `builtin`.
    pub fn load_initial(config: &FetcherConfig, builtin: Catalog) -> (Catalog, Vec<String>) {
        if config.keys.is_empty() {
            return (builtin, Vec::new());
        }
        let Ok(bytes) = std::fs::read(&config.cache_path) else {
            return (builtin, Vec::new());
        };
        match decode(&bytes, config) {
            Ok((catalog, warnings)) if catalog.version > builtin.version => (catalog, warnings),
            Ok(_) => (builtin, Vec::new()),
            Err(why) => (builtin, vec![format!("ignoring cached catalog: {why}")]),
        }
    }

    /// Asks the server for a newer catalog. `force == true` is the startup /
    /// periodic sync (10s timeout); `false` is the sync before a download
    /// (5s timeout), skipped when one succeeded less than `fresh_for` ago.
    pub async fn sync(&self, force: bool) -> SyncOutcome {
        let Some(client) = &self.client else {
            return SyncOutcome::Disabled;
        };
        let mut state = self.state.lock().await;
        if !force
            && state
                .last_ok
                .is_some_and(|t| t.elapsed() < self.config.fresh_for)
        {
            return SyncOutcome::UpToDate;
        }
        let timeout = if force {
            self.config.background_timeout
        } else {
            self.config.timeout
        };
        match self.fetch(client, state.version, timeout).await {
            Ok(None) => {
                state.last_ok = Some(Instant::now());
                SyncOutcome::UpToDate
            }
            Ok(Some((catalog, raw))) => {
                if let Err(e) = write_atomic(&self.config.cache_path, &raw) {
                    eprintln!("[models] could not cache the catalog: {e}");
                }
                state.version = catalog.version;
                state.last_ok = Some(Instant::now());
                SyncOutcome::Updated(catalog)
            }
            Err(why) => {
                eprintln!("[models] catalog sync skipped: {why}");
                SyncOutcome::Unavailable(why)
            }
        }
    }

    /// `Ok(None)` = nothing newer.
    async fn fetch(
        &self,
        client: &HttpClient,
        current: u64,
        timeout: Duration,
    ) -> Result<Option<(Catalog, Vec<u8>)>, String> {
        let url = format!("{}{CATALOG_PATH}", self.config.api_base);
        let resp = client
            .send(reqwest::Method::GET, &url, |r| {
                r.header(IF_NONE_MATCH, format!("\"{current}\""))
                    .timeout(timeout)
            })
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        match resp.status() {
            StatusCode::NOT_MODIFIED => return Ok(None),
            StatusCode::OK => {}
            s => return Err(format!("HTTP {s}")),
        }
        let _etag = resp.headers().get(ETAG).cloned();
        if resp
            .content_length()
            .is_some_and(|n| n > MAX_SIGNED_CATALOG_BYTES as u64)
        {
            return Err("catalog too large".into());
        }
        let mut body = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("read failed: {e}"))?;
            if body.len() + chunk.len() > MAX_SIGNED_CATALOG_BYTES {
                return Err("catalog too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        let (catalog, warnings) = decode(&body, &self.config)?;
        for w in warnings {
            eprintln!("[models] {w}");
        }
        if catalog.version <= current {
            // Older or same version: never go backwards (AC-12).
            return Ok(None);
        }
        Ok(Some((catalog, body)))
    }
}

impl CatalogSync for CatalogFetcher {
    fn sync(&self) -> Pin<Box<dyn Future<Output = Option<Catalog>> + Send + '_>> {
        Box::pin(async move {
            match CatalogFetcher::sync(self, false).await {
                SyncOutcome::Updated(c) => Some(c),
                _ => None,
            }
        })
    }
}

/// Envelope bytes → verified, parsed catalog limited to the built-in hosts.
fn decode(bytes: &[u8], config: &FetcherConfig) -> Result<(Catalog, Vec<String>), String> {
    if bytes.len() > MAX_SIGNED_CATALOG_BYTES {
        return Err("catalog too large".into());
    }
    let env: SignedCatalog =
        serde_json::from_slice(bytes).map_err(|e| format!("bad envelope: {e}"))?;
    let payload = verify_signed(&env, &config.keys).map_err(|e| e.to_string())?;
    let json = std::str::from_utf8(&payload).map_err(|_| "payload is not UTF-8".to_string())?;
    // Domain separation (AC-056-11, 72): the online envelope is schema 3 with `kind: "model-catalog"`;
    // a schema-2 envelope (no `kind`) or another kind is refused. The rest is schema 2.
    let mut value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("bad catalog: {e}"))?;
    if value.get("kind").and_then(|k| k.as_str()) != Some(CATALOG_KIND) {
        return Err("wrong kind".into());
    }
    if value.get("schema").and_then(|s| s.as_u64()) != Some(ONLINE_SCHEMA) {
        return Err("unsupported schema (online catalog must be schema 3)".into());
    }
    if let Some(o) = value.as_object_mut() {
        o.remove("kind");
        o.insert("schema".into(), serde_json::json!(2));
    }
    let json = value.to_string();
    let json = json.as_str();
    // The whole catalog must be valid schema 2, not just some of its models (AC-12).
    let whole: ModelCatalog =
        serde_json::from_str(json).map_err(|e| format!("bad catalog: {e}"))?;
    validate_catalog_with(&whole, config.net.allow_loopback_http)
        .map_err(|errors| format!("invalid catalog: {}", errors.join("; ")))?;
    let (catalog, warnings) = Catalog::parse_with_ceiling(json, config.net, Some(&config.ceiling))?;
    if catalog.version == 0 {
        return Err("catalog has no catalog_version".into());
    }
    Ok((catalog, warnings))
}

#[cfg(test)]
mod release_key_tests {
    use super::*;

    #[test]
    fn ac_056_18_public_keys_are_embedded_from_the_committed_file() {
        // `build.rs` reads resources/release-keys.json unless the env var overrides it.
        assert!(!FetcherConfig::build_time_keys().is_empty(), "catalog key");
        let content = crate::content::ContentConfig::from_build("0.1.0");
        assert!(!content.keys.is_empty(), "content key");
        assert_ne!(
            FetcherConfig::build_time_keys()[0].key_id,
            content.keys[0].key_id
        );
    }
}
