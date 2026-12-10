//! What the plugin updater needs from `net` (SPEC-027 AC-027-37, AC-027-65).
//!
//! The plugin has its own HTTP stack, so the app cannot route it through
//! `HttpClient`. Instead the app (1) refuses package URLs outside the
//! allow-list before anything is downloaded and (2) hands the plugin the proxy
//! the resolver picked for that URL.

use super::error::NetError;
use super::http::NetContext;
use super::policy::{GITHUB_HOST, HostPolicy, HostRule, NetPolicy, allow_list};
use super::proxy::ProxyChoice;
use crate::release_source;

/// What the updater may talk to: `github.com` (only below the repo's
/// `releases/download/`) and the GitHub asset hosts. Not Hugging Face
/// (AC-056-70).
pub fn package_policy() -> HostPolicy {
    let rules: Vec<HostRule> = allow_list().iter().filter(|r| !r.suffix).cloned().collect();
    HostPolicy::from_rules(
        &rules,
        vec![(GITHUB_HOST.to_string(), release_source::relpath())],
        NetPolicy::app(),
    )
}

/// Redirects of the plugin's own HTTP stack: https only and only to hosts of
/// `policy`, at most 5 steps.
pub fn allow_redirect(policy: &HostPolicy, next: &url::Url, steps_so_far: usize) -> bool {
    steps_so_far < 5 && policy.check(next.as_str()).is_ok()
}

/// For `UpdaterBuilder::configure_client`: checks every redirect against
/// `policy`; `direct` also switches off the system proxy (when the resolver
/// chose no proxy), otherwise the proxy given to `UpdaterBuilder::proxy`
/// stays in force.
pub fn client_config(
    policy: HostPolicy,
    direct: bool,
) -> impl Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder + Send + Sync + 'static {
    move |b| {
        let policy = policy.clone();
        let b = b.redirect(reqwest::redirect::Policy::custom(move |a| {
            if allow_redirect(&policy, a.url(), a.previous().len()) {
                a.follow()
            } else {
                a.stop()
            }
        }));
        if direct { b.no_proxy() } else { b }
    }
}

/// The package URL of an update manifest must be allow-listed (AC-027-37).
pub fn check_download_url(policy: &HostPolicy, url: &str) -> Result<(), NetError> {
    policy.check(url)
}

/// The proxy `UpdaterBuilder::proxy` should get for `url`, or `None` for a
/// direct connection. The URL is checked against `policy` first, so the PAC
/// and the proxy never see a host outside the allow-list. The plugin cannot
/// fall back from one proxy to the next, so the first proxy of the list wins
/// (`Direct` first means direct).
pub async fn updater_proxy(
    ctx: &NetContext,
    policy: &HostPolicy,
    url: &str,
) -> Result<Option<url::Url>, NetError> {
    policy.check(url)?;
    let parsed = url::Url::parse(url).map_err(|_| NetError::host_not_allowed(url))?;
    let cfg = ctx.proxy_config();
    let resolved = ctx.resolve(&cfg, &parsed).await?;
    Ok(match resolved.choices.into_iter().next() {
        Some(ProxyChoice::Proxy(ep)) => ep.url(),
        _ => None,
    })
}

/// The package of an update manifest must be on this repo's `v<version>`
/// release (AC-056-26): host, repo and tag all checked.
pub fn check_package_url(policy: &HostPolicy, url: &str, version: &str) -> Result<(), NetError> {
    policy.check(url)?;
    let parsed = url::Url::parse(url).map_err(|_| NetError::host_not_allowed(url))?;
    // The package URL itself is on github.com; the asset hosts are only redirect targets (AC-056-26).
    if parsed.host_str() != Some(GITHUB_HOST) {
        return Err(NetError::host_not_allowed(url));
    }
    let want = format!(
        "{}v{}/",
        release_source::relpath(),
        version.trim_start_matches('v')
    );
    if !parsed.path().starts_with(&want) {
        return Err(NetError::path_not_allowed(GITHUB_HOST));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    fn pkg(rest: &str) -> String {
        format!("https://github.com/{}{rest}", release_source::REPO)
    }

    #[test]
    fn ac_056_70_updater_redirects_stay_on_github_releases_and_asset_hosts() {
        let p = package_policy();
        assert!(allow_redirect(
            &p,
            &u("https://release-assets.githubusercontent.com/a"),
            0
        ));
        assert!(allow_redirect(
            &p,
            &u(&pkg("/releases/download/manifests/latest.json")),
            4
        ));
        assert!(
            !allow_redirect(&p, &u(&pkg("/releases/download/x/y")), 5),
            "step limit"
        );
        for bad in [
            "https://evil.test/x".to_string(),
            "https://github.com/other/repo/releases/download/x/y".to_string(),
            "https://api.github.com/x".to_string(),
            "https://huggingface.co/x".to_string(),
            "http://release-assets.githubusercontent.com/x".to_string(),
            pkg("/archive/main.zip"),
        ] {
            assert!(!allow_redirect(&p, &u(&bad), 0), "{bad}");
        }
        assert!(check_download_url(&p, "https://huggingface.co/m.bin").is_err());
    }

    #[test]
    fn ac_056_26_package_url_must_match_repo_and_version_tag() {
        let p = package_policy();
        let good = pkg("/releases/download/v1.3.0/FlashTransAI_1.3.0_x64.app.tar.gz");
        assert!(check_package_url(&p, &good, "1.3.0").is_ok());
        for bad in [
            pkg("/releases/download/v1.2.9/FlashTransAI_1.3.0_x64.app.tar.gz"),
            "https://github.com/other/repo/releases/download/v1.3.0/a".to_string(),
            "https://evil.test/a".to_string(),
            // an asset host is only a redirect target, never the package URL itself
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/a"
                .to_string(),
            "https://objects.githubusercontent.com/a".to_string(),
        ] {
            assert!(check_package_url(&p, &bad, "1.3.0").is_err(), "{bad}");
        }
    }
}
