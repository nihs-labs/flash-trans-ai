//! SPEC-056 AC-056-69: real network, run by hand and on a schedule in the public repo:
//!   cargo test --test hf_redirect -- --ignored
//! For every model of the built-in catalog: `GET` the first URL with `Range: bytes=0-1023`,
//! follow every redirect by hand and require each host to pass the embedded allow-list.

use flashtrans_ai_lib::models::{BUILTIN_CATALOG, Catalog, NetPolicy};
use flashtrans_ai_lib::net::HostPolicy;

#[tokio::test]
#[ignore = "real network"]
async fn ac_056_69_every_builtin_model_url_stays_on_allowed_hosts_and_answers() {
    let (catalog, _) = Catalog::parse(BUILTIN_CATALOG, NetPolicy::default()).expect("catalog");
    let policy = HostPolicy::embedded();
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client");
    let mut problems = Vec::new();
    for m in &catalog.models {
        let Some(url) = m.files.first().and_then(|f| f.urls.first()) else {
            continue;
        };
        let mut next = url.clone();
        for _ in 0..10 {
            if let Err(e) = policy.check(&next) {
                problems.push(format!("{}: host not allowed: {e}", m.id));
                break;
            }
            let resp = match client
                .get(&next)
                .header("Range", "bytes=0-1023")
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    problems.push(format!("{}: {e}", m.id));
                    break;
                }
            };
            let status = resp.status();
            if status.is_redirection() {
                let Some(loc) = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|l| resp.url().join(l).ok())
                else {
                    problems.push(format!("{}: redirect without location", m.id));
                    break;
                };
                next = loc.to_string();
                continue;
            }
            if status.as_u16() != 200 && status.as_u16() != 206 {
                problems.push(format!("{}: HTTP {status}", m.id));
            }
            break;
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
