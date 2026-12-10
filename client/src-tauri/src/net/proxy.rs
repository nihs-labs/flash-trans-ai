//! Proxy configuration and resolution (SPEC-027 §4.4, §6.8.2).
//!
//! `None` -> direct; `Manual` -> the user's proxy unless the bypass list
//! matches; `System` -> environment variables, then the OS proxy settings, then
//! the OS-evaluated PAC / WPAD, then direct.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::error::{NetError, NetKind};
use super::pac::PacCache;

/// Default "Không dùng proxy cho" of the manual mode (AC-027-66).
pub const DEFAULT_BYPASS: &str =
    "localhost, 127.0.0.1, ::1, *.local, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyKind {
    Http,
    Socks5,
}

/// One proxy to dial. The password lives only in memory (it is read from the
/// OS secret store when the configuration is applied).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ProxyEndpoint {
    pub kind: ProxyKind,
    /// Host name or IP; IPv6 is bracketed (`[fd00::1]`).
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl fmt::Debug for ProxyEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyEndpoint")
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .finish()
    }
}

impl ProxyEndpoint {
    /// `host:port`, for the "qua proxy …" line (no credentials).
    pub fn label(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// URL given to `reqwest::Proxy` (`socks5h` = the proxy resolves names).
    pub fn url(&self) -> Option<url::Url> {
        let scheme = match self.kind {
            ProxyKind::Http => "http",
            ProxyKind::Socks5 => "socks5h",
        };
        let mut u = url::Url::parse(&format!("{scheme}://{}:{}", self.host, self.port)).ok()?;
        if let Some(name) = &self.username {
            u.set_username(name).ok()?;
            if let Some(pw) = &self.password {
                u.set_password(Some(pw)).ok()?;
            }
        }
        Some(u)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProxyChoice {
    Direct,
    Proxy(ProxyEndpoint),
}

/// The manual proxy as the user typed it.
#[derive(Clone, PartialEq, Eq)]
pub struct ManualProxy {
    pub endpoint: ProxyEndpoint,
    pub bypass: Vec<String>,
}

impl fmt::Debug for ManualProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManualProxy")
            .field("endpoint", &self.endpoint)
            .field("bypass", &self.bypass)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProxyMode {
    #[default]
    System,
    None,
    Manual(ManualProxy),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
}

impl ProxyConfig {
    pub fn system() -> Self {
        Self::default()
    }

    pub fn none() -> Self {
        Self {
            mode: ProxyMode::None,
        }
    }

    pub fn manual(endpoint: ProxyEndpoint, bypass: Vec<String>) -> Self {
        Self {
            mode: ProxyMode::Manual(ManualProxy { endpoint, bypass }),
        }
    }
}

pub fn split_bypass(s: &str) -> Vec<String> {
    s.split([',', ';', '\n'])
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect()
}

fn parse_cidr(entry: &str) -> Option<(IpAddr, u8)> {
    let (ip, bits) = entry.split_once('/')?;
    let ip: IpAddr = ip.trim_matches(['[', ']']).parse().ok()?;
    let bits: u8 = bits.parse().ok()?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    (bits <= max).then_some((ip, bits))
}

fn in_cidr(ip: IpAddr, net: IpAddr, bits: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            let mask = if bits == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(bits))
            };
            u32::from(a) & mask == u32::from(b) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            let mask = if bits == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(bits))
            };
            u128::from(a) & mask == u128::from(b) & mask
        }
        _ => false,
    }
}

/// `host` matches the bypass list: exact name, `*.suffix` / `.suffix`, `*`,
/// an IP or a CIDR block.
pub fn bypass_matches(entries: &[String], host: &str) -> bool {
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    let ip: Option<IpAddr> = host.parse().ok();
    entries.iter().any(|e| {
        let e = e.trim().to_ascii_lowercase();
        if e == "*" {
            return true;
        }
        if let Some((net, bits)) = parse_cidr(&e) {
            return ip.is_some_and(|ip| in_cidr(ip, net, bits));
        }
        if let Some(suffix) = e.strip_prefix("*.").or_else(|| e.strip_prefix('.')) {
            return host == suffix || host.ends_with(&format!(".{suffix}"));
        }
        // A plain name matches itself and its subdomains (NO_PROXY semantics).
        let e = e.trim_matches(['[', ']']);
        host == e || (ip.is_none() && host.ends_with(&format!(".{e}")))
    })
}

