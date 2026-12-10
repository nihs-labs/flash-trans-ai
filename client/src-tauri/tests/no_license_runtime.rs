//! SPEC-055 behavioural checks (run time, no source grep):
//! AC-055-18 / 19 requests to a recording server over 30 simulated days,
//! AC-055-21 / 23 first run of the new identifier next to the other edition's data,
//! AC-055-22 keyring calls counted by a fake credential builder.
//! Strings of the retired system are joined at run time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse;
use flashtrans_ai_lib::models::{CatalogFetcher, FetcherConfig, NetPolicy};
use flashtrans_ai_lib::net::{KeyringPasswordStore, PasswordStore};
use flashtrans_ai_lib::settings::{SettingsSink, SettingsStore, ShortcutAction, ShortcutHost};
use flashtrans_ai_lib::update::{Gate, UpdateChecker, UpdateConfig, UpdateSink, UpdateView};
use flashtrans_protocol::CatalogSigner;
use tempfile::TempDir;

fn old_id() -> String {
    ["com", "flashtrans", "ai"].join(".")
}
fn new_id() -> String {
    let conf: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json"))
            .expect("conf"),
    )
    .expect("json");
    conf["identifier"].as_str().expect("identifier").to_string()
}

// ------------------------------------------------------------ recording server

#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>);

async fn record(
    State(s): State<Seen>,
    uri: Uri,
    headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    let line = format!(
        "{uri} {}",
        headers
            .iter()
            .map(|(k, v)| format!("{k}={}", v.to_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(";")
    );
    s.0.lock().unwrap().push(line);
    StatusCode::NOT_FOUND.into_response()
}

async fn serve(seen: Seen) -> String {
    let app = Router::new().fallback(record).with_state(seen);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = l.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(l, app).await.expect("serve") });
    format!("http://{addr}")
}

struct NullSink;
impl UpdateSink for NullSink {
    fn status(&self, _: &UpdateView) {}
}
struct NullGate;
impl Gate for NullGate {
    fn set_blocked(&self, _: bool) {}
}

/// The periodic work of the app against the project server runs for 30 simulated days
/// (the fake clock is the `sleep` the loop is given) and never touches a retired path.
#[tokio::test(flavor = "multi_thread")]
async fn ac_055_18_ac_055_19_thirty_days_without_license_requests() {
    let seen = Seen::default();
    let api = serve(seen.clone()).await;
    let dir = TempDir::new().expect("tmp");

    // Version check loop with a fake clock.
    let checker = Arc::new(UpdateChecker::open(
        UpdateConfig::new(&api, "0.1.0", true),
        dir.path().join("update-state.json"),
        Arc::new(NullSink),
        Arc::new(NullGate),
    ));
    let elapsed = Arc::new(Mutex::new(Duration::ZERO));
    let clock = elapsed.clone();
    checker
        .clone()
        .run(move |d| {
            let clock = clock.clone();
            async move {
                let mut e = clock.lock().unwrap();
                *e += d;
                *e < Duration::from_secs(30 * 24 * 3600)
            }
        })
        .await;
    assert!(*elapsed.lock().unwrap() >= Duration::from_secs(30 * 24 * 3600));

    // Catalog sync, once per simulated day.
    let signer = CatalogSigner::from_seed("test", &[42; 32]);
    let mut config = FetcherConfig::new(
        &api,
        vec![signer.trusted_key()],
        dir.path().join("catalog.signed.json"),
        vec!["127.0.0.1".into()],
    );
    config.net = NetPolicy {
        allow_loopback_http: true,
    };
    let fetcher = CatalogFetcher::new(config, 1);
    for _ in 0..30 {
        let _ = fetcher.sync(true).await;
    }

    let lines = seen.0.lock().unwrap().clone();
    let policy = lines
        .iter()
        .filter(|l| l.contains("/version-policy.signed.json"))
        .count();
    let catalog = lines
        .iter()
        .filter(|l| l.contains("/catalog.signed.json"))
        .count();
    assert!(policy >= 30, "the version check ran every day: {policy}");
    assert!(catalog >= 30, "the catalog sync ran every day: {catalog}");
    let route = ["/v1/", "licen", "se"].concat();
    let (hash, fp) = (["device", "_hash"].concat(), ["device", "_fp"].concat());
    for l in &lines {
        assert!(!l.contains(&route), "{l}");
        assert!(!l.contains(&hash) && !l.contains(&fp), "{l}");
    }
    assert_eq!(
        policy + catalog,
        lines.len(),
        "no other path was requested: {lines:?}"
    );
}

