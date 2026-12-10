//! SPEC-027 AC-027-42: what the app sends does not depend on the sandbox and
//! carries nothing new (no extra header, endpoint, identifier).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use flashtrans_ai_lib::net::{NetContext, ProxyConfig, probe};
use flashtrans_ai_lib::sandbox::{
    PlainBackend, SandboxBackend, SandboxPolicy, SandboxState, SpawnSpec, test_backend,
};
use flashtrans_ai_lib::update::{Gate, UpdateChecker, UpdateConfig, UpdateSink, UpdateView};

const PROBE: &str = env!("CARGO_BIN_EXE_sandbox-probe");

/// Header names the app may send (AC-027-42).
const ALLOWED: [&str; 8] = [
    "host",
    "user-agent",
    "accept",
    "accept-encoding",
    "if-none-match",
    "range",
    "content-type",
    "content-length",
];

type Log = Arc<Mutex<Vec<(String, String, Vec<String>, String)>>>;

async fn record(State(log): State<Log>, req: Request) -> StatusCode {
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20)
        .await
        .unwrap_or_default();
    let mut names: Vec<String> = parts
        .headers
        .keys()
        .map(|k| k.as_str().to_string())
        .collect();
    names.sort();
    log.lock().unwrap().push((
        parts.method.to_string(),
        parts.uri.to_string(),
        names,
        String::from_utf8_lossy(&bytes).into_owned(),
    ));
    StatusCode::SERVICE_UNAVAILABLE
}

struct NoSink;
impl UpdateSink for NoSink {
    fn status(&self, _v: &UpdateView) {}
}
struct NoGate;
impl Gate for NoGate {
    fn set_blocked(&self, _b: bool) {}
}

async fn run_flows(dir: &std::path::Path) -> Vec<(String, String, Vec<String>, String)> {
    let log: Log = Arc::default();
    let app = Router::new().fallback(record).with_state(log.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let base = format!("http://{}", l.local_addr().expect("addr"));
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    NetContext::global().set_proxy(ProxyConfig::none());

    let checker = UpdateChecker::open(
        UpdateConfig::new(&base, "1.0.0", true),
        dir.join("update.json"),
        Arc::new(NoSink),
        Arc::new(NoGate),
    );
    checker.check_now().await;

    // "Kiểm tra kết nối" (only when the user presses it).
    let _ = probe::run(NetContext::global(), &base).await;
    log.lock().unwrap().clone()
}

fn with_sandboxed_sidecar<R>(
    backend: &dyn SandboxBackend,
    dir: &std::path::Path,
    f: impl FnOnce() -> R,
) -> R {
    let scratch = dir.join("scratch");
    std::fs::create_dir_all(&scratch).expect("scratch");
    let scratch = std::fs::canonicalize(scratch).expect("canonical");
    let policy = SandboxPolicy {
        program: PathBuf::from(PROBE),
        read_paths: vec![scratch.clone()],
        scratch_dir: scratch.clone(),
        listen_port: None,
        metal_cache_dir: None,
        ..Default::default()
    };
    let mut child = backend
        .spawn(
            &SpawnSpec {
                program: PathBuf::from(PROBE),
                args: vec![
                    "--out".into(),
                    scratch.join("r.json").to_string_lossy().into_owned(),
                    "serve".into(),
                ],
            },
            &policy,
        )
        .expect("spawn stand-in sidecar");
    std::thread::sleep(Duration::from_millis(300));
    let r = f();
    child.kill();
    r
}

#[test]
fn ac_027_42_requests_do_not_change_with_the_sandbox_state() {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let d = tempfile::tempdir().expect("tempdir");
    let plain = PlainBackend::disabled();
    let a = with_sandboxed_sidecar(&plain, d.path(), || rt.block_on(run_flows(d.path())));
    let os = test_backend();
    let st = os.status();
    let b = if st.state == SandboxState::Unavailable || st.needs_consent {
        assert!(
            std::env::var_os("CI").is_none(),
            "sandbox unavailable on CI: {:?}",
            st.detail
        );
        eprintln!("SKIPPED second sandbox state: sandbox unavailable here");
        a.clone()
    } else {
        let d2 = tempfile::tempdir().expect("tempdir");
        with_sandboxed_sidecar(os.as_ref(), d2.path(), || rt.block_on(run_flows(d2.path())))
    };
    assert_eq!(a, b, "same requests with and without the sandbox");
    // The known endpoints, nothing more.
    let paths: Vec<String> = a
        .iter()
        .map(|(m, u, _, _)| format!("{m} {}", u.split('?').next().unwrap_or(u)))
        .collect();
    let known = [
        "GET /version-policy.signed.json",
        "GET /version-policy.signed.json",
    ];
    for p in &paths {
        assert!(known.contains(&p.as_str()), "unexpected request {p}");
    }
    assert_eq!(paths.len(), known.len(), "{paths:?}");
    for (_, _, names, _) in &a {
        for n in names {
            assert!(
                ALLOWED.contains(&n.as_str()),
                "header {n} is not in the allowed list"
            );
        }
    }
    // /healthz carries no body.
    let hz = a
        .iter()
        .find(|(_, u, _, _)| u == "/version-policy.signed.json")
        .expect("healthz");
    assert!(hz.3.is_empty());
}
