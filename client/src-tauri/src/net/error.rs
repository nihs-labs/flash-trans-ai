//! Errors of the `net` layer (SPEC-027 §6.8.4). `detail` is a fixed code, never
//! the raw error text, so no URL or proxy address leaks into the UI or logs.

use std::error::Error as StdError;
use std::fmt;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    Offline,
    Proxy,
    Tls,
    Server,
    HostNotAllowed,
}

impl NetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NetKind::Offline => "offline",
            NetKind::Proxy => "proxy",
            NetKind::Tls => "tls",
            NetKind::Server => "server",
            NetKind::HostNotAllowed => "host_not_allowed",
        }
    }
}

/// `{ kind, detail }` of SPEC-027 §6.8.4. `host` is set for `HostNotAllowed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NetError {
    pub kind: NetKind,
    pub detail: Option<&'static str>,
    pub host: Option<String>,
}

impl NetError {
    pub fn new(kind: NetKind, detail: Option<&'static str>) -> Self {
        Self {
            kind,
            detail,
            host: None,
        }
    }

    pub fn host_not_allowed(host: impl Into<String>) -> Self {
        Self {
            kind: NetKind::HostNotAllowed,
            detail: None,
            host: Some(host.into()),
        }
    }

    /// A URL whose host is allowed but whose path is not (SPEC-056 AC-056-03):
    /// `kind` stays `HostNotAllowed` so callers need no new branch.
    pub fn path_not_allowed(host: impl Into<String>) -> Self {
        Self {
            kind: NetKind::HostNotAllowed,
            detail: Some("path_not_allowed"),
            host: Some(host.into()),
        }
    }

    pub fn is_path_not_allowed(&self) -> bool {
        self.kind == NetKind::HostNotAllowed && self.detail == Some("path_not_allowed")
    }

    /// Classifies a failure of a response body stream (no proxy involved).
    pub fn from_reqwest(e: &reqwest::Error) -> Self {
        classify(e, false)
    }

    pub fn is_host_not_allowed(&self) -> bool {
        self.kind == NetKind::HostNotAllowed
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "net error: {}", self.kind.as_str())?;
        if let Some(d) = self.detail {
            write!(f, " ({d})")?;
        }
        if let Some(h) = &self.host {
            write!(f, " [{h}]")?;
        }
        Ok(())
    }
}

impl StdError for NetError {}

/// Put in the error chain of a redirect that left the allow-list so the final
/// error can be told apart from an ordinary network failure.
#[derive(Debug)]
pub(crate) struct HostBlocked(pub String);

impl fmt::Display for HostBlocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "redirect to disallowed host {}", self.0)
    }
}

impl StdError for HostBlocked {}

fn chain_text(e: &(dyn StdError + 'static)) -> String {
    let mut out = String::new();
    let mut cur: Option<&(dyn StdError + 'static)> = Some(e);
    while let Some(err) = cur {
        out.push_str(&err.to_string().to_ascii_lowercase());
        out.push('\n');
        cur = err.source();
    }
    out
}

/// Maps a `reqwest` failure to a [`NetError`]. `via_proxy`: the request went
/// through a proxy (a connect error then means the proxy is unreachable).
pub(crate) fn classify(e: &reqwest::Error, via_proxy: bool) -> NetError {
    let mut cur: Option<&(dyn StdError + 'static)> = Some(e);
    while let Some(err) = cur {
        if let Some(HostBlocked(host)) = err.downcast_ref::<HostBlocked>() {
            return NetError::host_not_allowed(host.clone());
        }
        cur = err.source();
    }
    let text = chain_text(e);
    if text.contains("proxy authorization required")
        || text.contains("proxy authentication required")
    {
        return NetError::new(NetKind::Proxy, Some("auth_required"));
    }
    if (text.contains("tunnel") && text.contains("unsuccessful"))
        || text.contains("unsuccessful")
        || text.contains("socks")
    {
        return NetError::new(NetKind::Proxy, Some("tunnel_failed"));
    }
    if text.contains("certificate")
        || text.contains("invalid peer")
        || text.contains("handshake")
        || text.contains("tls")
    {
        return NetError::new(NetKind::Tls, None);
    }
    if e.is_connect() {
        return if via_proxy {
            NetError::new(NetKind::Proxy, Some("connect_refused"))
        } else {
            NetError::new(NetKind::Offline, None)
        };
    }
    if e.is_timeout() {
        return NetError::new(NetKind::Offline, Some("timeout"));
    }
    if e.is_redirect() {
        return NetError::new(NetKind::Server, Some("redirect"));
    }
    NetError::new(NetKind::Server, None)
}

/// True when the failure is "could not reach the proxy" (try the next choice).
pub(crate) fn is_proxy_unreachable(e: &reqwest::Error) -> bool {
    e.is_connect() && !chain_text(e).contains("tls")
}

/// True when the CONNECT answered 407.
pub(crate) fn is_proxy_407(e: &reqwest::Error) -> bool {
    let t = chain_text(e);
    t.contains("proxy authorization required") || t.contains("proxy authentication required")
}
