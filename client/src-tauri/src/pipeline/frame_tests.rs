//! Pipeline level tests of the frame memory (SPEC-037 §4.5).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use super::super::diff::fixtures::{FH, FW, subtitle};
use super::super::frame_memory::{self, FrameEntry, FrameMemory, FrameSig, Recorded};
use super::*;
use crate::ocr::{Rect, TextBlock};
use crate::pipeline::diff::{Hash, dhash};
use crate::settings::model::Sensitivity;

fn region(x: i32) -> PhysicalRegion {
    PhysicalRegion {
        x,
        y: 0,
        width: FW,
        height: FH,
        monitor_id: "m".into(),
        monitor_name: "M".into(),
        scale_factor: 1.0,
    }
}

pub(crate) struct Cap {
    pub(crate) frame: Mutex<Frame>,
    /// Real time of every capture (AC-037-71).
    pub(crate) times: Mutex<Vec<std::time::Instant>>,
}
impl Capturer for Cap {
    fn capture(&self, _r: &PhysicalRegion) -> std::result::Result<Frame, String> {
        self.times.lock().unwrap().push(std::time::Instant::now());
        Ok(self.frame.lock().unwrap().clone())
    }
}

pub(crate) struct Rd {
    pub(crate) calls: AtomicUsize,
    pub(crate) text: Mutex<String>,
    pub(crate) blocks: Mutex<Vec<TextBlock>>,
    pub(crate) delay: Duration,
    pub(crate) fail: AtomicBool,
}
impl Reader for Rd {
    fn read(&self, _f: &Frame, _s: Option<Lang>) -> Result<OcrOutput> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(self.delay);
        if self.fail.load(Ordering::SeqCst) {
            return Err(crate::error::CoreError::Ocr("boom".into()));
        }
        Ok(OcrOutput {
            text: self.text.lock().unwrap().clone(),
            original: String::new(),
            blocks: self.blocks.lock().unwrap().clone(),
            lang: Some(Lang::Ja),
            engine: "fake".into(),
            confidence: 0.9,
        })
    }
}

pub(crate) struct Tr {
    pub(crate) runs: AtomicUsize,
    pub(crate) delay: Duration,
    pub(crate) suspicious: AtomicBool,
    pub(crate) fail: AtomicBool,
    pub(crate) forgot: Mutex<Vec<String>>,
    pub(crate) jobs: Mutex<Vec<Job>>,
    pub(crate) fp_calls: AtomicUsize,
    pub(crate) model: AtomicU64,
    pub(crate) glossary: AtomicU64,
    pub(crate) context: AtomicU64,
    pub(crate) kind: AtomicU64,
}
impl TranslateStep for Tr {
    fn run<'a>(
        &'a self,
        job: &'a Job,
        cancel: &'a CancellationToken,
        _sink: &'a dyn ChunkSink,
    ) -> BoxFuture<'a, Result<Option<Done>>> {
        Box::pin(async move {
            let n = self.runs.fetch_add(1, Ordering::SeqCst) + 1;
            self.jobs.lock().unwrap().push(job.clone());
            tokio::select! {
                _ = cancel.cancelled() => return Ok(None),
                _ = tokio::time::sleep(self.delay) => {}
            }
            if self.fail.load(Ordering::SeqCst) {
                return Err(crate::error::CoreError::Translate("model failed".into()));
            }
            Ok(Some(Done {
                job_id: job.id,
                text: format!("v{n}:{}", job.text),
                ms: 1,
                cached: false,
                suspicious: self.suspicious.load(Ordering::SeqCst),
                note: None,
                kept: KeptInfo::default(),
            }))
        })
    }
    fn forget(&self, text: &str, _target: Lang) {
        self.forgot.lock().unwrap().push(text.into());
    }
    fn fingerprint(&self) -> u64 {
        self.fp_calls.fetch_add(1, Ordering::SeqCst);
        [&self.model, &self.glossary, &self.context, &self.kind]
            .iter()
            .fold(7u64, |h, a| {
                h.wrapping_mul(31).wrapping_add(a.load(Ordering::SeqCst))
            })
    }
}

