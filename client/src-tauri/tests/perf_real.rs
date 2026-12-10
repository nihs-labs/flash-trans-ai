//! SPEC-021 AC-021-05 — latency / RAM with a real model. `pnpm eval:perf`.
//!
//! `#[ignore]`: needs `llama-server` and a GGUF file, and a quiet CPU, so it is
//! not part of `test:all`. Configuration (environment):
//!
//! - `FLASHTRANS_PERF_MODEL`     path of the GGUF file (unset → the test skips)
//! - `FLASHTRANS_PERF_MODEL_ID`  catalog id, e.g. `qwen3-1.7b-q4km` (default: file stem)
//! - `FLASHTRANS_LLAMA_SERVER`   path of `llama-server` (default: bundled build)
//! - `FLASHTRANS_PERF_DIRS`      directions, default `en-vi,ja-vi,vi-en`
//! - `FLASHTRANS_PERF_N`         sentences per direction, default 30
//! - `FLASHTRANS_PERF_OUT`       report folder, default `<repo>/target/perf-report`
//!
//! The OCR is a stand-in that returns the fixture sentence; translation is
//! the real sidecar. The report stays on this machine (ADR-004).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flashtrans_ai_lib::error::Result;
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::ocr::{Frame, OcrOutput};
use flashtrans_ai_lib::perf::{Clock, LatencyRecorder, Percentiles, Report, Stats};
use flashtrans_ai_lib::pipeline::capture::Capturer;
use flashtrans_ai_lib::pipeline::runner::{
    Blocking, Deps, Env, Events, OcrEvent, Pipeline, PipelineState, Reader, StartError,
};
use flashtrans_ai_lib::region::geometry::PhysicalRegion;
use flashtrans_ai_lib::settings::model::{DisplayMode, RealtimeSettings, Sensitivity, SourceLang};
use flashtrans_ai_lib::translate::context::ContextStore;
use flashtrans_ai_lib::translate::engine::Job;
use flashtrans_ai_lib::translate::engine::{ConfigSource, Done, Engine};
use flashtrans_ai_lib::translate::glossary::GlossaryStore;
use flashtrans_ai_lib::translate::llama::{OsProcessHost, Sidecar, SidecarConfig};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap()
}

struct WallClock(Instant);
impl Clock for WallClock {
    fn now_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

/// A frame of random 40 px blocks: every seed gives a very different hash.
fn frame(seed: u64) -> Frame {
    let (w, h) = (1200u32, 150u32);
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut blocks = vec![0u8; ((w / 40 + 1) * (h / 40 + 1)) as usize];
    for b in &mut blocks {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        *b = if s & 1 == 0 { 20 } else { 235 };
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = blocks[((y / 40) * (w / 40 + 1) + x / 40) as usize];
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Frame {
        width: w,
        height: h,
        rgba,
    }
}

struct Seeded(AtomicU64);
impl Capturer for Seeded {
    fn capture(&self, _r: &PhysicalRegion) -> std::result::Result<Frame, String> {
        Ok(frame(self.0.load(Ordering::SeqCst)))
    }
}

struct Script {
    text: Mutex<String>,
    lang: Mutex<Lang>,
}
impl Reader for Script {
    fn read(&self, _f: &Frame, _s: Option<Lang>) -> Result<OcrOutput> {
        Ok(OcrOutput {
            text: self.text.lock().unwrap().clone(),
            original: String::new(),
            blocks: vec![],
            lang: Some(*self.lang.lock().unwrap()),
            engine: "perf-fake".into(),
            confidence: 1.0,
        })
    }
}

struct PerfEnv {
    source: Mutex<Lang>,
    target: Mutex<Lang>,
}
impl Env for PerfEnv {
    fn realtime(&self) -> RealtimeSettings {
        RealtimeSettings {
            debounce_ms: 300,
            capture_fps: 3,
            sensitivity: Sensitivity::Medium,
            keep_result_ms: 1500,
            context_sentences: 0,
        }
    }
    fn source(&self) -> SourceLang {
        match *self.source.lock().unwrap() {
            Lang::Vi => SourceLang::Vi,
            Lang::En => SourceLang::En,
            Lang::Ja => SourceLang::Ja,
        }
    }
    fn target(&self) -> Lang {
        *self.target.lock().unwrap()
    }
    fn region(&self) -> Option<PhysicalRegion> {
        Some(PhysicalRegion {
            x: 0,
            y: 0,
            width: 1200,
            height: 150,
            monitor_id: "perf".into(),
            monitor_name: "perf".into(),
            scale_factor: 1.0,
        })
    }
    fn preflight(&self) -> std::result::Result<(), StartError> {
        Ok(())
    }
    fn display(&self) -> DisplayMode {
        DisplayMode::Panel
    }
    /// Warm-up is measured on its own (`load_ms`).
    fn warm_up_allowed(&self) -> bool {
        false
    }
}

struct Cfg(SidecarConfig);
impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(self.0.clone())
    }
}

