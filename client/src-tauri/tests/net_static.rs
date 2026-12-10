//! SPEC-027 static checks: one door to the network (AC-027-30), no way to
//! turn certificate checks off (AC-027-51), no JS engine for PAC (AC-027-62).

use std::path::{Path, PathBuf};

fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read_dir").flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn all_sources() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    rust_files(&src_dir(), &mut files);
    files
        .into_iter()
        .map(|p| {
            let rel = p.strip_prefix(src_dir()).expect("under src").to_path_buf();
            let text = std::fs::read_to_string(&p).expect("read");
            (rel, text)
        })
        .collect()
}

/// Joins pieces at run time so this file does not trip its own scan.
fn pat(parts: &[&str]) -> String {
    parts.concat()
}

fn in_dir(rel: &Path, dir: &str) -> bool {
    rel.starts_with(dir)
}

#[test]
fn ac_027_30_network_clients_only_live_in_net() {
    let banned = [
        pat(&["reqwest::Client", "::builder"]),
        pat(&["reqwest::Client", "::new"]),
        pat(&["reqwest::Client", "::default"]),
        pat(&["reqwest::", "ClientBuilder"]),
        pat(&["reqwest::", "get("]),
        pat(&["reqwest::", "blocking"]),
        pat(&["hyper::", "client"]),
        pat(&["hyper_util::", "client"]),
        pat(&["TcpStream", "::connect"]),
        pat(&["Udp", "Socket"]),
    ];
    let mut bad = Vec::new();
    for (rel, text) in all_sources() {
        if in_dir(&rel, "net") || in_dir(&rel, "sandbox") {
            continue;
        }
        for b in &banned {
            if text.contains(b.as_str()) {
                bad.push(format!("{}: {b}", rel.display()));
            }
        }
    }
    assert!(bad.is_empty(), "network code outside src/net: {bad:#?}");
}

#[test]
fn ac_027_30_cargo_has_no_other_http_client() {
    let toml = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("Cargo.toml");
    let deps = toml.split("[dev-dependencies]").next().unwrap_or("");
    for c in ["ureq", "attohttpc", "isahc", "surf", "curl"] {
        let re = format!("\n{c} ");
        let re2 = format!("\n{c}=");
        assert!(
            !deps.contains(&re) && !deps.contains(&re2),
            "banned HTTP client crate {c}"
        );
    }
    assert!(deps.contains("reqwest"));
}

#[test]
fn ac_027_51_certificate_checks_cannot_be_turned_off() {
    let banned = [
        pat(&["danger_accept_", "invalid_certs"]),
        pat(&["danger_accept_", "invalid_hostnames"]),
        pat(&["tls_built_in_root_certs", "(false)"]),
        pat(&["tls_danger_", "accept_invalid"]),
        pat(&["ServerCert", "Verifier"]),
        pat(&["with_custom_certificate_", "verifier"]),
        pat(&["dangerous", "()"]),
    ];
    let mut bad = Vec::new();
    for (rel, text) in all_sources() {
        if rel == Path::new("net/tls.rs") {
            continue;
        }
        for b in &banned {
            if text.contains(b.as_str()) {
                bad.push(format!("{}: {b}", rel.display()));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    // No setting or variable that switches verification off in a release.
    for (rel, text) in all_sources() {
        for word in [
            "SSL_NO_VERIFY",
            "INSECURE_TLS",
            "NO_CERT_CHECK",
            "tls_insecure",
        ] {
            assert!(!text.contains(word), "{}: {word}", rel.display());
        }
    }
}

#[test]
fn ac_027_62_no_javascript_engine_in_the_app() {
    let toml = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("Cargo.toml");
    for c in [
        "boa_engine",
        "rquickjs",
        "quick-js",
        "deno_core",
        "v8",
        "mozjs",
        "js-sandbox",
    ] {
        assert!(
            !toml.contains(&format!("\n{c} ")) && !toml.contains(&format!("\n{c}=")),
            "JS engine {c} in Cargo.toml"
        );
    }
    for (rel, text) in all_sources() {
        for c in ["boa_engine", "rquickjs", "quick_js", "deno_core", "mozjs"] {
            assert!(
                !text.contains(&format!("{c}::")),
                "{}: use of {c}",
                rel.display()
            );
        }
    }
}