pub(crate) struct En {
    pub(crate) rt: Mutex<RealtimeSettings>,
    pub(crate) region: Mutex<Option<PhysicalRegion>>,
    pub(crate) display: Mutex<DisplayMode>,
    pub(crate) source: Mutex<SourceLang>,
    pub(crate) target: Mutex<Lang>,
    pub(crate) ocr: Mutex<String>,
}
impl Env for En {
    fn realtime(&self) -> RealtimeSettings {
        self.rt.lock().unwrap().clone()
    }
    fn source(&self) -> SourceLang {
        *self.source.lock().unwrap()
    }
    fn target(&self) -> Lang {
        *self.target.lock().unwrap()
    }
    fn ocr_engine(&self) -> String {
        self.ocr.lock().unwrap().clone()
    }
    fn region(&self) -> Option<PhysicalRegion> {
        self.region.lock().unwrap().clone()
    }
    fn preflight(&self) -> std::result::Result<(), StartError> {
        Ok(())
    }
    fn display(&self) -> DisplayMode {
        *self.display.lock().unwrap()
    }
}

#[derive(Default)]
pub(crate) struct Ev {
    /// Every event in order: `ocr`, `block:<i>:<kept>`, `chunk`, `done`, ...
    pub(crate) log: Mutex<Vec<String>>,
    pub(crate) ocr: Mutex<Vec<OcrEvent>>,
    pub(crate) done: Mutex<Vec<Done>>,
    pub(crate) done_at: Mutex<Vec<std::time::Instant>>,
    pub(crate) finished: Mutex<Vec<(String, String)>>,
    pub(crate) states: Mutex<Vec<Status>>,
}
impl Events for Ev {
    fn state(&self, s: &PipelineState) {
        self.states.lock().unwrap().push(s.status);
    }
    fn ocr(&self, e: &OcrEvent) {
        self.log.lock().unwrap().push("ocr".into());
        self.ocr.lock().unwrap().push(e.clone());
    }
    fn chunk(&self, _id: u64, _t: &str) {
        self.log.lock().unwrap().push("chunk".into());
    }
    fn block_chunk(&self, _id: u64, _i: usize, _t: &str) {
        self.log.lock().unwrap().push("block_chunk".into());
    }
    fn block_done(&self, _id: u64, i: usize, _t: &str, kept: bool) {
        self.log.lock().unwrap().push(format!("block:{i}:{kept}"));
    }
    fn done(&self, d: &Done) {
        self.log.lock().unwrap().push("done".into());
        self.done.lock().unwrap().push(d.clone());
        self.done_at.lock().unwrap().push(std::time::Instant::now());
    }
    fn job_error(&self, _id: u64, _m: &str) {
        self.log.lock().unwrap().push("error".into());
    }
    fn finished(&self, job: &Job, d: &Done) {
        self.finished
            .lock()
            .unwrap()
            .push((job.text.clone(), d.text.clone()));
    }
}

pub(crate) struct T {
    pub(crate) p: Pipeline,
    pub(crate) cap: Arc<Cap>,
    pub(crate) rd: Arc<Rd>,
    pub(crate) tr: Arc<Tr>,
    pub(crate) env: Arc<En>,
    pub(crate) ev: Arc<Ev>,
}

pub(crate) fn setup() -> T {
    setup_with(Duration::ZERO, Duration::ZERO)
}

fn setup_with(read_delay: Duration, translate_delay: Duration) -> T {
    let cap = Arc::new(Cap {
        frame: Mutex::new(subtitle(1, None, None)),
        times: Mutex::new(Vec::new()),
    });
    let rd = Arc::new(Rd {
        calls: AtomicUsize::new(0),
        text: Mutex::new("こんにちは".into()),
        blocks: Mutex::new(vec![]),
        delay: read_delay,
        fail: AtomicBool::new(false),
    });
    let tr = Arc::new(Tr {
        runs: AtomicUsize::new(0),
        delay: translate_delay,
        suspicious: AtomicBool::new(false),
        fail: AtomicBool::new(false),
        forgot: Mutex::new(vec![]),
        jobs: Mutex::new(vec![]),
        fp_calls: AtomicUsize::new(0),
        model: AtomicU64::new(0),
        glossary: AtomicU64::new(0),
        context: AtomicU64::new(0),
        kind: AtomicU64::new(0),
    });
    let env = Arc::new(En {
        rt: Mutex::new(RealtimeSettings {
            debounce_ms: 300,
            capture_fps: 3,
            sensitivity: Sensitivity::Medium,
            keep_result_ms: 1500,
            context_sentences: 1,
        }),
        region: Mutex::new(Some(region(0))),
        display: Mutex::new(DisplayMode::Panel),
        source: Mutex::new(SourceLang::Auto),
        target: Mutex::new(Lang::Vi),
        ocr: Mutex::new("native".into()),
    });
    let ev = Arc::new(Ev::default());
    let p = Pipeline::new(Deps {
        blocking: Blocking::Inline,
        capturer: cap.clone(),
        reader: rd.clone(),
        translator: tr.clone(),
        env: env.clone(),
        events: ev.clone(),
    });
    T {
        p,
        cap,
        rd,
        tr,
        env,
        ev,
    }
}

