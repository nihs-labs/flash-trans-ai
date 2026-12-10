//! Which hosts the app may talk to (SPEC-027 AC-027-33, SPEC-056 AC-056-02..04).
//!
//! The free edition talks to GitHub (releases) and Hugging Face (models), and
//! nothing else. Each entry is matched **exactly** or as a **suffix** (the host
//! and every subdomain); `github.com` and the GitHub asset hosts are exact, so
//! `api.github.com` or `raw.githubusercontent.com` stay refused. On `github.com`
//! only `/<repo>/releases/download/` is accepted, at every redirect step too.

use std::sync::OnceLock;

use flashtrans_protocol::host_matches;

use super::error::NetError;
use crate::release_source;

/// `github.com`, matched exactly, only below `/<repo>/releases/download/`.
pub const GITHUB_HOST: &str = "github.com";
/// Hosts GitHub redirects release assets to (AC-056-05 checks this list on the
/// real network; Q5(a)). Matched exactly.
pub const GITHUB_ASSET_HOSTS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
/// Matched as suffix (Hugging Face redirects downloads to CDN subdomains).
pub const SUFFIX_HOSTS: [&str; 2] = ["huggingface.co", "hf.co"];

/// One entry of the embedded allow-list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRule {
    pub host: String,
    /// `true`: the host and every subdomain; `false`: exactly this host.
    pub suffix: bool,
}

impl HostRule {
    fn exact(host: &str) -> Self {
        Self {
            host: host.to_string(),
            suffix: false,
        }
    }
    fn suffix(host: &str) -> Self {
        Self {
            host: host.to_string(),
            suffix: true,
        }
    }
}

/// Network options. Production uses the default (HTTPS only).
#[derive(Debug, Clone, Copy, Default)]
pub struct NetPolicy {
    /// Allow plain `http://` to 127.0.0.1 / localhost. Only for tests and the
    /// local dev server (debug builds).
    pub allow_loopback_http: bool,
}

impl NetPolicy {
    /// The policy of the app's own server clients: loopback `http` only in
    /// debug builds (a local test server).
    pub fn app() -> Self {
        Self {
            allow_loopback_http: cfg!(debug_assertions),
        }
    }
}

/// Which URLs a client may touch.
#[derive(Debug, Clone)]
pub struct HostPolicy {
    /// Suffix entries (host and subdomains).
    allowed: Vec<String>,
    /// Exact entries.
    exact: Vec<String>,
    /// `(host, path prefix)`: on that host only paths starting with the prefix.
    path_rules: Vec<(String, String)>,
    net: NetPolicy,
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
}