/// Parses `http://user:pw@host:port`, `socks5://host:port` or bare `host:port`.
pub fn parse_proxy_url(s: &str) -> Option<ProxyEndpoint> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let with_scheme = if s.contains("://") {
        s.to_string()
    } else {
        format!("http://{s}")
    };
    let u = url::Url::parse(&with_scheme).ok()?;
    let kind = match u.scheme() {
        "http" => ProxyKind::Http,
        "socks5" | "socks5h" | "socks" => ProxyKind::Socks5,
        _ => return None,
    };
    let host = u.host_str()?.to_string();
    let port = u.port().unwrap_or(match kind {
        ProxyKind::Http => 80,
        ProxyKind::Socks5 => 1080,
    });
    let dec = percent_decode;
    Some(ProxyEndpoint {
        kind,
        host,
        port,
        username: (!u.username().is_empty()).then(|| dec(u.username())),
        password: u.password().map(dec),
    })
}

fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

/// Source of environment variables (a fake in tests).
pub trait EnvSource: Send + Sync {
    fn var(&self, key: &str) -> Option<String>;
}

pub struct OsEnv;

impl EnvSource for OsEnv {
    fn var(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|v| !v.trim().is_empty())
    }
}

/// Fixed variables, for tests.
#[derive(Default, Clone)]
pub struct MapEnv(pub HashMap<String, String>);

impl EnvSource for MapEnv {
    fn var(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
}

fn env_either(env: &dyn EnvSource, upper: &str) -> Option<String> {
    env.var(upper)
        .or_else(|| env.var(&upper.to_ascii_lowercase()))
}

/// What the OS has configured (SPEC-027 §6.8.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemProxy {
    /// Static proxy for HTTPS (or HTTP) set in the OS.
    pub https: Option<ProxyEndpoint>,
    /// "Do not use a proxy for" list of the OS.
    pub bypass: Vec<String>,
    /// The OS has a PAC file or WPAD auto-detection switched on.
    pub pac_enabled: bool,
}

pub trait SystemProxySource: Send + Sync {
    fn read(&self) -> SystemProxy;
}

/// What `SystemProxySource` reads on this OS.
pub fn os_system_proxy_source() -> Arc<dyn SystemProxySource> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(super::pac::MacSystemProxy)
    }
    #[cfg(windows)]
    {
        Arc::new(super::pac::WinSystemProxy)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Arc::new(NoSystemProxy)
    }
}

/// Linux (v1): the OS has nothing we read; only environment variables count.
#[derive(Default)]
pub struct NoSystemProxy;

impl SystemProxySource for NoSystemProxy {
    fn read(&self) -> SystemProxy {
        SystemProxy::default()
    }
}

/// Resolved choices for one URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// At most 3, tried in order; the last one is `Direct` when no proxy is
    /// mandatory.
    pub choices: Vec<ProxyChoice>,
    /// The OS has a PAC but evaluating it failed (AC-027-61).
    pub pac_failed: bool,
}

impl Resolved {
    fn one(c: ProxyChoice) -> Self {
        Self {
            choices: vec![c],
            pac_failed: false,
        }
    }
}

pub struct ProxyResolver {
    env: Arc<dyn EnvSource>,
    system: Arc<dyn SystemProxySource>,
    pac: PacCache,
}

pub(crate) const MAX_CHOICES: usize = 3;

impl ProxyResolver {
    pub fn new(env: Arc<dyn EnvSource>, system: Arc<dyn SystemProxySource>, pac: PacCache) -> Self {
        Self { env, system, pac }
    }

    pub fn os() -> Self {
        Self::new(Arc::new(OsEnv), os_system_proxy_source(), PacCache::os())
    }

    pub async fn resolve(&self, cfg: &ProxyConfig, url: &url::Url) -> Result<Resolved, NetError> {
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        match &cfg.mode {
            ProxyMode::None => Ok(Resolved::one(ProxyChoice::Direct)),
            ProxyMode::Manual(m) => Ok(Resolved::one(if bypass_matches(&m.bypass, &host) {
                ProxyChoice::Direct
            } else {
                ProxyChoice::Proxy(m.endpoint.clone())
            })),
            ProxyMode::System => self.resolve_system(url, &host).await,
        }
    }