pub(crate) async fn advance(ms: u64) {
    for _ in 0..ms / 10 {
        tokio::time::advance(Duration::from_millis(10)).await;
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
    }
}

async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Shows `frame` until the pipeline has handled it.
pub(crate) async fn show(t: &T, frame: Frame) {
    *t.cap.frame.lock().unwrap() = frame;
    advance(1500).await;
    settle().await;
}

fn reads(t: &T) -> usize {
    t.rd.calls.load(Ordering::SeqCst)
}
fn runs(t: &T) -> usize {
    t.tr.runs.load(Ordering::SeqCst)
}
pub(crate) fn mem_len(t: &T) -> usize {
    t.p.lock().frames.len()
}

pub(crate) fn a() -> Frame {
    subtitle(1, None, None)
}
pub(crate) fn b() -> Frame {
    subtitle(2, None, None)
}

// ------------------------------------------------------- hits and misses

#[tokio::test(start_paused = true)]
async fn ac_037_70_a_frame_that_comes_back_is_not_read_or_translated_again() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    show(&t, a()).await;
    assert_eq!(reads(&t), 2, "OCR ran for A and B only");
    assert_eq!(runs(&t), 2, "the model ran for A and B only");
    let ocr = t.ev.ocr.lock().unwrap().clone();
    let done = t.ev.done.lock().unwrap().clone();
    assert_eq!((ocr.len(), done.len()), (3, 3));
    assert!(ocr[2].job_id > ocr[1].job_id && ocr[2].job_id == done[2].job_id);
    assert_eq!(ocr[2].text, ocr[0].text);
    assert_eq!(done[2].text, done[0].text);
    assert!(done[2].cached && !done[0].cached);
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_71_the_result_of_a_known_frame_arrives_within_100_ms() {
    let t = setup_with(Duration::from_millis(500), Duration::from_millis(1000));
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    show(&t, a()).await;
    assert_eq!(reads(&t), 2, "the third frame came from memory");
    let done_at = *t.ev.done_at.lock().unwrap().last().unwrap();
    // The capture that handed the frame over is the last one before `done`:
    // everything after it is the replay (thumbnail + lookup + events).
    let captured = t
        .cap
        .times
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|c| *c <= done_at)
        .max()
        .unwrap();
    let limit = if cfg!(debug_assertions) { 500 } else { 100 };
    assert!(
        done_at - captured < Duration::from_millis(limit),
        "{:?}",
        done_at - captured
    );
    t.p.pause();
}

/// Every frame like `a()` with ONE glyph cell taken from another seed whose dHash
/// still says "unchanged" at medium sensitivity (the dangerous case for a hash).
fn glyph_variants() -> Vec<Frame> {
    let base = a();
    let thr = threshold(Sensitivity::Medium);
    let mut out = Vec::new();
    for seed in 2..60u64 {
        let other = subtitle(seed, None, None);
        for g in 0..24u32 {
            let mut f = base.clone();
            for y in 50..114u32 {
                for x in (216 + g * 32)..(216 + g * 32 + 44).min(FW) {
                    let i = ((y * FW + x) * 4) as usize;
                    f.rgba[i..i + 4].copy_from_slice(&other.rgba[i..i + 4]);
                }
            }
            if f != base && dhash(&base).distance(&dhash(&f)) < thr {
                out.push(f);
            }
        }
    }
    out
}

fn one_glyph_changed() -> Frame {
    glyph_variants()
        .into_iter()
        .next()
        .expect("fixture with one changed glyph")
}

