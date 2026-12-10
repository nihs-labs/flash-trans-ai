//! Smoke test against the real built-in catalog and Hugging Face (network!).
//! Ignored by default; run with:
//!   cargo test --manifest-path src-tauri/Cargo.toml --test real_download -- --ignored
//! Downloads the smallest catalog model (~10MB) into a temp dir and deletes it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use flashtrans_ai_lib::models::{
    BUILTIN_CATALOG, Catalog, EventSink, ModelState, ModelStore, NetPolicy, ProgressEvent,
    RealSystem, StoreConfig,
};

struct Quiet;
impl EventSink for Quiet {
    fn state_changed(&self, id: &str, state: &ModelState, _version: u64) {
        eprintln!("[{id}] {}", state.name());
    }
    fn progress(&self, _: &ProgressEvent) {}
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "network: downloads ~10MB from Hugging Face"]
async fn smallest_builtin_model_downloads_and_verifies() {
    let (catalog, warnings) = Catalog::parse(BUILTIN_CATALOG, NetPolicy::default()).unwrap();
    assert!(warnings.is_empty());
    let smallest = catalog
        .models
        .iter()
        .min_by_key(|m| m.size_bytes())
        .unwrap()
        .id
        .clone();

    let dir = tempfile::TempDir::new().unwrap();
    let store = ModelStore::open(
        catalog,
        Arc::new(RealSystem),
        Arc::new(Quiet),
        StoreConfig::new(dir.path().join("models")),
    )
    .unwrap();

    let t = Instant::now();
    store.download(&smallest).unwrap();
    loop {
        match store.state(&smallest).unwrap() {
            ModelState::Installed => break,
            ModelState::Failed { error } => panic!("{smallest} failed: {error}"),
            _ if t.elapsed() > Duration::from_secs(300) => panic!("timeout"),
            _ => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
    eprintln!("{smallest} installed in {:?}", t.elapsed());
    store.delete(&smallest).unwrap();
    assert_eq!(store.state(&smallest), Some(ModelState::NotInstalled));
}

/// SPEC-026 AC-026-21 (nightly `verify-catalog`, outside `test:all`): every URL of
/// the SPEC-026 models answers a HEAD with `Content-Length` = `size`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "network: HEAD requests to Hugging Face"]
async fn ac_026_21_new_model_urls_have_the_expected_content_length() {
    let (catalog, _) = Catalog::parse(BUILTIN_CATALOG, NetPolicy::default()).unwrap();
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .unwrap();
    for id in [
        "hy-mt2-1.8b-q4km",
        "hy-mt2-7b-q4km",
        "hy-mt2-30b-a3b-q4km",
        "gemma-4-e2b-q4km",
        "gemma-4-12b-q4km",
        "translategemma-12b-q4km",
        "qwen3-30b-a3b-2507-q4km",
    ] {
        let m = catalog.get(id).unwrap_or_else(|| panic!("{id} missing"));
        for f in &m.files {
            for url in &f.urls {
                let resp = http.head(url).send().await.unwrap();
                assert!(
                    resp.status().is_success(),
                    "{id}: {url} -> {}",
                    resp.status()
                );
                let len = resp
                    .headers()
                    .get(reqwest::header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok());
                assert_eq!(len, Some(f.size), "{id}: {url}");
            }
        }
    }
}