    async fn resolve_system(&self, url: &url::Url, host: &str) -> Result<Resolved, NetError> {
        // 1. Environment variables.
        let secure = url.scheme() == "https";
        let var = if secure {
            env_either(&*self.env, "HTTPS_PROXY")
        } else {
            env_either(&*self.env, "HTTP_PROXY")
        }
        .or_else(|| env_either(&*self.env, "ALL_PROXY"));
        if let Some(v) = var.as_deref().and_then(parse_proxy_url) {
            let no_proxy = env_either(&*self.env, "NO_PROXY")
                .map(|s| split_bypass(&s))
                .unwrap_or_default();
            return Ok(Resolved::one(if bypass_matches(&no_proxy, host) {
                ProxyChoice::Direct
            } else {
                ProxyChoice::Proxy(v)
            }));
        }
        // 2. The OS settings.
        let sys = self.system.read();
        if let Some(p) = sys.https {
            return Ok(Resolved::one(if bypass_matches(&sys.bypass, host) {
                ProxyChoice::Direct
            } else {
                ProxyChoice::Proxy(p)
            }));
        }
        // 3. PAC / WPAD, evaluated by the OS.
        if sys.pac_enabled {
            return Ok(match self.pac.resolve(url).await {
                Ok(mut choices) => {
                    choices.truncate(MAX_CHOICES);
                    if choices.is_empty() || !choices.contains(&ProxyChoice::Direct) {
                        // The PAC named only proxies: if all fail, go direct.
                        if choices.len() == MAX_CHOICES {
                            choices.pop();
                        }
                        choices.push(ProxyChoice::Direct);
                    }
                    Resolved {
                        choices,
                        pac_failed: false,
                    }
                }
                Err(()) => {
                    tracing::warn!("PAC unusable");
                    Resolved {
                        choices: vec![ProxyChoice::Direct],
                        pac_failed: true,
                    }
                }
            });
        }
        Ok(Resolved::one(ProxyChoice::Direct))
    }
}