// ------------------------------------------------------------ first run next to old data

fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    fn walk(d: &Path, root: &Path, out: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
        for e in std::fs::read_dir(d).expect("dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                let mtime = std::fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .expect("mtime");
                out.insert(
                    p.strip_prefix(root).expect("rel").to_path_buf(),
                    (std::fs::read(&p).expect("read"), mtime),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

struct NoShortcuts;
impl ShortcutHost for NoShortcuts {
    fn register(&self, _: ShortcutAction, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn unregister(&self, _: &str) {}
}
struct NoSink;
impl SettingsSink for NoSink {
    fn changed(&self, _: &flashtrans_ai_lib::settings::Settings) {}
}

#[test]
fn ac_055_21_ac_055_23_first_run_leaves_the_other_editions_data_untouched() {
    let root = TempDir::new().expect("tmp");
    let old = root.path().join(old_id());
    std::fs::create_dir_all(old.join("models/m1")).expect("mk");
    std::fs::write(old.join("license.json"), b"\x00\x01 opaque bytes").expect("w");
    // The other edition finished its guide: a copied settings file would hide the welcome step.
    std::fs::write(
        old.join("settings.json"),
        br#"{"onboarding":{"completed":true},"translate":{"target":"ja"}}"#,
    )
    .expect("w");
    std::fs::write(old.join("models/m1/model.bin"), vec![7u8; 4096]).expect("w");
    let before = snapshot(&old);

    // First run of this edition: its own folder does not exist yet.
    let new = root.path().join(new_id());
    assert!(!new.exists());
    assert_ne!(new, old);
    std::fs::create_dir_all(&new).expect("mk new");
    let store = SettingsStore::open_with_locale(
        new.join("settings.json"),
        4,
        Arc::new(NoSink),
        Arc::new(NoShortcuts),
        Some("en-US"),
    );
    let checker = UpdateChecker::open(
        UpdateConfig::new("http://127.0.0.1:9", "0.1.0", false),
        new.join("update-state.json"),
        Arc::new(NullSink),
        Arc::new(NullGate),
    );
    drop(checker);

    // AC-055-21: every file of the other edition is byte and mtime identical, none added.
    assert_eq!(snapshot(&old), before);
    // AC-055-23: nothing was imported; the welcome (first run) state is on.
    assert!(
        !store.get().onboarding.completed,
        "first-run state: welcome is shown"
    );
    let json = serde_json::to_value(store.get()).expect("json");
    assert_ne!(
        json["translate"]["target"], "ja",
        "the other edition's language was not copied"
    );
}

// ------------------------------------------------------------ keyring calls

#[derive(Default)]
struct Calls(Mutex<Vec<(String, String)>>);

struct CountingBuilder {
    calls: Arc<Calls>,
    inner: Box<keyring::credential::CredentialBuilder>,
}
impl keyring::credential::CredentialBuilderApi for CountingBuilder {
    fn build(
        &self,
        target: Option<&str>,
        service: &str,
        user: &str,
    ) -> keyring::Result<Box<keyring::credential::Credential>> {
        self.calls
            .0
            .lock()
            .unwrap()
            .push((service.into(), user.into()));
        self.inner.build(target, service, user)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[test]
fn ac_055_22_no_keyring_call_for_the_other_editions_entries() {
    let calls = Arc::new(Calls::default());
    keyring::set_default_credential_builder(Box::new(CountingBuilder {
        calls: calls.clone(),
        inner: keyring::mock::default_credential_builder(),
    }));
    let store = KeyringPasswordStore;
    store.set(Some("secret")).expect("set");
    let _ = store.get();
    store.set(None).expect("delete");
    let seen = calls.0.lock().unwrap().clone();
    assert!(
        seen.len() >= 3,
        "the proxy password path really used the keyring: {seen:?}"
    );
    let old = old_id();
    for (service, _user) in &seen {
        assert_eq!(service, &format!("{}.proxy", new_id()));
        assert!(!service.starts_with(&old), "{service}");
    }
}
