//! `HttpClient` and `LoopbackClient` (SPEC-027 §6.4, §6.8).
//!
//! The only place in the app that builds a `reqwest` client (AC-027-30).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response};

use super::error::{HostBlocked, NetError, NetKind, classify, is_proxy_407, is_proxy_unreachable};
use super::policy::HostPolicy;
use super::proxy::{ProxyChoice, ProxyConfig, ProxyEndpoint, ProxyResolver};
use super::tls::TrustConfig;

/// Shared state of every client of the app: proxy configuration (swapped when
/// the user saves it), proxy resolver, TLS trust.
pub struct NetContext {
    proxy: RwLock<Arc<ProxyConfig>>,
    resolver: ProxyResolver,
    trust: TrustConfig,
    #[cfg(test)]
    dns: Option<Arc<dyn reqwest::dns::Resolve>>,
}

impl NetContext {
    pub fn new(resolver: ProxyResolver, trust: TrustConfig) -> Arc<Self> {
        Arc::new(Self {
            proxy: RwLock::new(Arc::new(ProxyConfig::default())),
            resolver,
            trust,
            #[cfg(test)]
            dns: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn with_dns(
        resolver: ProxyResolver,
        trust: TrustConfig,
        dns: Arc<dyn reqwest::dns::Resolve>,
    ) -> Arc<Self> {
        Arc::new(Self {
            proxy: RwLock::new(Arc::new(ProxyConfig::default())),
            resolver,
            trust,
            dns: Some(dns),
        })
    }

    /// The context of the running app: OS proxy sources, OS trust store.
    pub fn global() -> Arc<Self> {
        static G: OnceLock<Arc<NetContext>> = OnceLock::new();
        G.get_or_init(|| Self::new(ProxyResolver::os(), TrustConfig::Platform))
            .clone()
    }

    /// Requests started after this call use the new configuration; those in
    /// flight finish with the old one (AC-027-68).
    pub fn set_proxy(&self, cfg: ProxyConfig) {
        *self.proxy.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(cfg);
    }

    pub(crate) async fn resolve(
        &self,
        cfg: &ProxyConfig,
        url: &url::Url,
    ) -> Result<super::proxy::Resolved, NetError> {
        self.resolver.resolve(cfg, url).await
    }

    pub fn proxy_config(&self) -> Arc<ProxyConfig> {
        self.proxy.read().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// What to do at a redirect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redirect {
    /// Return the 3xx response as it is.
    None,
    /// Follow up to `max` steps; each step is checked against the allow-list,
    /// a step outside it fails with `HostNotAllowed` (AC-027-32).
    Checked { max: usize },
}

#[derive(Debug, Clone)]
pub struct HttpOptions {
    pub timeout: Option<Duration>,
    pub connect_timeout: Duration,
    pub read_timeout: Option<Duration>,
    pub redirect: Redirect,
    pub user_agent: String,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            timeout: None,
            connect_timeout: Duration::from_secs(10),
            read_timeout: None,
            redirect: Redirect::None,
            user_agent: concat!("FlashTransAI/", env!("CARGO_PKG_VERSION")).to_string(),
        }
    }
}

const MAX_CACHED_CLIENTS: usize = 4;
const PROXY_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// HTTP(S) to the allow-listed hosts only.
#[derive(Clone)]
pub struct HttpClient {
    ctx: Arc<NetContext>,
    policy: HostPolicy,
    opts: HttpOptions,
    clients: Arc<Mutex<HashMap<ProxyChoice, reqwest::Client>>>,
}

impl HttpClient {
    pub fn new(policy: HostPolicy, opts: HttpOptions) -> Self {
        Self::with_context(NetContext::global(), policy, opts)
    }

    pub fn with_context(ctx: Arc<NetContext>, policy: HostPolicy, opts: HttpOptions) -> Self {
        Self {
            ctx,
            policy,
            opts,
            clients: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn policy(&self) -> &HostPolicy {
        &self.policy
    }

    pub fn context(&self) -> &Arc<NetContext> {
        &self.ctx
    }

    /// Checks `url` against the allow-list without touching the network.
    pub fn check(&self, url: &str) -> Result<url::Url, NetError> {
        self.policy.check(url)?;
        // A release build also holds every client to the allow-list built into
        // the app, whatever policy the caller made (AC-027-34).
        if !cfg!(debug_assertions) {
            HostPolicy::embedded().check(url)?;
        }
        url::Url::parse(url).map_err(|_| NetError::host_not_allowed(url))
    }

    pub async fn get(&self, url: &str) -> Result<Response, NetError> {
        self.send(Method::GET, url, |r| r).await
    }

    /// Sends one request. `build` adds headers, query, body; it runs once per
    /// proxy tried. The allow-list is checked first, before the proxy
    /// configuration, the PAC or any socket is touched (AC-027-63).
    pub async fn send(
        &self,
        method: Method,
        url: &str,
        build: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<Response, NetError> {
        self.send_via(method, url, build).await.map(|(r, _)| r)
    }

    /// Like [`HttpClient::send`], also telling which proxy choice worked.
    pub async fn send_via(
        &self,
        method: Method,
        url: &str,
        build: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<(Response, ProxyChoice), NetError> {
        let parsed = self.check(url)?;
        let cfg = self.ctx.proxy_config();
        let resolved = self.ctx.resolver.resolve(&cfg, &parsed).await?;
        let mut last: Option<NetError> = None;
        let n = resolved.choices.len();
        for (i, choice) in resolved.choices.into_iter().enumerate() {
            let client = self.client_for(&choice)?;
            let req = build(client.request(method.clone(), parsed.clone()));
            let via_proxy = matches!(choice, ProxyChoice::Proxy(_));
            match req.send().await {
                Ok(resp) => return Ok((resp, choice)),
                Err(e) => {
                    if let ProxyChoice::Proxy(ep) = &choice {
                        if is_proxy_407(&e) {
                            return Err(probe_407(ep, &parsed).await);
                        }
                        if is_proxy_unreachable(&e) && i + 1 < n {
                            last = Some(classify(&e, true));
                            continue;
                        }
                    }
                    let err = classify(&e, via_proxy);
                    if !via_proxy && resolved.pac_failed && err.kind == NetKind::Offline {
                        return Err(NetError::new(NetKind::Proxy, Some("pac_failed")));
                    }
                    return Err(err);
                }
            }
        }
        Err(last.unwrap_or_else(|| NetError::new(NetKind::Offline, None)))
    }

    fn client_for(&self, choice: &ProxyChoice) -> Result<reqwest::Client, NetError> {
        let mut cache = self.clients.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(c) = cache.get(choice) {
            return Ok(c.clone());
        }
        let client = self.build_client(choice)?;
        if cache.len() >= MAX_CACHED_CLIENTS {
            cache.clear();
        }
        cache.insert(choice.clone(), client.clone());
        Ok(client)
    }

    fn build_client(&self, choice: &ProxyChoice) -> Result<reqwest::Client, NetError> {
        let internal = || NetError::new(NetKind::Server, Some("client_build"));
        let redirect = match self.opts.redirect {
            Redirect::None => reqwest::redirect::Policy::none(),
            Redirect::Checked { max } => {
                let policy = self.policy.clone();
                reqwest::redirect::Policy::custom(move |attempt| {
                    if attempt.previous().len() >= max {
                        return attempt.error("too many redirects");
                    }
                    match policy.check(attempt.url().as_str()) {
                        Ok(()) => attempt.follow(),
                        Err(_) => {
                            let host = attempt.url().host_str().unwrap_or_default().to_string();
                            attempt.error(HostBlocked(host))
                        }
                    }
                })
            }
        };
        let mut b = reqwest::Client::builder()
            .redirect(redirect)
            .connect_timeout(match choice {
                ProxyChoice::Direct => self.opts.connect_timeout,
                ProxyChoice::Proxy(_) => PROXY_CONNECT_TIMEOUT,
            })
            .user_agent(self.opts.user_agent.clone())
            .no_proxy();
        if let Some(t) = self.opts.timeout {
            b = b.timeout(t);
        }
        if let Some(t) = self.opts.read_timeout {
            b = b.read_timeout(t);
        }
        if let ProxyChoice::Proxy(ep) = choice {
            let url = ep.url().ok_or_else(internal)?;
            b = b.proxy(reqwest::Proxy::all(url).map_err(|_| internal())?);
        }
        b = self.ctx.trust.apply(b);
        #[cfg(test)]
        if let Some(dns) = &self.ctx.dns {
            b = b.dns_resolver(dns.clone());
        }
        b.build().map_err(|_| internal())
    }
}

/// A 407 came back from the CONNECT: ask once more, by hand, to read which
/// schemes the proxy offers (reqwest hides the header). At most 2 CONNECTs in
/// total (AC-027-67).
async fn probe_407(ep: &ProxyEndpoint, target: &url::Url) -> NetError {
    use base64::Engine;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let auth_required = || NetError::new(NetKind::Proxy, Some("auth_required"));
    let Some(host) = target.host_str() else {
        return auth_required();
    };
    let port = target.port_or_known_default().unwrap_or(443);
    let work = async {
        let mut s = tokio::net::TcpStream::connect((ep.host.trim_matches(['[', ']']), ep.port))
            .await
            .ok()?;
        let mut req = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
        if let (Some(u), Some(p)) = (&ep.username, &ep.password) {
            let tok = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
            req.push_str(&format!("Proxy-Authorization: Basic {tok}\r\n"));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).await.ok()?;
        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
            let n = s.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        Some(String::from_utf8_lossy(&buf).to_ascii_lowercase())
    };
    let head = tokio::time::timeout(Duration::from_secs(3), work)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let offers: Vec<&str> = head
        .lines()
        .filter_map(|l| l.strip_prefix("proxy-authenticate:"))
        .map(str::trim)
        .collect();
    let has = |name: &str| offers.iter().any(|o| o.starts_with(name));
    if offers.is_empty() || has("basic") {
        auth_required()
    } else if has("ntlm") || has("negotiate") || has("kerberos") {
        NetError::new(NetKind::Proxy, Some("auth_unsupported"))
    } else {
        auth_required()
    }
}

/// Client for the sidecar on `127.0.0.1`: never a proxy, never another host
/// (AC-027-35, AC-027-64).
#[derive(Clone)]
pub struct LoopbackClient {
    inner: reqwest::Client,
}

impl LoopbackClient {
    pub fn new() -> Self {
        let inner = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self { inner }
    }

    fn check(url: &str) -> Result<(), NetError> {
        match url::Url::parse(url) {
            Ok(u) if u.scheme() == "http" && u.host_str() == Some("127.0.0.1") => Ok(()),
            Ok(u) => Err(NetError::host_not_allowed(
                u.host_str().unwrap_or_default().to_string(),
            )),
            Err(_) => Err(NetError::host_not_allowed(url)),
        }
    }

    pub fn get(&self, url: &str) -> Result<RequestBuilder, NetError> {
        Self::check(url)?;
        Ok(self.inner.get(url))
    }

    pub fn post(&self, url: &str) -> Result<RequestBuilder, NetError> {
        Self::check(url)?;
        Ok(self.inner.post(url))
    }
}

impl Default for LoopbackClient {
    fn default() -> Self {
        Self::new()
    }
}