impl From<NetKind> for NetError {
    fn from(kind: NetKind) -> Self {
        NetError::new(kind, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &str) -> Vec<String> {
        split_bypass(s)
    }

    #[test]
    fn ac_027_66_default_bypass_covers_private_ranges() {
        let d = b(DEFAULT_BYPASS);
        for h in [
            "10.1.2.3",
            "172.20.0.1",
            "192.168.1.1",
            "localhost",
            "127.0.0.1",
            "[::1]",
            "printer.local",
        ] {
            assert!(bypass_matches(&d, h), "{h}");
        }
        for h in ["ai.corp.test", "api.example.org", "172.32.0.1", "11.0.0.1"] {
            assert!(!bypass_matches(&d, h), "{h}");
        }
    }

    #[test]
    fn ac_027_59_bypass_forms() {
        assert!(bypass_matches(&b("*"), "x.y"));
        assert!(bypass_matches(&b(".corp.test"), "a.corp.test"));
        assert!(bypass_matches(&b("*.corp.test"), "corp.test"));
        assert!(bypass_matches(&b("corp.test"), "a.corp.test"));
        assert!(!bypass_matches(&b("corp.test"), "xcorp.test"));
        assert!(!bypass_matches(&b("10.0.0.1"), "110.0.0.1"));
        assert!(bypass_matches(&b("fd00::/8"), "fd00::5"));
    }

    #[test]
    fn ac_027_55_endpoint_url_percent_encodes_credentials() {
        let e = ProxyEndpoint {
            kind: ProxyKind::Http,
            host: "proxy.test".into(),
            port: 3128,
            username: Some("u".into()),
            password: Some("p@ss:1".into()),
        };
        let u = e.url().unwrap();
        assert_eq!(u.host_str(), Some("proxy.test"));
        assert_eq!(u.username(), "u");
        assert!(!u.as_str().contains("p@ss"), "{u}");
        assert!(!format!("{e:?}").contains("p@ss"));
    }

    #[test]
    fn ac_027_59_parse_env_proxy_values() {
        let p = parse_proxy_url("http://u:p%40ss@proxy.corp:8080").unwrap();
        assert_eq!(p.host, "proxy.corp");
        assert_eq!(p.port, 8080);
        assert_eq!(p.username.as_deref(), Some("u"));
        assert_eq!(p.password.as_deref(), Some("p@ss"));
        let p = parse_proxy_url("proxy.corp:3128").unwrap();
        assert_eq!((p.kind, p.port), (ProxyKind::Http, 3128));
        let p = parse_proxy_url("socks5://10.0.0.1").unwrap();
        assert_eq!((p.kind, p.port), (ProxyKind::Socks5, 1080));
        assert!(parse_proxy_url("ftp://x").is_none());
        assert!(parse_proxy_url("").is_none());
    }

    struct FakeSystem(SystemProxy);
    impl SystemProxySource for FakeSystem {
        fn read(&self) -> SystemProxy {
            self.0.clone()
        }
    }

    fn resolver(env: &[(&str, &str)], sys: SystemProxy) -> ProxyResolver {
        let env = MapEnv(
            env.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        );
        ProxyResolver::new(Arc::new(env), Arc::new(FakeSystem(sys)), PacCache::none())
    }

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    #[tokio::test]
    async fn ac_027_59_system_mode_env_then_os_then_direct() {
        let cfg = ProxyConfig::system();
        // Environment variables win, NO_PROXY goes direct.
        let r = resolver(
            &[
                ("HTTPS_PROXY", "http://env.proxy:3128"),
                ("NO_PROXY", "api.example.org, *.local"),
            ],
            SystemProxy::default(),
        );
        let got = r
            .resolve(&cfg, &url("https://dl.example.org/x"))
            .await
            .unwrap();
        assert!(matches!(&got.choices[0], ProxyChoice::Proxy(p) if p.host == "env.proxy"));
        let got = r
            .resolve(&cfg, &url("https://api.example.org/x"))
            .await
            .unwrap();
        assert_eq!(got.choices, vec![ProxyChoice::Direct]);
        // OS proxy with its own bypass list ("ProxyOverride").
        let os = SystemProxy {
            https: parse_proxy_url("os.proxy:8080"),
            bypass: b("*.example.org"),
            pac_enabled: false,
        };
        let r = resolver(&[], os);
        let got = r.resolve(&cfg, &url("https://hf.co/x")).await.unwrap();
        assert!(matches!(&got.choices[0], ProxyChoice::Proxy(p) if p.host == "os.proxy"));
        let got = r
            .resolve(&cfg, &url("https://api.example.org/x"))
            .await
            .unwrap();
        assert_eq!(got.choices, vec![ProxyChoice::Direct]);
        // Nothing configured.
        let r = resolver(&[], SystemProxy::default());
        let got = r.resolve(&cfg, &url("https://hf.co/x")).await.unwrap();
        assert_eq!(got.choices, vec![ProxyChoice::Direct]);
    }

    #[tokio::test]
    async fn ac_027_54_none_ignores_everything() {
        let r = resolver(
            &[("HTTPS_PROXY", "http://env.proxy:3128")],
            SystemProxy {
                https: parse_proxy_url("os.proxy:8080"),
                ..SystemProxy::default()
            },
        );
        let got = r
            .resolve(&ProxyConfig::none(), &url("https://hf.co/x"))
            .await
            .unwrap();
        assert_eq!(got.choices, vec![ProxyChoice::Direct]);
    }

    #[tokio::test]
    async fn ac_027_66_manual_bypass_decides_per_host() {
        let ep = parse_proxy_url("proxy.test:3128").unwrap();
        let cfg = ProxyConfig::manual(ep, b(DEFAULT_BYPASS));
        let r = resolver(&[], SystemProxy::default());
        let got = r
            .resolve(&cfg, &url("https://10.1.2.3:8000/x"))
            .await
            .unwrap();
        assert_eq!(got.choices, vec![ProxyChoice::Direct]);
        let got = r
            .resolve(&cfg, &url("https://ai.corp.test/x"))
            .await
            .unwrap();
        assert!(matches!(&got.choices[0], ProxyChoice::Proxy(_)));
        // Project hosts are not special: they follow the same list.
        let got = r
            .resolve(&cfg, &url("https://api.example.org/x"))
            .await
            .unwrap();
        assert!(matches!(&got.choices[0], ProxyChoice::Proxy(_)));
    }
}