/// Rejects dot segments (also `%2e`) and encoded separators in the raw path,
/// before the parser normalises them away (AC-056-03).
fn raw_path_suspicious(raw: &str) -> bool {
    let rest = raw.trim().split_once("://").map_or(raw, |(_, r)| r);
    let path = match rest.find('/') {
        Some(i) => &rest[i..],
        None => "",
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    let lower = path.to_ascii_lowercase();
    if lower.contains("%2f") || lower.contains("%5c") || lower.contains('\\') {
        return true;
    }
    lower
        .split('/')
        .any(|seg| matches!(seg, "." | ".." | "%2e" | ".%2e" | "%2e." | "%2e%2e"))
}

impl HostPolicy {
    /// A policy of suffix entries (host and subdomains).
    pub fn new(allowed: Vec<String>, net: NetPolicy) -> Self {
        let allowed = allowed
            .into_iter()
            .map(|h| h.to_ascii_lowercase())
            .collect();
        Self {
            allowed,
            exact: Vec::new(),
            path_rules: Vec::new(),
            net,
        }
    }

    /// A policy from exact / suffix rules and path rules.
    pub fn from_rules(
        rules: &[HostRule],
        path_rules: Vec<(String, String)>,
        net: NetPolicy,
    ) -> Self {
        let mut p = Self::new(Vec::new(), net);
        for r in rules {
            let h = r.host.to_ascii_lowercase();
            if r.suffix {
                p.allowed.push(h);
            } else {
                p.exact.push(h);
            }
        }
        p.path_rules = path_rules;
        p
    }

    /// The release policy for one base URL: GitHub (below the repo's
    /// `releases/download/`), its asset hosts and Hugging Face; a debug build
    /// also takes a loopback test server.
    pub fn for_api(api_base: &str, net: NetPolicy) -> Option<Self> {
        let u = url::Url::parse(api_base).ok()?;
        let host = u.host_str()?.to_ascii_lowercase();
        let policy = if host == GITHUB_HOST {
            Self::embedded()
        } else {
            Self::new(
                vec![host],
                NetPolicy {
                    allow_loopback_http: net.allow_loopback_http || cfg!(debug_assertions),
                },
            )
        };
        policy.check(api_base).ok()?;
        // A release build only talks to hosts of the embedded list (AC-027-34).
        if !cfg!(debug_assertions) {
            Self::embedded().check(api_base).ok()?;
        }
        Some(policy)
    }

    /// The allow-list built into the app ([`allow_list`]).
    pub fn embedded() -> Self {
        Self::from_rules(
            allow_list(),
            vec![(GITHUB_HOST.to_string(), release_source::relpath())],
            NetPolicy::app(),
        )
    }

    /// Every allowed host, exact and suffix entries together.
    pub fn allowed(&self) -> Vec<String> {
        self.allowed.iter().chain(&self.exact).cloned().collect()
    }

    /// Ok if `url` is HTTPS (or loopback HTTP when enabled), has no
    /// credentials, is no IP literal (but loopback), its host is in the
    /// allow-list (exact or suffix, per entry) and, where a path rule exists
    /// for the host, its path is below the rule's prefix.
    pub fn check(&self, url: &str) -> Result<(), NetError> {
        let parsed = url::Url::parse(url).map_err(|_| NetError::host_not_allowed(url))?;
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        let loopback = is_loopback(&host);
        let scheme_ok = parsed.scheme() == "https"
            || (parsed.scheme() == "http" && loopback && self.net.allow_loopback_http);
        let is_ip = matches!(
            parsed.host(),
            Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_))
        );
        let ip_ok = !is_ip || loopback;
        let host_ok = host_matches(&host, &self.allowed) || self.exact.contains(&host);
        if !(scheme_ok
            && ip_ok
            && host_ok
            && parsed.username().is_empty()
            && parsed.password().is_none())
        {
            return Err(NetError::host_not_allowed(host));
        }
        if let Some((_, prefix)) = self.path_rules.iter().find(|(h, _)| *h == host)
            && (raw_path_suspicious(url) || !parsed.path().starts_with(prefix.as_str()))
        {
            return Err(NetError::path_not_allowed(host));
        }
        Ok(())
    }
}

/// Pure form of [`allow_list`] (AC-056-02): GitHub and its asset hosts exact,
/// Hugging Face as suffix. A debug build also allows the loopback test server
/// named by `FLASHTRANS_MANIFEST_BASE`.
pub fn compute_allow_list(manifest_base: Option<&str>, release: bool) -> Vec<HostRule> {
    let mut out = vec![HostRule::exact(GITHUB_HOST)];
    out.extend(GITHUB_ASSET_HOSTS.iter().map(|h| HostRule::exact(h)));
    out.extend(SUFFIX_HOSTS.iter().map(|h| HostRule::suffix(h)));
    if !release
        && let Some(host) = manifest_base
            .and_then(|b| url::Url::parse(b.trim()).ok())
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        && is_loopback(&host)
    {
        out.push(HostRule::exact(&host));
    }
    out
}

/// The allow-list built into this binary (AC-056-02).
pub fn allow_list() -> &'static [HostRule] {
    static LIST: OnceLock<Vec<HostRule>> = OnceLock::new();
    LIST.get_or_init(|| {
        compute_allow_list(
            option_env!("FLASHTRANS_MANIFEST_BASE"),
            !cfg!(debug_assertions),
        )
    })
}

