//! "Kiểm tra kết nối" of Settings > Mạng (SPEC-027 AC-027-71).
//!
//! One `GET <manifests>/version-policy.signed.json` through exactly the configuration being edited:
//! no body, only the usual headers, nothing about the proxy is sent.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::error::NetKind;
use super::http::{HttpClient, HttpOptions, NetContext};
use super::policy::{HostPolicy, NetPolicy};
use super::proxy::ProxyChoice;

/// The test must answer within this time.
pub const TEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestResult {
    pub ok: bool,
    /// `direct` | `proxy`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<&'static str>,
    /// `host:port` of the proxy that carried the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// Failure class: `offline` | `proxy` | `tls` | `server` | `host_not_allowed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// Fixed code, e.g. `auth_required`, `auth_unsupported`, `pac_failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<&'static str>,
}

impl TestResult {
    fn failed(kind: NetKind, detail: Option<&'static str>) -> Self {
        Self {
            ok: false,
            via: None,
            proxy: None,
            ms: None,
            kind: Some(kind.as_str()),
            detail,
        }
    }
}

/// Runs the test with `ctx` (which holds the draft configuration).
pub async fn run(ctx: Arc<NetContext>, api_base: &str) -> TestResult {
    let Some(policy) = HostPolicy::for_api(api_base, NetPolicy::default()) else {
        return TestResult::failed(NetKind::HostNotAllowed, None);
    };
    let client = HttpClient::with_context(
        ctx,
        policy,
        HttpOptions {
            timeout: Some(TEST_TIMEOUT),
            // GitHub answers with a redirect to its asset host (SPEC-056 AC-056-04).
            redirect: super::http::Redirect::Checked { max: 10 },
            ..HttpOptions::default()
        },
    );
    // The smallest manifest: reaching it proves GitHub (and the proxy) works.
    let url = format!(
        "{}/version-policy.signed.json",
        api_base.trim_end_matches('/')
    );
    let t = Instant::now();
    let r = tokio::time::timeout(
        TEST_TIMEOUT,
        client.send_via(reqwest::Method::GET, &url, |r| r),
    )
    .await;
    let ms = t.elapsed().as_millis() as u64;
    match r {
        Err(_) => TestResult::failed(NetKind::Offline, Some("timeout")),
        Ok(Err(e)) => TestResult::failed(e.kind, e.detail),
        Ok(Ok((resp, choice))) => {
            if !resp.status().is_success() {
                return TestResult::failed(NetKind::Server, Some("http_status"));
            }
            let (via, proxy) = match choice {
                ProxyChoice::Direct => ("direct", None),
                ProxyChoice::Proxy(p) => ("proxy", Some(p.label())),
            };
            TestResult {
                ok: true,
                via: Some(via),
                proxy,
                ms: Some(ms),
                kind: None,
                detail: None,
            }
        }
    }
}
