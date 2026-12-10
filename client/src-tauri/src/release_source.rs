//! Where releases and signed manifests come from (SPEC-056 §4.1, ADR-023 §3).
//!
//! The free edition has no project server: everything the app used to ask
//! `api.` / `dl.` / `models.` hosts of the project comes from static files on
//! the GitHub Releases of one public repository.

/// The repository that publishes releases (build variable
/// `FLASHTRANS_RELEASE_REPO`; a release build must keep the default,
/// enforced by `pnpm release:check`).
pub const REPO: &str = match option_env!("FLASHTRANS_RELEASE_REPO") {
    Some(r) => r,
    None => "nihs-labs/flash-trans-ai",
};

/// Names of the five static manifests on the `manifests` release.
pub const LATEST_JSON: &str = "latest.json";
pub const VERSION_POLICY: &str = "version-policy.signed.json";
pub const CATALOG: &str = "catalog.signed.json";
pub const CONTENT_MANIFEST: &str = "content-dictionary.manifest.signed.json";
pub const RELEASES_JSON: &str = "releases.json";

/// All five, in the order of the spec.
pub const MANIFEST_NAMES: [&str; 5] = [
    LATEST_JSON,
    VERSION_POLICY,
    CATALOG,
    CONTENT_MANIFEST,
    RELEASES_JSON,
];

/// `https://github.com/<repo>`.
pub fn gh() -> String {
    format!("https://github.com/{REPO}")
}

/// Path prefix of every download URL on `github.com`: `/<repo>/releases/download/`.
pub fn relpath() -> String {
    format!("/{REPO}/releases/download/")
}

/// Base of the manifest URLs, with a trailing `/`. Release builds always use
/// `https://github.com/<repo>/releases/download/manifests/`; a debug build may
/// point it at a loopback test server with `FLASHTRANS_MANIFEST_BASE`
/// (AC-056-06).
pub fn manifest_base() -> String {
    manifest_base_for(
        option_env!("FLASHTRANS_MANIFEST_BASE"),
        cfg!(debug_assertions),
    )
}

/// Pure form of [`manifest_base`].
pub fn manifest_base_for(override_base: Option<&str>, debug: bool) -> String {
    if debug
        && let Some(b) = override_base.map(str::trim).filter(|b| !b.is_empty())
        && is_loopback_base(b)
    {
        return if b.ends_with('/') {
            b.to_string()
        } else {
            format!("{b}/")
        };
    }
    format!("{}/releases/download/manifests/", gh())
}

fn is_loopback_base(b: &str) -> bool {
    url::Url::parse(b).is_ok_and(|u| {
        matches!(u.host_str(), Some("127.0.0.1") | Some("localhost"))
            && matches!(u.scheme(), "http" | "https")
    })
}

/// URL of one manifest asset.
pub fn manifest_url(name: &str) -> String {
    format!("{}{name}", manifest_base())
}

/// `https://github.com/<repo>/releases/tag/v<version>` (the "download from the
/// web" fallback, AC-056-28).
pub fn release_page(version: &str) -> String {
    format!("{}/releases/tag/v{}", gh(), version.trim_start_matches('v'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_056_01_five_manifest_urls_under_the_manifests_release() {
        let base = manifest_base_for(None, false);
        assert_eq!(
            base,
            format!("https://github.com/{REPO}/releases/download/manifests/")
        );
        let urls: Vec<String> = MANIFEST_NAMES
            .iter()
            .map(|n| format!("{base}{n}"))
            .collect();
        assert_eq!(urls.len(), 5);
        for (u, n) in urls.iter().zip([
            "latest.json",
            "version-policy.signed.json",
            "catalog.signed.json",
            "content-dictionary.manifest.signed.json",
            "releases.json",
        ]) {
            assert!(u.ends_with(&format!("/manifests/{n}")), "{u}");
            assert!(!u.contains("/releases/latest"), "{u}");
            assert!(!u.contains("api.github.com"), "{u}");
        }
    }

    #[test]
    fn ac_056_06_release_ignores_the_manifest_base_override() {
        let release = manifest_base_for(Some("http://127.0.0.1:9/"), false);
        assert!(release.starts_with("https://github.com/"));
        assert_eq!(
            manifest_base_for(Some("http://127.0.0.1:9"), true),
            "http://127.0.0.1:9/"
        );
        // Only loopback may be overridden, even in a debug build.
        assert!(
            manifest_base_for(Some("https://evil.test/"), true).starts_with("https://github.com/")
        );
    }

    #[test]
    fn ac_056_28_release_page_is_the_tag_page() {
        assert_eq!(
            release_page("1.3.0"),
            format!("https://github.com/{REPO}/releases/tag/v1.3.0")
        );
        assert_eq!(release_page("v1.3.0"), release_page("1.3.0"));
    }
}
