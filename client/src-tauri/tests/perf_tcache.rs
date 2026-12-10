//! SPEC-037 — NFR-037-03 (frame memory, case A -> B -> A, frames of 1200x150 and
//! 2400x300) and NFR-037-09 (disk memory after a restart) with a real model.
//! Run with `pnpm eval:perf -- --tcache`.
//!
//! `#[ignore]`: needs `llama-server` and a GGUF file, and a quiet CPU, so it is
//! not part of `test:all`. Environment (same as `perf_real`):
//!
//! - `FLASHTRANS_PERF_MODEL`     path of the GGUF file (unset: the test skips)
//! - `FLASHTRANS_PERF_MODEL_ID`  catalog id (default: file stem). Required when the file is
//!   not named after the catalog id (the app stores models as `<id>/model.gguf`): the id
//!   picks the prompt family, and a wrong family makes the model answer "", which is
//!   `suspicious` and never remembered (AC-037-79), so A -> B -> A reads A again.
//! - `FLASHTRANS_LLAMA_SERVER`   absolute path of `llama-server` (default: bundled build;
//!   cargo runs the test from `src-tauri/`, so a relative path does not resolve)
//! - `FLASHTRANS_PERF_N`         pairs of sentences per frame size, default 7 (max 7)
//!
//! The OCR is a stand-in that returns the fixture sentence (and a marker text
//! when the frame must not be read again); translation is the real sidecar.
//!
//! Method. The capturer stamps every capture with an `Instant`. The frame is
//! "stable" when the debouncer has seen it unchanged, which is the last capture
//! before the `done` event (a frame-memory hit answers within milliseconds, so
//! no further capture comes in between). NFR-037-03 ("< 100 ms from the stable
//! frame") is `done_at - last_capture_before_done` (p95 and max reported).
//! NFR-037-09 is the time from the change of the picture to `done`, for p95 and
//! max <= 850 ms (NFR-021-05), with no model call: the sidecar of the restarted
//! engine must never have been started.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flashtrans_ai_lib::error::Result;
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::ocr::{Frame, OcrOutput};
use flashtrans_ai_lib::pipeline::capture::Capturer;
use flashtrans_ai_lib::pipeline::runner::{
    Blocking, Deps, Env, Events, OcrEvent, Pipeline, PipelineState, Reader, StartError,
};
use flashtrans_ai_lib::region::geometry::PhysicalRegion;
use flashtrans_ai_lib::settings::model::{DisplayMode, RealtimeSettings, Sensitivity, SourceLang};
use flashtrans_ai_lib::translate::context::ContextStore;
use flashtrans_ai_lib::translate::disk_cache::TranslationVault;
use flashtrans_ai_lib::translate::engine::{ConfigSource, Done, Engine, Job};
use flashtrans_ai_lib::translate::glossary::GlossaryStore;
use flashtrans_ai_lib::translate::llama::{OsProcessHost, Sidecar, SidecarConfig};

const DEBOUNCE_MS: u64 = 300;
const FPS: u64 = 3;
const MUST_NOT_BE_READ: &str = "<<FRAME READ AGAIN>>";
const SIZES: [(u32, u32); 2] = [(1200, 150), (2400, 300)];

/// A frame of random 40 px blocks: every seed gives a very different hash.
fn frame(seed: u64, (w, h): (u32, u32)) -> Frame {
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

/// Shows the frame of the current seed and size; stamps every capture.
struct Seeded {
    seed: AtomicU64,
    wide: AtomicBool,
    /// Frames are drawn once so that drawing one is not counted as capture time.
    cache: Mutex<HashMap<(u64, bool), Frame>>,
    captures: Mutex<Vec<Instant>>,
}
impl Seeded {
    fn new() -> Self {
        Self {
            seed: AtomicU64::new(1),
            wide: AtomicBool::new(false),
            cache: Mutex::new(HashMap::new()),
            captures: Mutex::new(Vec::new()),
        }
    }
}
impl Capturer for Seeded {
    fn capture(&self, _r: &PhysicalRegion) -> std::result::Result<Frame, String> {
        let key = (
            self.seed.load(Ordering::SeqCst),
            self.wide.load(Ordering::SeqCst),
        );
        let f = self
            .cache
            .lock()
            .unwrap()
            .entry(key)
            .or_insert_with(|| frame(key.0, SIZES[usize::from(key.1)]))
            .clone();
        self.captures.lock().unwrap().push(Instant::now());
        Ok(f)
    }
}

struct Script {
    text: Mutex<String>,
    reads: AtomicUsize,
}
impl Reader for Script {
    fn read(&self, _f: &Frame, _s: Option<Lang>) -> Result<OcrOutput> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(OcrOutput {
            text: self.text.lock().unwrap().clone(),
            original: String::new(),
            blocks: vec![],
            lang: Some(Lang::En),
            engine: "perf-fake".into(),
            confidence: 1.0,
        })
    }
}

