//! SPEC-045 AC-045-17 (Rust side) — `explain://support` follows the store, never a timer.

mod support;

use std::sync::{Arc, Mutex};

use flashtrans_ai_lib::explain_commands::{ExplainService, SupportCache, SupportSink};
use flashtrans_ai_lib::models::explainer::ExplainSupport;
use flashtrans_ai_lib::models::{ModelKind, ModelStore};
use support::*;
use tempfile::TempDir;

#[derive(Default)]
struct Sink(Mutex<Vec<ExplainSupport>>);
impl SupportSink for Sink {
    fn emit(&self, s: &ExplainSupport) {
        self.0.lock().unwrap().push(s.clone());
    }
}

fn spec(server: &FakeServer, id: &str, caps: &[&str], seed: u64) -> ModelSpec {
    let bytes = data(seed, 4096);
    let url = server.add(&format!("{id}.bin"), bytes.clone());
    let mut m = ModelSpec::new(
        id,
        "translate",
        vec![FileSpec::new("model.bin", url, bytes)],
    );
    m.extra = serde_json::json!({ "capabilities": caps });
    m
}

async fn install(store: &ModelStore, id: &str) {
    store.download(id).unwrap();
    wait_installed(store, id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_17_support_is_announced_when_it_changes_and_not_otherwise() {
    let dir = TempDir::new().unwrap();
    let server = FakeServer::start(ServerConfig::default()).await;
    let models = [
        spec(&server, "hy", &["translate"], 1),
        spec(&server, "qw", &["translate", "explain"], 2),
    ];
    let store = open_store(
        &dir.path().join("models"),
        &models,
        FakeSystem::roomy(),
        Arc::new(Recorder::default()),
        |_| {},
    );
    let sink = Arc::new(Sink::default());
    let cache = Arc::new(SupportCache::default());
    let svc = ExplainService::new(sink.clone(), store.clone(), true, cache.clone());
    let emitted = || sink.0.lock().unwrap().len();

    install(&store, "hy").await;
    store.set_active(ModelKind::Translate, "hy").unwrap();
    svc.refresh();
    assert_eq!(emitted(), 1);
    assert_eq!(
        sink.0.lock().unwrap()[0].reason,
        Some(flashtrans_ai_lib::models::explainer::Reason::TranslateOnly)
    );
    svc.refresh();
    assert_eq!(emitted(), 1, "nothing changed, nothing announced");

    // A model that explains is installed: announced, and the host's cache follows.
    install(&store, "qw").await;
    svc.refresh();
    assert_eq!(emitted(), 2);
    assert_eq!(sink.0.lock().unwrap()[1].model.as_deref(), Some("qw"));
    assert_eq!(cache.get().unwrap().model.as_deref(), Some("qw"));

    // The learner turns it off: announced once even when asked twice.
    store.set_explainer("none").unwrap();
    svc.announce();
    svc.announce();
    assert_eq!(emitted(), 4);
    assert_eq!(cache.get().unwrap().choice, "none");

    // Deleting the model goes back to a reasoned state.
    store.set_explainer("auto").unwrap();
    store.delete("qw").unwrap();
    svc.refresh();
    assert!(!sink.0.lock().unwrap().last().unwrap().available);
}
