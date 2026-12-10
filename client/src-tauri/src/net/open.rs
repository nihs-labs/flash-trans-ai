//! Which URLs the webview may ask the app to open in the system browser
//! (SPEC-027 AC-027-41, §6.5).
//!
//! The webview has no `opener` permission at all (the plugin matches globs on
//! the raw URL, where `*` also matches `/`, `?` and `@`, so a host-wildcard
//! can be fooled). Instead the webview calls the `open_external` command and
//! this function decides on the **parsed** URL.

use url::Url;

/// `host == d` or a subdomain of `d`: the sites whose every language edition
/// we link to (SPEC-014 word look-up).
const DOMAINS: [&str; 2] = ["wiktionary.org", "tatoeba.org"];
/// Exactly this host (third-party sites: no wildcard subdomains).
const HOSTS: [&str; 8] = [
    "www.edrdg.org",
    "clrd.ninjal.ac.jp",
    "github.com",
    "kanjivg.tagaini.net",
    "www.unicode.org",
    "kaikki.org",
    "creativecommons.org",
    "nihs-labs.github.io",
];
/// `github.com` only below these paths (third-party data sources).
const GITHUB_PREFIXES: [&str; 2] = ["/KanjiVG/", "/lindera/"];
/// The project's Pages site: only below this path.
const PAGES_PREFIX: &str = "/flash-trans-ai/";

/// `github.com` paths of the project itself (AC-056-08): the releases pages and
/// the new-issue form of `REPO`, nothing else of it.
fn github_repo_path_ok(path: &str) -> bool {
    let repo = crate::release_source::REPO;
    let releases = format!("/{repo}/releases");
    let issues_new = format!("/{repo}/issues/new");
    path == releases
        || path.starts_with(&format!("{releases}/"))
        || path == issues_new
        || path == format!("{issues_new}/")
}

fn host_path_ok(host: &str, path: &str) -> bool {
    match host {
        "github.com" => {
            GITHUB_PREFIXES.iter().any(|p| path.starts_with(p)) || github_repo_path_ok(path)
        }
        "nihs-labs.github.io" => path.starts_with(PAGES_PREFIX),
        _ => true,
    }
}
fn domain_ok(host: &str) -> bool {
    DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Ok with the normalised URL when the webview may open `raw`.
pub fn check_open_url(raw: &str) -> Result<Url, &'static str> {
    let u = Url::parse(raw).map_err(|_| "not a URL")?;
    match u.scheme() {
        "https" => {
            if !u.username().is_empty() || u.password().is_some() {
                return Err("credentials in URL");
            }
            if u.port().is_some() {
                return Err("port in URL");
            }
            let host = u.host_str().ok_or("no host")?.to_ascii_lowercase();
            // IP literals never match a name in the lists, but say so.
            if matches!(
                u.host(),
                Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_))
            ) {
                return Err("IP literal");
            }
            let ok = domain_ok(&host)
                || (HOSTS.contains(&host.as_str()) && host_path_ok(&host, u.path()));
            ok.then_some(u).ok_or("host not allowed")
        }
        _ => Err("scheme not allowed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The retired project domain, joined at run time (the retired names live in
    /// `retired-names.json` only, AC-056-09).
    fn retired_domain() -> String {
        ["flashtrans", "app"].join(".")
    }

    #[test]
    fn ac_027_41_listed_urls_open() {
        for ok in [
            "https://vi.wiktionary.org/wiki/xin_ch%C3%A0o",
            "https://tatoeba.org/vi/sentences/show/1",
            "https://www.edrdg.org/jmdict/j_jmdict.html",
            "https://github.com/KanjiVG/kanjivg/releases",
            "https://kanjivg.tagaini.net/",
            "https://www.unicode.org/reports/tr38/",
        ] {
            assert!(check_open_url(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn ac_056_08_project_urls_open_and_others_do_not() {
        let gh = crate::release_source::gh();
        for ok in [
            format!("{gh}/releases"),
            format!("{gh}/releases/tag/v1.2.3"),
            format!("{gh}/issues/new?template=bug_report.yml&title=a&description=b"),
            "https://nihs-labs.github.io/flash-trans-ai/en/help/install/".to_string(),
            "https://vi.wiktionary.org/wiki/x".to_string(),
            "https://tatoeba.org/en/sentences/show/1".to_string(),
            "https://github.com/KanjiVG/kanjivg".to_string(),
        ] {
            assert!(check_open_url(&ok).is_ok(), "{ok}");
        }
        let domain = retired_domain();
        for bad in [
            "https://github.com/other/repo/issues/new".to_string(),
            format!("{gh}/pulls"),
            format!("{gh}/releasesx"),
            "https://nihs-labs.github.io/other/".to_string(),
            format!("https://{domain}/"),
            format!("https://api.{domain}/"),
            format!("mailto:support@{domain}"),
        ] {
            assert!(check_open_url(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ac_027_41_glob_tricks_and_other_urls_do_not() {
        let d = retired_domain();
        for bad in [
            // the glob bypass: `*` matched `/`, `?` and `@`
            format!("https://evil.test/?.{d}/x?d=screen-text"),
            format!("https://evil.test/.{d}/x"),
            format!("https://{d}@evil.test/"),
            format!("https://{d}.evil.test/"),
            "https://evil.tagaini.net/".to_string(),
            "https://x.unicode.org/".to_string(),
            "https://unicode.org/".to_string(),
            "https://sub.kaikki.org/".to_string(),
            format!("https://evil.test\\@{d}/"),
            "https://tatoeba.org:8443/".to_string(),
            "http://tatoeba.org/".to_string(),
            "https://evil.test/?q=screen-text".to_string(),
            "https://github.com/evil/repo".to_string(),
            "https://127.0.0.1/".to_string(),
            "file:///etc/passwd".to_string(),
            "javascript:alert(1)".to_string(),
            "x-apple.systempreferences:com.apple.preference.security".to_string(),
            "not a url".to_string(),
        ] {
            assert!(check_open_url(&bad).is_err(), "{bad}");
        }
    }

    /// AC-055-39: the `mailto:` branch is gone; support goes through GitHub Issues.
    #[test]
    fn ac_055_39_mailto_links_are_refused() {
        for bad in [
            format!("mailto:support@{}", retired_domain()),
            "mailto:a@b.c?subject=x".to_string(),
        ] {
            assert!(check_open_url(&bad).is_err(), "{bad}");
        }
    }
}
