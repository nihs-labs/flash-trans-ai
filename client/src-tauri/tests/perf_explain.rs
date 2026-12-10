//! SPEC-045 AC-045-56 — what it costs to explain next to the translation model, with real
//! models: `pnpm eval:perf -- --explain <E> --with <T>`.
//!
//! `#[ignore]`: needs `llama-server`, two GGUF files and a quiet machine, so it is not part of
//! `test:all`. Configuration (environment, set by `scripts/eval-perf.mjs`):
//!
//! - `FLASHTRANS_PERF_MODEL` / `FLASHTRANS_PERF_MODEL_ID`                 translation model T
//! - `FLASHTRANS_PERF_EXPLAIN_MODEL` / `FLASHTRANS_PERF_EXPLAIN_ID`       explanation model E
//! - `FLASHTRANS_LLAMA_SERVER`   path of `llama-server` (default: bundled build)
//! - `FLASHTRANS_PERF_OUT`       report folder, default `<repo>/target/perf-report`
//!
//! The report has `swap_ms` (kill T, E answers its first chunk), `swap_back_ms` (kill E, T
//! translates the first sentence), `rss_peak_mb` of each process and their sum when both run
//! at once, and the sandbox mechanism. It stays on this machine (ADR-004).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flashtrans_ai_lib::dictionary::explain::Llm;
use flashtrans_ai_lib::error::Result;
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::models::explainer::{ExplainSupport, RunMode};
use flashtrans_ai_lib::translate::context::ContextStore;
use flashtrans_ai_lib::translate::engine::{ChunkSink, ConfigSource, Engine, Job};
use flashtrans_ai_lib::translate::explainer::{Core, ExplainDeps, ExplainerHost};
use flashtrans_ai_lib::translate::glossary::GlossaryStore;
use flashtrans_ai_lib::translate::llama::{OsProcessHost, Sidecar, SidecarConfig};
use flashtrans_ai_lib::translate::prompt::{ChatPayload, Message};
use tokio_util::sync::CancellationToken;

struct Cfg(SidecarConfig);
impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(self.0.clone())
    }
}

struct NoChunks;
impl ChunkSink for NoChunks {
    fn chunk(&self, _: u64, _: &str) {}
}

struct Deps {
    support: Mutex<ExplainSupport>,
    capture: AtomicBool,
    cfg_e: SidecarConfig,
}
impl ExplainDeps for Deps {
    fn support(&self) -> ExplainSupport {
        self.support.lock().unwrap().clone()
    }
    fn config_for(&self, _id: &str) -> Result<SidecarConfig> {
        Ok(self.cfg_e.clone())
    }
    fn capture_running(&self) -> bool {
        self.capture.load(Ordering::SeqCst)
    }
    fn unload_limit(&self) -> Duration {
        Duration::from_secs(3600)
    }
}

fn mb(pid: u32) -> f64 {
    let mut sys = sysinfo::System::new().expect("sysinfo");
    let pid = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    sys.process(pid)
        .map_or(0.0, |p| p.memory() as f64 / 1024.0 / 1024.0)
}

fn payload() -> ChatPayload {
    ChatPayload {
        messages: vec![Message {
            role: "user",
            content: "Explain the Japanese word 勉強 in one short sentence.".into(),
        }],
        chat_template_kwargs: None,
        response_format: None,
        temperature: None,
    }
}

fn support(mode: RunMode, model: &str) -> ExplainSupport {
    ExplainSupport {
        available: true,
        model: Some(model.into()),
        mode: Some(mode),
        ..Default::default()
    }
}