struct PerfEnv;
impl Env for PerfEnv {
    fn realtime(&self) -> RealtimeSettings {
        RealtimeSettings {
            debounce_ms: DEBOUNCE_MS as u32,
            capture_fps: FPS as u32,
            sensitivity: Sensitivity::Medium,
            keep_result_ms: 1500,
            context_sentences: 0,
        }
    }
    fn source(&self) -> SourceLang {
        SourceLang::En
    }
    fn target(&self) -> Lang {
        Lang::Vi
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

/// When each `done` event came, with its text, in order.
#[derive(Default)]
struct Dones(Mutex<Vec<(Instant, String)>>);
impl Events for Dones {
    fn state(&self, _: &PipelineState) {}
    fn ocr(&self, _: &OcrEvent) {}
    fn chunk(&self, _: u64, _: &str) {}
    fn done(&self, d: &Done) {
        self.0
            .lock()
            .unwrap()
            .push((Instant::now(), d.text.clone()));
    }
    fn job_error(&self, id: u64, m: &str) {
        eprintln!("[perf] job {id} failed: {m}");
    }
}

struct Rig {
    pipeline: Pipeline,
    seed: Arc<Seeded>,
    script: Arc<Script>,
    dones: Arc<Dones>,
    engine: Arc<Engine>,
}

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
    fn forget(&self, text: &str, target: Lang) {
        self.0.forget(text, target);
    }
}

fn rig(cfg: SidecarConfig, llama: PathBuf, data: &std::path::Path, tag: &str) -> Rig {
    let host = Arc::new(OsProcessHost::new());
    let sidecar = Sidecar::new(host, llama, data.join(format!("llama-{tag}.pid")));
    let vault = TranslationVault::open(data);
    let engine = Arc::new(
        Engine::new(
            sidecar,
            Arc::new(Cfg(cfg)),
            Arc::new(ContextStore::open(data.join(format!("ctx-{tag}.json")))),
            Arc::new(GlossaryStore::open(
                data.join(format!("glossary-{tag}.json")),
            )),
        )
        .with_vault(vault),
    );
    let seed = Arc::new(Seeded::new());
    let script = Arc::new(Script {
        text: Mutex::new(String::new()),
        reads: AtomicUsize::new(0),
    });
    let dones = Arc::new(Dones::default());
    let pipeline = Pipeline::new(Deps {
        blocking: Blocking::Thread,
        capturer: seed.clone(),
        reader: script.clone(),
        translator: Arc::new(Step(engine.clone())),
        env: Arc::new(PerfEnv),
        events: dones.clone(),
    });
    Rig {
        pipeline,
        seed,
        script,
        dones,
        engine,
    }
}

/// One result seen by [`Rig::show`].
struct Shown {
    /// Change of the picture -> `done`.
    total_ms: u64,
    /// Last capture before `done` -> `done`.
    since_capture_ms: u64,
    text: String,
}

impl Rig {
    /// Shows `frame(seed)` of size `SIZES[wide]` and waits for the next `done`.
    async fn show(&self, seed: u64, wide: bool, ocr_text: &str) -> Shown {
        let before = self.dones.0.lock().unwrap().len();
        *self.script.text.lock().unwrap() = ocr_text.to_string();
        let t = Instant::now();
        self.seed.wide.store(wide, Ordering::SeqCst);
        self.seed.seed.store(seed, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            {
                let d = self.dones.0.lock().unwrap();
                if d.len() > before {
                    let (at, text) = d[before].clone();
                    let last = self
                        .seed
                        .captures
                        .lock()
                        .unwrap()
                        .iter()
                        .rev()
                        .find(|c| **c <= at)
                        .copied()
                        .unwrap_or(t);
                    return Shown {
                        total_ms: at.duration_since(t).as_millis() as u64,
                        since_capture_ms: at.duration_since(last).as_millis() as u64,
                        text,
                    };
                }
            }
            assert!(Instant::now() < deadline, "no result in 90 s: {ocr_text}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn p95(v: &mut [u64]) -> u64 {
    v.sort_unstable();
    v[((v.len() * 95).div_ceil(100))
        .saturating_sub(1)
        .min(v.len() - 1)]
}

#[ignore = "needs llama-server + a GGUF model; run with `pnpm eval:perf:tcache`"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nfr_037_03_and_09_frame_memory_and_disk_memory_with_a_real_model() {
    let Some(model) = std::env::var_os("FLASHTRANS_PERF_MODEL").map(PathBuf::from) else {
        eprintln!("[perf] FLASHTRANS_PERF_MODEL is not set: skipping");
        return;
    };
    let Some(llama) = std::env::var_os("FLASHTRANS_LLAMA_SERVER")
        .map(PathBuf::from)
        .or_else(flashtrans_ai_lib::translate::llama::locate_binary)
    else {
        eprintln!("[perf] llama-server not found (FLASHTRANS_LLAMA_SERVER): skipping");
        return;
    };
    let model_id = std::env::var("FLASHTRANS_PERF_MODEL_ID").unwrap_or_else(|_| {
        model
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let pairs: usize = std::env::var("FLASHTRANS_PERF_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7)
        .min(7);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let sentences: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("tests/eval/perf/sentences.json")).unwrap(),
    )
    .unwrap();
    let list: Vec<String> = sentences["en"]
        .as_array()
        .unwrap()
        .iter()
        .take(pairs * 4)
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(list.len(), pairs * 4, "not enough fixture sentences");

    let data = tempfile::TempDir::new().unwrap();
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

    // ---- First run: A -> B -> A for each frame size, then everything is on disk.
    let one = rig(cfg.clone(), llama.clone(), data.path(), "one");
    one.engine.warm_up().await;
    one.pipeline.start().expect("pipeline starts");
    tokio::time::sleep(Duration::from_millis(1500)).await; // first (blank) frame settles
    let mut translations = vec![];
    let mut aba: Vec<(u64, u64)> = vec![]; // (since_capture_ms, total_ms) per frame size, concatenated
    let mut per_size: Vec<Vec<u64>> = vec![];
    for (k, wide) in [false, true].into_iter().enumerate() {
        let mut since = vec![];
        for i in 0..pairs {
            let n = (k * pairs + i) * 2;
            let base = 1000 + (n as u64) * 2;
            let (sa, sb) = (base, base + 1);
            let a = one.show(sa, wide, &list[n]).await;
            let b = one.show(sb, wide, &list[n + 1]).await;
            // An empty result is flagged suspicious and never remembered (AC-037-79); it
            // happens when the model id is not the catalog id (the prompt family is
            // guessed from it), e.g. the default id of a file called `model.gguf`.
            assert!(
                !a.text.trim().is_empty(),
                "the model returned nothing: set FLASHTRANS_PERF_MODEL_ID to the catalog id (e.g. qwen3-1.7b-q4km)"
            );
            translations.push(a.text.clone());
            translations.push(b.text);
            let reads = one.script.reads.load(Ordering::SeqCst);
            let again = one.show(sa, wide, MUST_NOT_BE_READ).await;
            assert_eq!(again.text, a.text, "A shows the same translation again");
            assert_eq!(
                one.script.reads.load(Ordering::SeqCst),
                reads,
                "A -> B -> A: the second A is not read (OCR) again"
            );
            since.push(again.since_capture_ms);
            aba.push((again.since_capture_ms, again.total_ms));
        }
        per_size.push(since);
    }
    one.pipeline.pause();
    let mut verdicts = vec![];
    for (k, since) in per_size.iter_mut().enumerate() {
        let (w, h) = SIZES[k];
        let raw = since.clone();
        let max = *since.iter().max().unwrap();
        let p = p95(since);
        eprintln!(
            "[perf] NFR-037-03 A->B->A {w}x{h}: ms from the last capture to done {raw:?}; p95 {p} max {max} (< 100)"
        );
        verdicts.push((w, h, p, max));
    }
    eprintln!(
        "[perf] A->B->A, change of picture -> done (ms, includes debounce {DEBOUNCE_MS} + capture interval {}): {:?}",
        1000 / FPS,
        aba.iter().map(|x| x.1).collect::<Vec<_>>()
    );
    one.engine.vault().expect("vault").flush();
    drop(one);

    // ---- Restart: new engine, new vault on the same folder, new frame memory,
    // a sidecar that is never started. Other pictures, so only the disk tier can hit.
    let two = rig(cfg, llama, data.path(), "two");
    two.pipeline.start().expect("pipeline starts");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let mut disk_ms = vec![];
    for (i, text) in list.iter().enumerate() {
        let got = two.show(5000 + i as u64, false, text).await;
        assert_eq!(
            &got.text, &translations[i],
            "same translation from disk: {text}"
        );
        disk_ms.push(got.total_ms);
    }
    two.pipeline.pause();
    assert!(
        two.engine.sidecar().pid().is_none(),
        "the model was never started after the restart: every answer came from disk"
    );
    let max = *disk_ms.iter().max().unwrap();
    let mut sorted = disk_ms.clone();
    let disk_p95 = p95(&mut sorted);
    eprintln!("[perf] NFR-037-09 restart: done_ms {disk_ms:?}; p95 {disk_p95} max {max} (<= 850)");

    for (w, h, p, max) in verdicts {
        assert!(
            p < 100,
            "NFR-037-03 {w}x{h}: p95 {p} ms from the last capture (max {max})"
        );
    }
    assert!(
        disk_p95 <= 850 && max <= 850,
        "NFR-037-09: p95 {disk_p95} ms, max {max} ms"
    );
}