struct NoEvents;
impl Events for NoEvents {
    fn state(&self, _: &PipelineState) {}
    fn ocr(&self, _: &OcrEvent) {}
    fn chunk(&self, _: u64, _: &str) {}
    fn done(&self, _: &Done) {}
    fn job_error(&self, id: u64, m: &str) {
        eprintln!("[perf] job {id} failed: {m}");
    }
}

fn lang(code: &str) -> Lang {
    match code {
        "vi" => Lang::Vi,
        "en" => Lang::En,
        "ja" => Lang::Ja,
        other => panic!("unknown language {other}"),
    }
}

/// Peak RSS of one process, sampled every 100 ms until `stop` is set.
fn sample_rss(pid: u32, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<u64> {
    std::thread::spawn(move || {
        let mut sys = sysinfo::System::new().expect("sysinfo");
        let pid = sysinfo::Pid::from_u32(pid);
        let mut peak = 0u64;
        while !stop.load(Ordering::SeqCst) {
            sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
            if let Some(p) = sys.process(pid) {
                peak = peak.max(p.memory());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        peak
    })
}

#[ignore = "needs llama-server + a GGUF model; run with `pnpm eval:perf`"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ac_021_05_real_model_latency_and_ram() {
    let Some(model) = std::env::var_os("FLASHTRANS_PERF_MODEL").map(PathBuf::from) else {
        eprintln!("[perf] FLASHTRANS_PERF_MODEL is not set: skipping");
        return;
    };
    let root = repo_root();
    let model_id = std::env::var("FLASHTRANS_PERF_MODEL_ID").unwrap_or_else(|_| {
        model
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let Some(llama) = std::env::var_os("FLASHTRANS_LLAMA_SERVER")
        .map(PathBuf::from)
        .or_else(flashtrans_ai_lib::translate::llama::locate_binary)
    else {
        eprintln!("[perf] llama-server not found (FLASHTRANS_LLAMA_SERVER): skipping");
        return;
    };
    let n: usize = std::env::var("FLASHTRANS_PERF_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let dirs = std::env::var("FLASHTRANS_PERF_DIRS").unwrap_or_else(|_| "en-vi,ja-vi,vi-en".into());
    let sentences: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("tests/eval/perf/sentences.json")).unwrap(),
    )
    .unwrap();

    let dir = tempfile::TempDir::new().unwrap();
    let cores = std::thread::available_parallelism().map_or(4, |c| c.get() as u32);
    let threads = cores.saturating_sub(1).max(1);
    let cfg = SidecarConfig {
        model_id: model_id.clone(),
        prompt_family: None,
        model_path: model,
        threads,
        threads_setting: threads,
        ctx_size: 2048,
        compute: flashtrans_ai_lib::compute::eval_device().expect("FLASHTRANS_COMPUTE_DEVICE"),
    };
    let host = Arc::new(OsProcessHost::new());
    // The device choice of the app (SPEC-044): `FLASHTRANS_COMPUTE_DEVICE`.
    let compute = Arc::new(
        flashtrans_ai_lib::compute::detect::ComputeService::new(
            host.clone(),
            llama.clone(),
            dir.path().join("sidecar-tmp"),
        )
        .with_data_dir(dir.path()),
    );
    let sidecar = Sidecar::new(host, llama, dir.path().join("llama.pid")).with_compute(compute);
    let engine = Arc::new(Engine::new(
        sidecar,
        Arc::new(Cfg(cfg)),
        Arc::new(ContextStore::open(dir.path().join("ctx.json"))),
        Arc::new(GlossaryStore::open(dir.path().join("glossary.json"))),
    ));

    // Cold start: spawn + load + first token.
    let t = Instant::now();
    engine.warm_up().await;
    let load_ms = t.elapsed().as_millis() as u64;
    let pid = engine.sidecar().pid().expect("llama-server is running");
    let stop = Arc::new(AtomicBool::new(false));
    let rss = sample_rss(pid, stop.clone());

    let recorder = Arc::new(LatencyRecorder::new(
        Arc::new(WallClock(Instant::now())),
        Some(Arc::new(NoEvents)),
    ));
    let seed = Arc::new(Seeded(AtomicU64::new(1)));
    let script = Arc::new(Script {
        text: Mutex::new(String::new()),
        lang: Mutex::new(Lang::En),
    });
    let env = Arc::new(PerfEnv {
        source: Mutex::new(Lang::En),
        target: Mutex::new(Lang::Vi),
    });
    struct Step(Arc<Engine>);
    impl flashtrans_ai_lib::pipeline::runner::TranslateStep for Step {
        fn run<'a>(
            &'a self,
            job: &'a Job,
            cancel: &'a tokio_util::sync::CancellationToken,
            sink: &'a dyn flashtrans_ai_lib::translate::engine::ChunkSink,
        ) -> futures_util::future::BoxFuture<'a, Result<Option<Done>>> {
            Box::pin(self.0.translate(job, cancel, sink))
        }
        fn forget(&self, text: &str, target: flashtrans_ai_lib::lang::Lang) {
            self.0.forget(text, target);
        }
    }
    let pipeline = Pipeline::new(Deps {
        blocking: Blocking::Thread,
        capturer: seed.clone(),
        reader: script.clone(),
        translator: Arc::new(Step(engine.clone())),
        env: env.clone(),
        events: recorder.clone(),
    });
    pipeline.start().expect("pipeline starts");
    tokio::time::sleep(Duration::from_millis(1500)).await; // first (blank) frame settles

    let mut all = Stats {
        finished: 0,
        cancelled: 0,
        ocr: Percentiles::default(),
        first_chunk: Percentiles::default(),
        done: Percentiles::default(),
    };
    let (mut cold_done, mut cached_done): (Vec<u64>, Vec<u64>) = (vec![], vec![]);
    let mut first_chunk = vec![];
    let mut done_ms = vec![];
    let mut next_seed = 10u64;
    for pass in 0..2 {
        for d in dirs.split(',') {
            let (s, t) = d.split_once('-').expect("direction like en-vi");
            *env.source.lock().unwrap() = lang(s);
            *env.target.lock().unwrap() = lang(t);
            *script.lang.lock().unwrap() = lang(s);
            let list = sentences[s].as_array().expect("sentences for the language");
            for text in list.iter().take(n) {
                *script.text.lock().unwrap() = text.as_str().unwrap().to_string();
                let before = recorder.jobs().len();
                next_seed += 1;
                recorder.mark_change();
                seed.0.store(next_seed, Ordering::SeqCst);
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    let jobs = recorder.jobs();
                    if jobs.len() > before && jobs.last().is_some_and(|j| j.t_done.is_some()) {
                        let j = jobs.last().unwrap();
                        let ms = j.t_done.unwrap() - j.t_change;
                        if pass == 0 {
                            done_ms.push(ms);
                            first_chunk
                                .push(j.t_first_chunk.unwrap_or(j.t_done.unwrap()) - j.t_change);
                        } else {
                            cached_done.push(ms);
                        }
                        break;
                    }
                    assert!(Instant::now() < deadline, "no translation in 60 s: {text}");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }
    }
    pipeline.pause();
    stop.store(true, Ordering::SeqCst);
    let rss_peak_mb = rss.join().unwrap() as f64 / 1024.0 / 1024.0;

    // Cold restart after an unload (NFR-021-06): free, then time one job.
    assert!(
        engine.sidecar().unload_if_idle(Duration::from_millis(1)),
        "idle sidecar unloads"
    );
    let t = Instant::now();
    let job = Job {
        id: 9999,
        // Not in the cache: the first pass already translated the fixture.
        text: format!("{} (cold start)", sentences["en"][0].as_str().unwrap()),
        source: Lang::En,
        target: Lang::Vi,
        previous: vec![],
    };
    engine
        .translate(&job, &tokio_util::sync::CancellationToken::new(), &NullSink)
        .await
        .unwrap();
    cold_done.push(t.elapsed().as_millis() as u64);

    all.finished = done_ms.len();
    all.cancelled = recorder.stats().cancelled;
    all.first_chunk = Percentiles::of(&mut first_chunk);
    all.done = Percentiles::of(&mut done_ms);
    all.ocr = recorder.stats().ocr;
    let cached_p95 = Percentiles::of(&mut cached_done).p95;
    let mut metrics: BTreeMap<String, f64> = all.metrics();
    metrics.insert("rss_peak_mb".into(), rss_peak_mb);
    metrics.insert("load_ms".into(), load_ms as f64);
    metrics.insert("cached_done_p95_ms".into(), cached_p95 as f64);
    metrics.insert("cold_done_ms".into(), cold_done[0] as f64);
    let thresholds: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("tests/eval/thresholds.json")).unwrap(),
    )
    .unwrap();
    let device = engine.sidecar().running_device().unwrap_or_default();
    let device_name = match device.kind {
        flashtrans_ai_lib::compute::DeviceKind::Cpu => "cpu",
        flashtrans_ai_lib::compute::DeviceKind::Gpu => "gpu",
        flashtrans_ai_lib::compute::DeviceKind::Hybrid => "hybrid",
    };
    // AC-044-55: the limits are for the device the threshold entry names.
    // `auto` that ended on the GPU is still `auto` for the limits.
    let setting =
        match flashtrans_ai_lib::compute::eval_device().expect("FLASHTRANS_COMPUTE_DEVICE") {
            flashtrans_ai_lib::compute::ComputeDevice::Auto => "auto",
            flashtrans_ai_lib::compute::ComputeDevice::Cpu => "cpu",
            flashtrans_ai_lib::compute::ComputeDevice::Gpu => "gpu",
            flashtrans_ai_lib::compute::ComputeDevice::Hybrid => "hybrid",
        };
    let outcome = flashtrans_ai_lib::perf::check_thresholds_on(
        &metrics,
        &thresholds,
        &model_id,
        setting,
        device_name,
    );
    let report = Report {
        model_id: model_id.clone(),
        sentences: all.finished,
        stats: all,
        rss_peak_mb,
        load_ms,
        cached_done_p95_ms: cached_p95,
        outcome: outcome.clone(),
        compute_device: device_name.to_string(),
        compute_setting: setting.to_string(),
        backend: device
            .backend
            .map_or("cpu", flashtrans_ai_lib::compute::GpuBackend::as_str)
            .to_string(),
        gpu_layers: device.n_gpu_layers,
    };
    let out_dir = std::env::var_os("FLASHTRANS_PERF_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/perf-report"));
    std::fs::create_dir_all(&out_dir).unwrap();
    let file = out_dir.join(format!("{model_id}.json"));
    let json = serde_json::json!({
        "report": report,
        "metrics": metrics,
        "cold_done_ms": cold_done[0],
        "threads": threads,
        "cpu_cores": cores,
    });
    std::fs::write(&file, serde_json::to_string_pretty(&json).unwrap()).unwrap();
    eprintln!("[perf] {}", serde_json::to_string_pretty(&json).unwrap());
    eprintln!("[perf] report: {}", file.display());
    for w in &outcome.warnings {
        eprintln!("[perf] warning: {w}");
    }
    assert!(
        outcome.violations.is_empty(),
        "over the limits (AC-021-03): {:?}",
        outcome.violations
    );
}

struct NullSink;
impl flashtrans_ai_lib::translate::engine::ChunkSink for NullSink {
    fn chunk(&self, _: u64, _: &str) {}
}