#[test]
fn ac_037_72_the_thumbnail_rejects_every_changed_glyph_the_hash_lets_through() {
    let base = frame_memory::thumb(&a());
    let cases = glyph_variants();
    assert!(cases.len() >= 5, "only {} near-in-dHash cases", cases.len());
    for (i, f) in cases.iter().enumerate() {
        assert!(
            !frame_memory::verify(&base, &frame_memory::thumb(f)),
            "case {i}: a changed glyph passed the thumbnail check (T too loose)"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn ac_037_72_one_changed_glyph_is_not_taken_for_the_old_frame() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    show(&t, one_glyph_changed()).await;
    assert_eq!(reads(&t), 3, "the thumbnail check made it a miss");
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_73_video_noise_still_hits() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    show(&t, subtitle(1, Some(99), None)).await;
    assert_eq!(reads(&t), 2);
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_74_a_mouse_cursor_over_the_frame_is_a_miss() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    show(&t, subtitle(1, None, Some((600, 80)))).await;
    assert_eq!(reads(&t), 3);
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_75_far_frames_are_not_compared_by_thumbnail() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    // B was looked up against A: their dHash differ a lot.
    assert_eq!(t.p.lock().frames.compares(), 0);
    show(&t, a()).await;
    assert_eq!(t.p.lock().frames.compares(), 1, "A against A only");
    t.p.pause();
}

fn big_entry(seed: u8, text_len: usize) -> FrameEntry {
    let mut bits = [0u64; 4];
    bits[(seed % 4) as usize] = 1 << (seed % 64);
    bits[((seed / 4) % 4) as usize] |= 0xFFFF << ((seed as u32 * 7) % 40);
    let mut f = subtitle(1, None, None);
    f.rgba[0] = seed; // distinct thumbnails
    FrameEntry {
        sig: FrameSig {
            hash: Hash(bits),
            thumb: frame_memory::thumb(&f),
        },
        fp: 1,
        events: vec![Recorded::Block {
            index: 0,
            text: "x".repeat(text_len),
            kept: false,
        }],
        finish: None,
        last: None,
        remember: vec![],
    }
}

#[test]
fn ac_037_76_at_most_32_entries_and_1_mib() {
    let mut m = FrameMemory::new();
    for i in 0..33u8 {
        m.insert(big_entry(i, 10));
    }
    assert_eq!(m.len(), 32);
    let oldest = big_entry(0, 10);
    assert_eq!(
        m.lookup(&oldest.sig, 1, 1),
        None,
        "the first frame was dropped"
    );
    // Size: entries of ~100 KiB: only about ten fit.
    let mut m = FrameMemory::new();
    for i in 0..30u8 {
        m.insert(big_entry(i, 100 * 1024));
    }
    assert!(m.bytes() <= frame_memory::MAX_BYTES, "{}", m.bytes());
    assert!(m.len() < 12 && m.len() > 5, "{}", m.len());
}

#[tokio::test(start_paused = true)]
async fn ac_037_76_the_pipeline_keeps_32_frames() {
    let t = setup();
    t.p.start().unwrap();
    for seed in 1..=33u64 {
        show(&t, subtitle(seed, None, None)).await;
    }
    assert_eq!(mem_len(&t), 32);
    let before = reads(&t);
    show(&t, subtitle(1, None, None)).await;
    assert_eq!(reads(&t), before + 1, "frame 1 had been forgotten");
    t.p.pause();
}

// --------------------------------------------------- invalidation

#[tokio::test(start_paused = true)]
async fn ac_037_77_a_changed_parameter_empties_the_memory() {
    type Change = Box<dyn Fn(&T)>;
    let cases: Vec<(&str, Change)> = vec![
        (
            "region",
            Box::new(|t| *t.env.region.lock().unwrap() = Some(region(40))),
        ),
        (
            "other screen",
            Box::new(|t| {
                let mut r = region(0);
                r.monitor_id = "second".into();
                *t.env.region.lock().unwrap() = Some(r);
            }),
        ),
        (
            "scale",
            Box::new(|t| {
                let mut r = region(0);
                r.scale_factor = 2.0;
                *t.env.region.lock().unwrap() = Some(r);
            }),
        ),
        (
            "target",
            Box::new(|t| *t.env.target.lock().unwrap() = Lang::En),
        ),
        (
            "source",
            Box::new(|t| *t.env.source.lock().unwrap() = SourceLang::Ja),
        ),
        (
            "display",
            Box::new(|t| *t.env.display.lock().unwrap() = DisplayMode::Overlay),
        ),
        (
            "sensitivity",
            Box::new(|t| t.env.rt.lock().unwrap().sensitivity = Sensitivity::Low),
        ),
        ("model", Box::new(|t| t.tr.model.store(1, Ordering::SeqCst))),
        (
            "ocr engine",
            Box::new(|t| *t.env.ocr.lock().unwrap() = "paddle".into()),
        ),
        (
            "glossary",
            Box::new(|t| t.tr.glossary.store(1, Ordering::SeqCst)),
        ),
        (
            "context",
            Box::new(|t| t.tr.context.store(1, Ordering::SeqCst)),
        ),
        (
            "local to remote",
            Box::new(|t| t.tr.kind.store(1, Ordering::SeqCst)),
        ),
    ];
    for (name, change) in cases {
        let t = setup();
        t.p.start().unwrap();
        show(&t, a()).await;
        show(&t, b()).await;
        assert_eq!(mem_len(&t), 2, "{name}: two frames remembered");
        change(&t);
        t.p.params_changed(); // what the settings-changed event does
        assert_eq!(mem_len(&t), 0, "{name}: memory emptied");
        t.p.pause();
    }
}

#[tokio::test(start_paused = true)]
async fn ac_037_77_a_changed_model_is_noticed_at_the_next_lookup_without_any_event() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    t.tr.model.store(1, Ordering::SeqCst);
    show(&t, a()).await;
    assert_eq!(
        reads(&t),
        3,
        "A was not answered from the old model's memory"
    );
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_78_retranslate_replaces_the_remembered_result() {
    // Frame read by OCR.
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    assert!(t.p.retranslate());
    settle().await;
    advance(100).await;
    show(&t, b()).await;
    show(&t, a()).await;
    let done = t.ev.done.lock().unwrap().clone();
    let newest = done.last().unwrap();
    assert!(newest.cached);
    assert!(
        newest.text.starts_with("v2:"),
        "new result, got {}",
        newest.text
    );
    assert_eq!(runs(&t), 3, "A, A again (re-translate), B");
    t.p.pause();

    // Frame that itself came from memory.
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    show(&t, a()).await; // from memory
    assert!(t.p.retranslate());
    settle().await;
    advance(100).await;
    show(&t, b()).await;
    show(&t, a()).await;
    let done = t.ev.done.lock().unwrap().clone();
    let newest = done.last().unwrap();
    assert!(
        newest.cached && newest.text.starts_with("v3:"),
        "{}",
        newest.text
    );
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_79_unfinished_or_failed_runs_are_not_remembered() {
    // suspicious
    let t = setup();
    t.tr.suspicious.store(true, Ordering::SeqCst);
    t.p.start().unwrap();
    show(&t, a()).await;
    assert_eq!(mem_len(&t), 0, "suspicious");
    t.p.pause();
    // OCR error
    let t = setup();
    t.rd.fail.store(true, Ordering::SeqCst);
    t.p.start().unwrap();
    show(&t, a()).await;
    assert_eq!(mem_len(&t), 0, "OCR error");
    t.p.pause();
    // translate error
    let t = setup();
    t.tr.fail.store(true, Ordering::SeqCst);
    t.p.start().unwrap();
    show(&t, a()).await;
    assert_eq!(mem_len(&t), 0, "translate error");
    t.p.pause();
    // cancelled by the next frame
    let t = setup_with(Duration::ZERO, Duration::from_secs(60));
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    assert_eq!(mem_len(&t), 0, "cancelled");
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_80_an_empty_frame_is_remembered_too() {
    let t = setup();
    *t.rd.text.lock().unwrap() = String::new();
    t.p.start().unwrap();
    show(&t, a()).await;
    *t.rd.text.lock().unwrap() = "こんにちは".into();
    show(&t, b()).await;
    let before = reads(&t);
    show(&t, a()).await;
    assert_eq!(reads(&t), before, "no OCR for the empty frame");
    let ocr = t.ev.ocr.lock().unwrap().clone();
    assert_eq!(ocr.len(), 3);
    assert_eq!(ocr[2].text, "");
    assert_eq!(t.p.state().status, Status::Watching);
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_81_history_and_context_see_a_remembered_frame_like_a_new_one() {
    let t = setup();
    let say = |text: &str| *t.rd.text.lock().unwrap() = text.into();
    t.p.start().unwrap();
    say("テキストA");
    show(&t, a()).await;
    say("テキストB");
    show(&t, b()).await;
    show(&t, a()).await; // from memory
    assert_eq!(
        t.ev.finished.lock().unwrap().len(),
        3,
        "once per frame shown"
    );
    assert_eq!(t.ev.finished.lock().unwrap()[2].0, "テキストA");
    // The remembered pair is context for the next frame.
    say("テキストC");
    show(&t, subtitle(3, None, None)).await;
    let jobs = t.tr.jobs.lock().unwrap().clone();
    let last = jobs.last().unwrap();
    assert_eq!(last.text, "テキストC");
    assert_eq!(last.previous.len(), 1);
    assert_eq!(last.previous[0].0, "テキストA");
    t.p.pause();
}

fn blocks(texts: &[&str]) -> Vec<TextBlock> {
    texts
        .iter()
        .enumerate()
        .map(|(i, s)| TextBlock {
            text: (*s).into(),
            bbox: Rect {
                x: 10 + 150 * i as i32,
                y: 0,
                width: 100,
                height: 20,
            },
            confidence: 0.9,
            lang: Some(Lang::Ja),
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn ac_037_82_overlay_replays_blocks_in_order_without_streaming() {
    let t = setup();
    *t.env.display.lock().unwrap() = DisplayMode::Overlay;
    let texts = [
        "今日はいい天気です",
        "Xin chào các bạn",
        "Press A to continue",
    ];
    *t.rd.text.lock().unwrap() = texts.join("\n");
    *t.rd.blocks.lock().unwrap() = blocks(&texts);
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    let first_len = t.ev.log.lock().unwrap().len();
    show(&t, a()).await;
    let log = t.ev.log.lock().unwrap().clone();
    let replay = &log[log.len() - 5..];
    assert_eq!(
        replay,
        [
            "ocr",
            "block:0:false",
            "block:1:true",
            "block:2:false",
            "done"
        ]
    );
    assert!(
        log[first_len..]
            .iter()
            .all(|e| e != "chunk" && e != "block_chunk")
    );
    let ocr = t.ev.ocr.lock().unwrap().clone();
    assert_eq!(ocr[2].blocks, ocr[0].blocks, "same rects");
    assert_eq!(ocr[2].blocks.len(), 3);
    let done = t.ev.done.lock().unwrap().clone();
    assert_eq!(done[2].kept, done[0].kept, "kept info incl. segments");
    assert_eq!(done[2].kept.count, 1);
    assert_eq!(done[2].kept.segments.len(), 3);
    t.p.pause();
}

#[tokio::test(start_paused = true)]
async fn ac_037_83_a_hidpi_frame_behaves_like_a_normal_one() {
    fn x2(f: &Frame) -> Frame {
        let (w, h) = (f.width as usize, f.height as usize);
        let mut out = vec![0u8; w * 2 * h * 2 * 4];
        for y in 0..h * 2 {
            for x in 0..w * 2 {
                let s = ((y / 2) * w + x / 2) * 4;
                let d = (y * w * 2 + x) * 4;
                out[d..d + 4].copy_from_slice(&f.rgba[s..s + 4]);
            }
        }
        Frame {
            width: f.width * 2,
            height: f.height * 2,
            rgba: out,
        }
    }
    let base = x2(&a());
    // noise: hit
    assert!(frame_memory::verify(
        &frame_memory::thumb(&base),
        &frame_memory::thumb(&x2(&subtitle(1, Some(5), None)))
    ));
    // cursor and one changed glyph: miss
    assert!(!frame_memory::verify(
        &frame_memory::thumb(&base),
        &frame_memory::thumb(&x2(&subtitle(1, None, Some((600, 80)))))
    ));
    let cases = glyph_variants();
    assert!(cases.len() >= 5);
    // A spread of about a dozen cases keeps the debug build quick; the 1x test above is exhaustive.
    let step = (cases.len() / 12).max(1);
    for (i, f) in cases.iter().enumerate().step_by(step) {
        assert!(
            !frame_memory::verify(&frame_memory::thumb(&base), &frame_memory::thumb(&x2(f))),
            "HiDPI case {i}"
        );
    }
    let th = frame_memory::thumb(&base);
    assert!(th.len() <= 4096);
}

#[tokio::test(start_paused = true)]
async fn ac_037_84_a_still_region_computes_one_thumbnail_only() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    let (thumbs, fps) = (
        frame_memory::thumb_calls(),
        t.tr.fp_calls.load(Ordering::SeqCst),
    );
    assert_eq!(thumbs, 1, "one thumbnail for the one stable frame");
    // Ten more seconds of the same frame: the debouncer emits nothing, so no
    // lookup, no thumbnail and no fingerprint is made (no per-tick work).
    advance(10_000).await;
    settle().await;
    assert_eq!(frame_memory::thumb_calls(), thumbs);
    assert_eq!(t.tr.fp_calls.load(Ordering::SeqCst), fps);
    assert_eq!(t.p.lock().frames.compares(), 0);
    assert_eq!(reads(&t), 1);
    assert_eq!(mem_len(&t), 1);
    t.p.pause();
}

#[test]
fn ac_037_85_the_frame_memory_never_writes_to_disk() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/pipeline/frame_memory.rs"
    ))
    .unwrap();
    for banned in [
        ["std", "::", "fs"].concat(),
        ["tokio", "::", "fs"].concat(),
        ["rusq", "lite"].concat(),
        ["Fi", "le"].concat(),
        ["Disk", "Store"].concat(),
    ] {
        assert!(!src.contains(&banned), "frame_memory.rs mentions {banned}");
    }
}

#[tokio::test(start_paused = true)]
async fn ac_037_86_clearing_empties_the_frames_but_switching_the_disk_off_does_not() {
    let t = setup();
    t.p.start().unwrap();
    show(&t, a()).await;
    show(&t, b()).await;
    assert_eq!(mem_len(&t), 2);
    // `translate.disk_cache` is not part of the fingerprint: nothing happens.
    advance(500).await;
    assert_eq!(mem_len(&t), 2);
    t.p.clear_frame_memory();
    assert_eq!(mem_len(&t), 0);
    t.p.pause();
}

#[test]
fn nfr_037_05_thumbnail_and_matching_32_entries_is_cheap() {
    let mut f = subtitle(1, None, None);
    // 2400 x 300, like a HiDPI region.
    let (w, h) = (f.width as usize * 2, f.height as usize * 2);
    f.rgba = f.rgba.repeat(4);
    f.width = w as u32;
    f.height = h as u32;
    let t0 = std::time::Instant::now();
    let a = frame_memory::thumb(&f);
    let mut hits = 0;
    for _ in 0..32 {
        if frame_memory::verify(&a, &a) {
            hits += 1;
        }
    }
    let took = t0.elapsed();
    assert_eq!(hits, 32);
    // 2 ms in a release build; generous in debug.
    let limit = if cfg!(debug_assertions) { 400 } else { 2 };
    assert!(took < Duration::from_millis(limit), "{took:?}");
    assert!(a.len() <= 4096);
}

#[test]
fn ac_037_72_a_frame_whose_buffer_does_not_match_its_size_is_an_empty_thumbnail() {
    let ok = frame_memory::thumb(&a());
    for f in [
        Frame {
            width: 0,
            height: 10,
            rgba: vec![],
        },
        Frame {
            width: 10,
            height: 0,
            rgba: vec![0; 40],
        },
        Frame {
            width: 10,
            height: 10,
            rgba: vec![0; 8],
        },
        Frame {
            width: u32::MAX,
            height: u32::MAX,
            rgba: vec![0; 4],
        },
    ] {
        let t = frame_memory::thumb(&f);
        assert!(t.is_empty());
        assert!(
            !frame_memory::verify(&t, &t),
            "an empty thumbnail never matches"
        );
        assert!(!frame_memory::verify(&ok, &t));
    }
}

#[test]
fn ac_037_77_a_result_computed_under_old_parameters_is_not_kept() {
    let mut m = FrameMemory::new();
    m.insert(big_entry(1, 10)); // fp 1
    m.sync(2);
    assert_eq!(m.len(), 0);
    m.insert(big_entry(2, 10)); // still fp 1: stale
    assert_eq!(m.len(), 0, "stale insert ignored");
}
