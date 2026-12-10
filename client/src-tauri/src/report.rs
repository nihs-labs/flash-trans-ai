//! Public sanitising profile for a bug report (SPEC-056 AC-056-61, ADR-023 §3).
//! The report text is only ever shown to the user and opened as a GitHub issue; this keeps
//! machine and person identifiers out of it. Screen content has no field in [`Report`].

use std::borrow::Cow;

const MASK: &str = "<redacted>";
const TZ_AREAS: [&str; 10] = [
    "Asia/",
    "Europe/",
    "America/",
    "Africa/",
    "Australia/",
    "Pacific/",
    "Atlantic/",
    "Indian/",
    "Antarctica/",
    "Etc/",
];

/// What the app may put in a report: versions, platform, error code and a short text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub app_version: String,
    pub os: String,
    pub description: String,
    pub steps: String,
    pub logs: String,
}

/// Identifiers of this machine to remove wherever they appear.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub user: String,
    pub host: String,
}

fn percent_decode(s: &str) -> Cow<'_, str> {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy()
}

fn is_ipv4(t: &str) -> bool {
    let parts: Vec<&str> = t.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
}

fn is_ipv6(t: &str) -> bool {
    t.matches(':').count() >= 2
        && t.chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        && t.chars().any(|c| c.is_ascii_hexdigit())
}

fn is_locale(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() >= 5
        && b[0].is_ascii_lowercase()
        && b[1].is_ascii_lowercase()
        && b[2] == b'_'
        && b[3].is_ascii_uppercase()
        && b[4].is_ascii_uppercase()
        && (b.len() == 5 || b[5] == b'.')
}

fn is_sensitive(t: &str) -> bool {
    let drive = t.len() >= 3
        && t.as_bytes()[0].is_ascii_alphabetic()
        && t.as_bytes()[1] == b':'
        && matches!(t.as_bytes()[2], b'\\' | b'/');
    t.starts_with('/')
        || t.starts_with('~')
        || drive
        || t.contains("\\Users\\")
        || (t.contains('@') && t.rsplit('@').next().is_some_and(|d| d.contains('.')))
        || is_ipv4(t)
        || is_ipv6(t)
        || t.to_ascii_lowercase().ends_with(".local")
        || is_locale(t)
        || TZ_AREAS.iter().any(|a| t.starts_with(a))
}

fn replace_ci(text: &str, needle: &str) -> String {
    if needle.len() < 2 {
        return text.to_string();
    }
    let (lt, ln) = (text.to_lowercase(), needle.to_lowercase());
    if lt.len() != text.len() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut at = 0;
    while let Some(i) = lt[at..].find(&ln) {
        out.push_str(&text[at..at + i]);
        out.push_str(MASK);
        at += i + ln.len();
    }
    out.push_str(&text[at..]);
    out
}

/// This machine's user and host name, to be removed from any text of a report.
pub fn current_identity() -> Identity {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let host = sysinfo::System::host_name().unwrap_or_default();
    Identity { user, host }
}

/// `report_sanitize`: the text of a bug report field, cleaned (AC-056-61). Nothing is sent anywhere.
#[tauri::command]
pub fn report_sanitize(text: String) -> String {
    sanitize(&text, &current_identity())
}

/// Sanitises one text field line by line, token by token.
pub fn sanitize(text: &str, who: &Identity) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut rest = line;
        while !rest.is_empty() {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let (tok, tail) = rest.split_at(end);
            let ws_end = tail
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(tail.len());
            let (ws, next) = tail.split_at(ws_end);
            let core = tok.trim_matches(|c: char| "()[]{}<>\"',;".contains(c));
            let decoded = percent_decode(core);
            if !core.is_empty() && (is_sensitive(core) || is_sensitive(&decoded)) {
                out.push_str(MASK);
            } else {
                let mut t = tok.to_string();
                for needle in [&who.user, &who.host] {
                    t = replace_ci(&t, needle);
                    t = replace_ci(
                        &t,
                        &percent_encoding::utf8_percent_encode(
                            needle,
                            percent_encoding::NON_ALPHANUMERIC,
                        )
                        .to_string(),
                    );
                }
                out.push_str(&t);
            }
            out.push_str(ws);
            rest = next;
        }
    }
    out
}

/// Sanitises every field; version and OS are kept as given (name + version only).
pub fn sanitize_report(r: &Report, who: &Identity) -> Report {
    Report {
        app_version: r.app_version.clone(),
        os: r.os.clone(),
        description: sanitize(&r.description, who),
        steps: sanitize(&r.steps, who),
        logs: sanitize(&r.logs, who),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_056_61_removes_identifiers_keeps_technical_values() {
        let who = Identity {
            user: "alice".into(),
            host: "alice-mbp.local".into(),
        };
        // Home paths are built at run time so the source holds no literal machine path.
        let (mac_home, linux_home) = (
            format!("/{}/alice/x", "Users"),
            format!("/{}/alice/x", "home"),
        );
        let input = format!(
            "user alice at {mac_home} C:\\Users\\alice\\x {linux_home} ~/x /Volumes/Data/x \
            D:\\Work\\x alice-mbp.local mail a@b.com 192.168.1.20 fe80::1 vi_VN.UTF-8 Asia/Ho_Chi_Minh \
            %2FUsers%2Falice%2Fx error E1234 src/net/policy.rs:42 macOS 15.1 arm64"
        );
        let out = sanitize(&input, &who);
        let low = out.to_lowercase();
        for bad in [
            "alice",
            "/users",
            "c:\\",
            "/home",
            "~/x",
            "/volumes",
            "d:\\work",
            "a@b.com",
            "192.168",
            "fe80",
            "vi_vn",
            "ho_chi_minh",
            "%2fusers",
        ] {
            assert!(!low.contains(bad), "{bad} leaked: {out}");
        }
        for keep in ["E1234", "src/net/policy.rs:42", "macOS", "15.1", "arm64"] {
            assert!(out.contains(keep), "{keep} lost: {out}");
        }
    }

    #[test]
    fn ac_056_61_report_type_has_no_screen_content_field() {
        let r = Report::default();
        let Report {
            app_version: _,
            os: _,
            description: _,
            steps: _,
            logs: _,
        } = r;
    }
}