/// Checks a URL against the embedded allow-list (AC-027-37, update downloads).
pub fn check_url(url: &str) -> Result<(), NetError> {
    HostPolicy::embedded().check(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn repo_url(rest: &str) -> String {
        format!("https://github.com/{}{rest}", release_source::REPO)
    }

    #[test]
    fn ac_056_02_release_allow_list_is_the_exact_set() {
        let l = compute_allow_list(Some("http://127.0.0.1:9/"), true);
        let mut want = vec![HostRule::exact("github.com")];
        want.extend(GITHUB_ASSET_HOSTS.iter().map(|h| HostRule::exact(h)));
        want.push(HostRule::suffix("huggingface.co"));
        want.push(HostRule::suffix("hf.co"));
        assert_eq!(l, want);
        // The embedded list of this build follows the same rule.
        if !cfg!(debug_assertions) {
            assert_eq!(allow_list(), want.as_slice());
        }
        let hosts: Vec<&str> = l.iter().map(|r| r.host.as_str()).collect();
        let retired = ["flashtrans", "app"].join(".");
        assert!(!hosts.iter().any(|h| h.contains(retired.as_str())));
        assert!(!hosts.contains(&"githubusercontent.com"));
    }

    #[test]
    fn ac_056_02_check_exact_versus_suffix() {
        let p = HostPolicy::embedded();
        for bad in [
            "https://api.github.com/x",
            "https://gist.github.com/x",
            "https://raw.githubusercontent.com/x",
            "https://a.release-assets.githubusercontent.com/x",
            "https://evil.test/x",
        ] {
            assert!(p.check(bad).unwrap_err().is_host_not_allowed(), "{bad}");
        }
        for ok in [
            "https://cas-bridge.xethub.hf.co/x",
            "https://cdn-lfs.huggingface.co/x",
            "https://huggingface.co/a/b",
            "https://release-assets.githubusercontent.com/x",
            "https://objects.githubusercontent.com/x",
        ] {
            assert!(p.check(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn ac_056_03_github_path_is_limited_to_the_repo_releases() {
        let p = HostPolicy::embedded();
        assert!(
            p.check(&repo_url(
                "/releases/download/manifests/catalog.signed.json"
            ))
            .is_ok()
        );
        let repo = release_source::REPO;
        let upper = repo.to_ascii_uppercase();
        for bad in [
            "https://github.com/other/repo/releases/download/x/y".to_string(),
            repo_url("/archive/main.zip"),
            repo_url("/releases/download/../../other/repo/x"),
            repo_url("/releases/download/%2e%2e/%2e%2e/other/x"),
            repo_url("/releases/download/%2E%2e/x"),
            repo_url("/releases/download/a/%2F..%2Fb"),
            repo_url("/releases/download/a/%5Cb"),
            repo_url("/releases/download/a/./b"),
            format!("https://github.com/{upper}/releases/download/manifests/catalog.signed.json"),
            repo_url("/Releases/download/manifests/x"),
        ] {
            let e = p.check(&bad).unwrap_err();
            assert!(e.is_host_not_allowed(), "{bad}");
            assert!(e.is_path_not_allowed(), "{bad}: {e}");
        }
    }

    #[test]
    fn ac_056_03_asset_hosts_have_no_path_rule() {
        let p = HostPolicy::embedded();
        assert!(
            p.check("https://release-assets.githubusercontent.com/github-production/x?y=z")
                .is_ok()
        );
    }

    #[test]
    fn ac_027_33_rejects_http_userinfo_and_ip_literals() {
        let p = HostPolicy::new(
            strs(&["example.org", "10.1.2.3", "127.0.0.1"]),
            NetPolicy::default(),
        );
        assert!(p.check("https://api.example.org/x").is_ok());
        for bad in [
            "http://api.example.org/x",
            "https://user:pw@api.example.org/x",
            "https://u@api.example.org/x",
            "https://10.1.2.3/x",
            "http://127.0.0.1:1/x",
            "https://evil.test/x",
            "https://notexample.org/x",
            "not a url",
        ] {
            assert!(p.check(bad).is_err(), "{bad}");
        }
        let dev = HostPolicy::new(strs(&["127.0.0.1"]), NetPolicy::app());
        assert_eq!(
            dev.check("http://127.0.0.1:8787/h").is_ok(),
            cfg!(debug_assertions)
        );
    }

    #[test]
    fn ac_027_33_error_carries_the_host() {
        let p = HostPolicy::new(strs(&["example.org"]), NetPolicy::default());
        let e = p.check("https://evil.test/x").unwrap_err();
        assert!(e.is_host_not_allowed());
        assert_eq!(e.host.as_deref(), Some("evil.test"));
    }

    #[test]
    fn ac_056_02_debug_list_keeps_a_loopback_test_server() {
        let l = compute_allow_list(Some("http://127.0.0.1:9/"), false);
        assert!(l.contains(&HostRule::exact("127.0.0.1")));
        // Never a non-loopback host from the override.
        let l = compute_allow_list(Some("https://evil.test/"), false);
        assert!(!l.iter().any(|r| r.host == "evil.test"));
    }

    #[test]
    fn nfr_027_05_allow_list_check_is_fast() {
        let p = HostPolicy::embedded();
        let t = std::time::Instant::now();
        let n = 2000;
        let url = repo_url("/releases/download/manifests/catalog.signed.json");
        for _ in 0..n {
            let _ = p.check(&url);
        }
        let per = t.elapsed() / n;
        eprintln!("allow-list check: {per:?} per call");
        assert!(per < std::time::Duration::from_micros(500), "{per:?}");
    }
}