#[ignore = "needs llama-server + two GGUF models; run with `pnpm eval:perf -- --explain <E> --with <T>`"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ac_045_56_swap_and_concurrent_cost_with_real_models() {
    let (Some(t_path), Some(e_path)) = (
        std::env::var_os("FLASHTRANS_PERF_MODEL").map(PathBuf::from),
        std::env::var_os("FLASHTRANS_PERF_EXPLAIN_MODEL").map(PathBuf::from),
    ) else {
        eprintln!(
            "[perf] FLASHTRANS_PERF_MODEL / FLASHTRANS_PERF_EXPLAIN_MODEL are not set: skipping"
        );
        return;
    };
    let id_of = |var: &str, path: &PathBuf| {
        std::env::var(var).unwrap_or_else(|_| {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
    };
    let (t_id, e_id) = (
        id_of("FLASHTRANS_PERF_MODEL_ID", &t_path),
        id_of("FLASHTRANS_PERF_EXPLAIN_ID", &e_path),
    );
    let Some(llama) = std::env::var_os("FLASHTRANS_LLAMA_SERVER")
        .map(PathBuf::from)
        .or_else(flashtrans_ai_lib::translate::llama::locate_binary)
    else {
        eprintln!("[perf] llama-server not found (FLASHTRANS_LLAMA_SERVER): skipping");
        return;
    };
    let dir = tempfile::TempDir::new().unwrap();
    let cores = std::thread::available_parallelism().map_or(4, |c| c.get() as u32);
    let threads = cores.saturating_sub(1).max(1);
    let cfg = |id: &str, path: PathBuf| SidecarConfig {
        model_id: id.into(),
        prompt_family: None,
        model_path: path,
        threads,
        threads_setting: threads,
        ctx_size: 2048,
        compute: flashtrans_ai_lib::compute::eval_device().expect("FLASHTRANS_COMPUTE_DEVICE"),
    };
    // One device setting and one detection for both processes (SPEC-044).
    let compute = Arc::new(
        flashtrans_ai_lib::compute::detect::ComputeService::new(
            Arc::new(OsProcessHost::new()),
            llama.clone(),
            dir.path().join("sidecar-probe-tmp"),
        )
        .with_data_dir(dir.path()),
    );
    let t_side = Sidecar::new(
        Arc::new(OsProcessHost::new()),
        llama.clone(),
        dir.path().join("llama-server.pid"),
    )
    .with_compute(compute.clone());
    let e_side = Sidecar::new(
        Arc::new(OsProcessHost::new()),
        llama,
        dir.path().join("llama-explain.pid"),
    )
    .with_scratch_dir(dir.path().join("llama-explain"))
    .with_compute(compute);
    let engine = Arc::new(Engine::new(
        t_side,
        Arc::new(Cfg(cfg(&t_id, t_path))),
        Arc::new(ContextStore::open(dir.path().join("ctx.json"))),
        Arc::new(GlossaryStore::open(dir.path().join("glossary.json"))),
    ));
    let deps = Arc::new(Deps {
        support: Mutex::new(support(RunMode::Swap, &e_id)),
        capture: AtomicBool::new(false),
        cfg_e: cfg(&e_id, e_path),
    });
    let core = Core::new(e_side, deps.clone());
    engine.set_gate(core.clone());
    let host = ExplainerHost::new(engine.clone(), core.clone());
    let sandbox = engine.sidecar().sandbox_status().mechanism;

    let ask = |first: Arc<Mutex<Option<Instant>>>| {
        let host = &host;
        async move {
            let t0 = Instant::now();
            let cancel = CancellationToken::new();
            let mut on_text = move |_: &str| {
                first.lock().unwrap().get_or_insert_with(Instant::now);
            };
            host.stream(payload(), 64, &cancel, &mut on_text)
                .await
                .expect("explanation");
            t0
        }
    };
    let job = |n: u64| Job {
        id: n,
        text: format!("今日は天気がいいですね。({n})"),
        source: Lang::Ja,
        target: Lang::Vi,
        previous: vec![],
    };

    // swap: T is loaded and idle, nothing is captured → kill T, E answers.
    engine.warm_up().await;
    let first = Arc::new(Mutex::new(None));
    let t0 = ask(first.clone()).await;
    let swap_ms = first
        .lock()
        .unwrap()
        .map_or(0, |f| f.duration_since(t0).as_millis() as u64);
    // swap back: a translation starts → kill E, T loads and translates.
    deps.capture.store(true, Ordering::SeqCst);
    let t1 = Instant::now();
    engine
        .translate(&job(1), &CancellationToken::new(), &NoChunks)
        .await
        .expect("translation");
    let swap_back_ms = t1.elapsed().as_millis() as u64;

    // concurrent: both processes up at once.
    *deps.support.lock().unwrap() = support(RunMode::Concurrent, &e_id);
    deps.capture.store(false, Ordering::SeqCst);
    engine.warm_up().await;
    let first = Arc::new(Mutex::new(None));
    ask(first).await;
    engine
        .translate(&job(2), &CancellationToken::new(), &NoChunks)
        .await
        .expect("translation");
    let rss_t = engine.sidecar().pid().map_or(0.0, mb);
    let rss_e = core.second().pid().map_or(0.0, mb);

    let report = serde_json::json!({
        "translate": t_id, "explain": e_id,
        "swap_ms": swap_ms, "swap_back_ms": swap_back_ms,
        "rss_peak_mb": { "translate": rss_t, "explain": rss_e, "total_concurrent": rss_t + rss_e },
        "sandbox": sandbox,
        "threads": threads, "cpu_cores": cores,
    });
    let out_dir = std::env::var_os("FLASHTRANS_PERF_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/perf-report"));
    std::fs::create_dir_all(&out_dir).unwrap();
    let file = out_dir.join(format!("explain-{e_id}-with-{t_id}.json"));
    std::fs::write(&file, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    eprintln!("[perf] {}", serde_json::to_string_pretty(&report).unwrap());
    eprintln!("[perf] report: {}", file.display());
    host.shutdown();
}
