//! Capture → diff → debounce → OCR → translate loop (SPEC-002 AC-01..12).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::capture::Capturer;
use super::debounce::Debouncer;
use super::diff::{dhash, threshold};
use super::frame_memory::{FrameEntry, FrameMemory, FrameSig, LastState, Recorded, thumb};
use super::plan::{Action, Planned, plan_blocks};
use crate::error::Result;
use crate::lang::Lang;
use crate::ocr::{Frame, OcrOutput};
use crate::overlay::geometry::{LogicalRect, map_block};
use crate::region::geometry::PhysicalRegion;
use crate::settings::model::{DisplayMode, RealtimeSettings, SourceLang};
use crate::translate::engine::{
    ChunkSink, Done, Job, KeepReason, KeptInfo, KeptSegment, already_note,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Idle,
    Watching,
    Ocr,
    Translating,
    Paused,
    /// SPEC-039: no new capture / OCR / translation, the result on screen stays.
    Held,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PipelineState {
    pub status: Status,
    /// Error / pause reason code, e.g. `no_region`, `capture_failed`.
    pub reason: Option<String>,
    pub message: Option<String>,
    pub last_change_ms: Option<u64>,
    /// Capture loop is active (the UI's start / pause button follows this,
    /// not `status`: an OCR error keeps the loop running).
    pub running: bool,
}

impl PipelineState {
    fn new(status: Status) -> Self {
        Self {
            status,
            reason: None,
            message: None,
            last_change_ms: None,
            running: false,
        }
    }
    fn with(status: Status, reason: &str, message: &str) -> Self {
        Self {
            reason: Some(reason.into()),
            message: Some(message.into()),
            ..Self::new(status)
        }
    }
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// Why the pipeline cannot start (AC-002-02, AC-002-09).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartError {
    pub reason: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrEvent {
    pub job_id: u64,
    /// Empty = the text disappeared (SPEC-005 AC-14).
    pub text: String,
    pub source: Option<Lang>,
    pub target: Lang,
    pub ms: u64,
    /// Overlay mode only (SPEC-007): blocks in overlay window coordinates, in the
    /// order their translations arrive on `translate://block`.
    pub blocks: Vec<OverlayBlock>,
    /// "Read text only" (SPEC-040): `text` is the whole result, no translation
    /// follows (no `chunk` / `block` / `done`).
    #[serde(default)]
    pub ocr_only: bool,
    /// `text` with one `'\n'` per OCR line, for "Chép gốc" (AC-040-30, AC-005-18).
    /// `None` = same as `text`. `text` itself stays joined: it is the translator input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
}

/// One OCR block placed on the overlay window (AC-007-02).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverlayBlock {
    pub text: String,
    pub rect: LogicalRect,
}

pub trait Reader: Send + Sync {
    fn read(&self, frame: &Frame, source: Option<Lang>) -> Result<OcrOutput>;
}

pub trait TranslateStep: Send + Sync {
    fn run<'a>(
        &'a self,
        job: &'a Job,
        cancel: &'a CancellationToken,
        sink: &'a dyn ChunkSink,
    ) -> BoxFuture<'a, Result<Option<Done>>>;
    /// Drops cached results for `text` (re-translate, AC-005-07 / AC-004-08).
    fn forget(&self, text: &str, target: Lang);
    /// Hash of the model, glossary and user context in effect: a cached frame
    /// result is only reused while it stays the same (SPEC-037 §6.3).
    fn fingerprint(&self) -> u64 {
        0
    }
    /// Loads the model before the first job (SPEC-021 AC-021-12). Never fails
    /// loudly: a real failure shows up on the first job (AC-021-15).
    fn warm_up(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
}

/// Live inputs read on every tick (AC-002-03, AC-002-10).
pub trait Env: Send + Sync {
    fn realtime(&self) -> RealtimeSettings;
    /// Frames per second in effect: `capture_fps`, lowered by battery saver
    /// (SPEC-021 AC-021-36).
    fn effective_fps(&self) -> u32 {
        self.realtime().capture_fps
    }
    /// Enough free RAM to load the model right at start (AC-021-13).
    fn warm_up_allowed(&self) -> bool {
        true
    }
    fn source(&self) -> SourceLang;
    fn target(&self) -> Lang;
    /// OCR engine in use (part of the frame memory fingerprint, SPEC-037).
    fn ocr_engine(&self) -> String {
        String::new()
    }
    fn region(&self) -> Option<PhysicalRegion>;
    /// Every precondition except the region (models, permission, update gate).
    fn preflight(&self) -> std::result::Result<(), StartError>;
    /// "Read text only": stop after OCR, never translate (SPEC-040).
    fn ocr_only(&self) -> bool {
        false
    }
    /// The display mode the user saved, even while "read text only" shows the panel:
    /// the blocks kept for turning the mode off follow it (SPEC-040 review).
    fn saved_display(&self) -> DisplayMode {
        self.display()
    }
    /// Result panel or overlay (SPEC-007 AC-007-12).
    fn display(&self) -> DisplayMode {
        DisplayMode::Panel
    }
    /// The region selector overlay is open: the loop must not capture, or the
    /// dimmed overlay would end up in the frame (SPEC-001 AC-001-35).
    fn selecting(&self) -> bool {
        false
    }
    /// The context popup sits over the region (no room outside it): capture
    /// waits like it does for the selector (SPEC-038 AC-038-27, 28).
    fn popup_overlap(&self) -> bool {
        false
    }
}

pub trait Events: Send + Sync {
    fn state(&self, s: &PipelineState);
    fn ocr(&self, e: &OcrEvent);
    fn chunk(&self, job_id: u64, text_so_far: &str);
    fn done(&self, d: &Done);
    fn job_error(&self, job_id: u64, message: &str);
    /// A valid translation finished (no "Đã là…" note, not suspicious): the
    /// history hook (SPEC-009 AC-009-02). Called right after `done`.
    fn finished(&self, _job: &Job, _done: &Done) {}
    /// Overlay mode: block `index` of job `job_id` is translated (AC-007-12), or
    /// kept as is when `kept` (already in the target language, SPEC-036).
    fn block_done(&self, _job_id: u64, _index: usize, _text: &str, _kept: bool) {}
    /// Overlay mode: block `index` is still being translated; `text_so_far`
    /// is that block only, already cleaned (SPEC-007 AC-007-13).
    fn block_chunk(&self, _job_id: u64, _index: usize, _text_so_far: &str) {}
}

/// Overlay mode: streams "finished blocks + current block so far" to the panel.
struct BlockChunks<'a> {
    events: &'a dyn Events,
    prefix: String,
    /// Index of the block being translated.
    index: usize,
    /// Overlay mode also streams the block alone on `block_chunk`.
    per_block: bool,
}
impl ChunkSink for BlockChunks<'_> {
    fn chunk(&self, job_id: u64, t: &str) {
        // Same 50 ms pace as the engine already applied (AC-007-13).
        if self.per_block {
            self.events.block_chunk(job_id, self.index, t);
        }
        if self.prefix.is_empty() {
            self.events.chunk(job_id, t);
        } else {
            self.events.chunk(job_id, &format!("{}\n{t}", self.prefix));
        }
    }
}

/// How blocking capture / OCR calls run. Tests use `Inline` so paused tokio
/// time stays deterministic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocking {
    Thread,
    Inline,
}

async fn blocking<T: Send + 'static>(
    mode: Blocking,
    f: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, String> {
    match mode {
        Blocking::Inline => Ok(f()),
        Blocking::Thread => tokio::task::spawn_blocking(f)
            .await
            .map_err(|e| e.to_string()),
    }
}

pub struct Deps {
    pub blocking: Blocking,
    pub capturer: Arc<dyn Capturer>,
    pub reader: Arc<dyn Reader>,
    pub translator: Arc<dyn TranslateStep>,
    pub env: Arc<dyn Env>,
    pub events: Arc<dyn Events>,
}

/// A finished (source, translation) pair and the OCR text of the frame it came from,
/// so a re-translate never sees its own old translation as context.
struct HistoryPair {
    frame: String,
    source: String,
    translation: String,
}

/// Inputs of one translate run (SPEC-036).
struct PlanJob {
    id: u64,
    /// The whole OCR text.
    text: String,
    /// One entry per OCR block (or the whole text when there are no blocks).
    texts: Vec<String>,
    /// Overlay mode: one job and one `block` event per block.
    per_block: bool,
    fixed: Option<Lang>,
    target: Lang,
    /// Drop cached results before translating (re-translate).
    forget: bool,
    /// Where to keep the result for the frame memory (SPEC-037).
    record: Option<Recording>,
}

/// The frame a translate run belongs to, and the OCR event it announced.
struct Recording {
    sig: FrameSig,
    fp: u64,
    ocr: OcrEvent,
    /// What `retranslate` and the context need, as of this frame (taken when the
    /// job was made, not when it ends).
    last: LastState,
}

/// Splits the planned blocks into parts (SPEC-036). Overlay mode: one part per block.
/// Panel mode: the blocks to translate between two kept blocks are ONE part (one
/// model call) whose source is the language with most characters (a tie goes to the
/// first block, which is the fixed source when there is one); blocks without letters
/// join the neighbouring part and only stand alone when nothing is next to them.
fn build_parts(planned: &[Planned], per_block: bool) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    if per_block {
        for (i, b) in planned.iter().enumerate() {
            let source = match b.action {
                Action::Keep(_) => None,
                Action::Translate(s) => Some(s),
            };
            parts.push(Part {
                text: b.text.clone(),
                source,
                first: i,
            });
        }
        return parts;
    }
    struct Group {
        text: String,
        first: usize,
        weights: Vec<(Lang, usize)>,
    }
    fn close(group: &mut Option<Group>, parts: &mut Vec<Part>) {
        if let Some(g) = group.take() {
            let mut best: Option<(Lang, usize)> = None;
            for &(l, w) in &g.weights {
                if best.is_none_or(|(_, bw)| w > bw) {
                    best = Some((l, w));
                }
            }
            parts.push(Part {
                text: g.text,
                source: best.map(|(l, _)| l),
                first: g.first,
            });
        }
    }
    let mut group: Option<Group> = None;
    let mut pending: Vec<(usize, String)> = Vec::new();
    for (i, b) in planned.iter().enumerate() {
        match b.action {
            Action::Keep(KeepReason::NoLetters) => {
                if let Some(g) = group.as_mut() {
                    g.text.push('\n');
                    g.text.push_str(&b.text);
                } else {
                    pending.push((i, b.text.clone()));
                }
            }
            Action::Keep(KeepReason::SameAsTarget) => {
                close(&mut group, &mut parts);
                for (j, t) in pending.drain(..) {
                    parts.push(Part {
                        text: t,
                        source: None,
                        first: j,
                    });
                }
                parts.push(Part {
                    text: b.text.clone(),
                    source: None,
                    first: i,
                });
            }
            Action::Translate(src) => {
                let g = group.get_or_insert_with(|| {
                    let first = pending.first().map_or(i, |(j, _)| *j);
                    let mut text = String::new();
                    for (_, t) in pending.drain(..) {
                        text.push_str(&t);
                        text.push('\n');
                    }
                    Group {
                        text,
                        first,
                        weights: Vec::new(),
                    }
                });
                if !g.text.is_empty() && !g.text.ends_with('\n') {
                    g.text.push('\n');
                }
                g.text.push_str(&b.text);
                let w = b.text.chars().count();
                match g.weights.iter_mut().find(|(l, _)| *l == src) {
                    Some(e) => e.1 += w,
                    None => g.weights.push((src, w)),
                }
            }
        }
    }
    close(&mut group, &mut parts);
    for (j, t) in pending.drain(..) {
        parts.push(Part {
            text: t,
            source: None,
            first: j,
        });
    }
    parts
}

/// A kept block (`source = None`) or blocks sent to the model together.
struct Part {
    text: String,
    source: Option<Lang>,
    /// Index of the first block of this part.
    first: usize,
}

struct Inner {
    state: PipelineState,
    run: Option<CancellationToken>,
    job: Option<CancellationToken>,
    next_job: u64,
    /// (source, translation) of finished lines, newest last.
    history: Vec<HistoryPair>,
    /// Last OCR text + languages, for re-translate.
    last: Option<(String, Lang, Lang)>,
    /// Fixed source language of the last OCR text (`None` = auto).
    last_fixed: Option<Lang>,
    /// Block texts of the last OCR text (SPEC-036), for re-translate.
    last_texts: Vec<String>,
    /// Overlay mode: blocks of the last OCR text, for re-translate.
    last_blocks: Vec<OverlayBlock>,
    /// Last OCR text with one `\n` per line, for "Chép gốc" after a re-announce.
    last_original: Option<String>,
    /// Last OCR error already reported (AC-003-11: report once).
    ocr_error: Option<String>,
    /// Recent frames and their results (SPEC-037 part B).
    frames: FrameMemory,
    /// Signature of the frame on screen, for re-translate (SPEC-037).
    last_frame: Option<FrameSig>,
    /// The result on screen (SPEC-039 "kết quả đang hiển thị").
    shown: Option<Shown>,
    /// Newest job that announced its OCR result.
    ocr_job: u64,
    /// What a held result was translated with (target + model + glossary +
    /// context); a later change makes one re-translate (SPEC-039 AC-039-70, 71).
    held_fp: Option<u64>,
}

/// The newest job whose OCR text was shown; `empty_since` is set when a later
/// frame had no text and the result is only kept for `keep_result_ms`.
#[derive(Debug, Clone, Copy)]
struct Shown {
    empty_since: Option<tokio::time::Instant>,
}

/// Why `hold` refused (SPEC-039 AC-039-33, 34).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HoldError {
    pub reason: &'static str,
}

enum ResumeError {
    NotHeld,
    Start(StartError),
}

#[derive(Clone)]
pub struct Pipeline {
    deps: Arc<Deps>,
    inner: Arc<Mutex<Inner>>,
    /// Serialises `start` so a double click / shortcut can't start two loops.
    starting: Arc<Mutex<()>>,
    /// Orders state changes with their events, so a freeze and a pause racing each
    /// other never leave the UI on the older state (SPEC-039).
    order: Arc<Mutex<()>>,
    /// Frame comparison state; kept while the result is held (SPEC-039 AC-039-81).
    deb: Arc<Mutex<Debouncer>>,
}

/// Time to the next capture (SPEC-021 §4.2): `P` while active, `min(2P, 1 s)`
/// when idle, and never later than the moment a changed frame can be confirmed
/// (`confirm_in`, AC-021-06).
pub fn next_wait(fps: u32, idle: bool, confirm_in: Option<Duration>) -> Duration {
    let p = 1000 / fps.clamp(1, 10) as u64;
    let p = if idle { (2 * p).min(1000) } else { p };
    let p = Duration::from_millis(p);
    confirm_in.map_or(p, |c| p.min(c))
}

const MAX_CAPTURE_FAILURES: u32 = 3;
const LOG_EVERY: Duration = Duration::from_secs(10);

impl Pipeline {
    pub fn new(deps: Deps) -> Self {
        Self {
            deps: Arc::new(deps),
            inner: Arc::new(Mutex::new(Inner {
                state: PipelineState::new(Status::Idle),
                run: None,
                job: None,
                next_job: 0,
                history: Vec::new(),
                last: None,
                last_fixed: None,
                last_texts: Vec::new(),
                last_blocks: Vec::new(),
                last_original: None,
                ocr_error: None,
                frames: FrameMemory::new(),
                last_frame: None,
                shown: None,
                ocr_job: 0,
                held_fp: None,
            })),
            starting: Arc::new(Mutex::new(())),
            order: Arc::new(Mutex::new(())),
            deb: Arc::new(Mutex::new(Debouncer::new())),
        }
    }

    fn deb(&self) -> MutexGuard<'_, Debouncer> {
        self.deb.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn state(&self) -> PipelineState {
        self.lock().state.clone()
    }

    fn set_state(&self, mut s: PipelineState) {
        let _order = self.order.lock().unwrap_or_else(|p| p.into_inner());
        {
            let mut g = self.lock();
            s.running = g.run.is_some();
            if s.last_change_ms.is_none() {
                s.last_change_ms = g.state.last_change_ms;
            }
            if g.state == s {
                return;
            }
            g.state = s.clone();
        }
        self.deps.events.state(&s);
    }

    /// Status for a job step; a paused pipeline keeps showing `Paused`.
    fn set_job_state(&self, s: PipelineState, cancel: &CancellationToken) {
        if !cancel.is_cancelled() && self.is_running() {
            self.set_state(s);
        }
    }

    /// "Read text only" is on (SPEC-040).
    pub fn ocr_only(&self) -> bool {
        self.deps.env.ocr_only()
    }

    pub fn is_running(&self) -> bool {
        self.lock().run.is_some()
    }

    /// Starts the loop (AC-002-01). Must be called inside a tokio runtime.
    pub fn start(&self) -> std::result::Result<(), StartError> {
        // A frozen translation is released instead of stacking a second loop on it.
        if self.is_held() && self.release_hold() {
            return Ok(());
        }
        let _starting = self.starting.lock().unwrap_or_else(|p| p.into_inner());
        if self.is_running() {
            return Ok(());
        }
        if self.deps.env.region().is_none() {
            return Err(StartError {
                reason: "no_region",
                message: "no valid region".into(),
            });
        }
        if let Err(e) = self.deps.env.preflight() {
            self.set_state(PipelineState::with(Status::Error, e.reason, &e.message));
            return Err(e);
        }
        let token = CancellationToken::new();
        self.lock().run = Some(token.clone());
        self.deb().reset();
        self.set_state(PipelineState::new(Status::Watching));
        // AC-040-12 / 13: reading text only never loads the translation model.
        if !self.deps.env.ocr_only() && self.deps.env.warm_up_allowed() {
            tokio::spawn(self.deps.translator.warm_up());
        }
        let me = self.clone();
        tokio::spawn(async move { me.run_loop(token, false).await });
        Ok(())
    }

    pub fn is_held(&self) -> bool {
        self.lock().state.status == Status::Held
    }

    /// A result is on screen that a hold can keep (SPEC-039 "Có thể giữ").
    pub fn can_hold(&self) -> bool {
        let keep = Duration::from_millis(self.deps.env.realtime().keep_result_ms as u64);
        let g = self.lock();
        g.run.is_some()
            && g.shown.is_some_and(|s| {
                s.empty_since
                    .is_none_or(|t| tokio::time::Instant::now().duration_since(t) < keep)
            })
    }

    /// "Đóng băng": stops capturing, keeps the result (AC-039-30..34, 38). A job
    /// that already announced its OCR runs on to `done` (AC-039-31); one that has
    /// not is dropped (AC-039-32).
    pub fn hold(&self) -> std::result::Result<(), HoldError> {
        let _starting = self.starting.lock().unwrap_or_else(|p| p.into_inner());
        let _order = self.order.lock().unwrap_or_else(|p| p.into_inner());
        let keep = Duration::from_millis(self.deps.env.realtime().keep_result_ms as u64);
        let fp = self.held_fingerprint();
        // Check, take the loop and switch the state under ONE lock: a pause or a new
        // job cannot slip in between (AC-039-30, 33, 34, 38).
        let new_state = {
            let mut g = self.lock();
            if g.state.status == Status::Held {
                return Ok(());
            }
            if g.run.is_none() {
                return Err(HoldError {
                    reason: "not_running",
                });
            }
            let shown = g.shown.is_some_and(|s| {
                s.empty_since
                    .is_none_or(|t| tokio::time::Instant::now().duration_since(t) < keep)
            });
            if !shown {
                return Err(HoldError {
                    reason: "nothing_to_hold",
                });
            }
            let stale = if g.ocr_job == g.next_job {
                None
            } else {
                g.job.take()
            };
            if let Some(t) = g.run.take() {
                t.cancel(); // inside the lock: `new_job_if_running` then refuses
            }
            if let Some(t) = stale {
                t.cancel();
            }
            g.held_fp = Some(fp);
            let mut st = PipelineState::new(Status::Held);
            st.last_change_ms = g.state.last_change_ms;
            g.state = st.clone();
            st
        };
        self.deps.events.state(&new_state);
        Ok(())
    }

    /// Target language, model, glossary and context: what a held result depends on.
    fn held_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", self.deps.env.target()).hash(&mut h);
        self.deps.translator.fingerprint().hash(&mut h);
        h.finish()
    }

    /// While held: translates the result again when the model, the target
    /// language or the glossary changed since it was made (AC-039-71). Still held.
    pub fn retranslate_if_held_changed(&self) -> bool {
        if !self.is_held() || self.deps.env.ocr_only() {
            return false; // AC-040-41: no translation to redo
        }
        let now = self.held_fingerprint();
        if self.lock().held_fp == Some(now) {
            return false;
        }
        self.retranslate()
    }

    /// "Dịch tiếp": the capture loop goes on with the old comparison point, so an
    /// unchanged frame is not read again (AC-039-80, 81, 85).
    pub fn resume(&self) -> std::result::Result<(), StartError> {
        self.resume_inner(false).map_err(|e| match e {
            ResumeError::NotHeld => StartError {
                reason: "not_held",
                message: "the translation is not held".into(),
            },
            ResumeError::Start(e) => e,
        })
    }

    /// Ends a hold because the region or the display mode changed: the next stable
    /// frame is read again (AC-039-72, 75). `false` when nothing was held.
    pub fn release_hold(&self) -> bool {
        self.resume_inner(true).is_ok()
    }

    fn resume_inner(&self, fresh: bool) -> std::result::Result<(), ResumeError> {
        let starting = self.starting.lock().unwrap_or_else(|p| p.into_inner());
        self.resume_locked(fresh, &starting)
    }

    /// `resume_inner` for a caller that already holds `starting`.
    fn resume_locked(
        &self,
        fresh: bool,
        _starting: &MutexGuard<'_, ()>,
    ) -> std::result::Result<(), ResumeError> {
        if !self.is_held() {
            return Err(ResumeError::NotHeld);
        }
        if self.deps.env.region().is_none() {
            self.stop(PipelineState::with(
                Status::Paused,
                "no_region",
                "the region was removed",
            ));
            return Err(ResumeError::Start(StartError {
                reason: "no_region",
                message: "no valid region".into(),
            }));
        }
        if let Err(e) = self.deps.env.preflight() {
            // AC-039-93: the same refusal route as a start (permission, update gate).
            self.stop(PipelineState::with(Status::Error, e.reason, &e.message));
            return Err(ResumeError::Start(e));
        }
        if fresh {
            let job = {
                let mut g = self.lock();
                g.shown = None;
                g.frames.clear();
                g.job.take()
            };
            if let Some(t) = job {
                t.cancel();
            }
            self.deb().reset();
        } else {
            self.deb().touch(tokio::time::Instant::now());
        }
        self.lock().held_fp = None;
        let token = CancellationToken::new();
        self.lock().run = Some(token.clone());
        self.set_state(PipelineState::new(Status::Watching));
        let me = self.clone();
        tokio::spawn(async move { me.run_loop(token, true).await });
        Ok(())
    }

    /// Announces an OCR result and remembers what is on screen.
    fn emit_ocr(&self, e: &OcrEvent) {
        {
            let mut g = self.lock();
            g.ocr_job = e.job_id;
            if !e.text.is_empty() {
                g.shown = Some(Shown { empty_since: None });
            } else if let Some(s) = g.shown.as_mut()
                && s.empty_since.is_none()
            {
                s.empty_since = Some(tokio::time::Instant::now());
            }
        }
        self.deps.events.ocr(e);
    }

    /// Stops capturing and cancels the current job (AC-002-01).
    pub fn pause(&self) {
        self.stop(PipelineState::new(Status::Paused));
    }

    fn stop(&self, s: PipelineState) {
        let (run, job) = {
            let mut g = self.lock();
            (g.run.take(), g.job.take())
        };
        if let Some(t) = run {
            t.cancel();
        }
        if let Some(t) = job {
            t.cancel();
        }
        self.set_state(s);
    }

    /// Toggle for the `toggle_translate` shortcut.
    pub fn toggle(&self) -> std::result::Result<(), StartError> {
        if self.is_running() || self.is_held() {
            self.pause(); // AC-039-59: ⏸ while held pauses
            Ok(())
        } else {
            self.start()
        }
    }

    /// Translates the last OCR text again, skipping the cache. Blocks already in
    /// the target language stay as they are (AC-036-16).
    pub fn retranslate(&self) -> bool {
        // The target in effect now, not the one of the last run: a target changed
        // while held must give the new language, and the frame memory below is
        // keyed with the new target (AC-039-71).
        let target = self.deps.env.target();
        if self.deps.env.ocr_only() {
            return false; // SPEC-040 AC-040-43: nothing to translate again
        }
        let (last, blocks, fixed, texts, original) = {
            // Read and update `last` under one lock so a loop run cannot slip in
            // between and get overwritten with older text.
            let mut g = self.lock();
            if let Some(l) = g.last.as_mut() {
                l.2 = target;
            }
            (
                g.last.clone(),
                g.last_blocks.clone(),
                g.last_fixed,
                g.last_texts.clone(),
                g.last_original.clone(),
            )
        };
        let Some((text, source, _)) = last else {
            return false;
        };
        if self.is_held() {
            let fp = self.held_fingerprint();
            self.lock().held_fp = Some(fp);
        }
        let per_block = self.deps.env.display() == DisplayMode::Overlay && !blocks.is_empty();
        let (id, cancel) = self.new_job();
        // The UI follows job ids: announce the new job for the same text.
        let ocr_event = OcrEvent {
            job_id: id,
            text: text.clone(),
            source: Some(source),
            target,
            ms: 0,
            blocks: if per_block {
                blocks.clone()
            } else {
                Vec::new()
            },
            ocr_only: false,
            original: original.clone(),
        };
        self.emit_ocr(&ocr_event);
        // SPEC-037 AC-037-78: forget the old result of this frame; the new one
        // is kept when the run finishes.
        let last_frame = self.lock().last_frame.clone();
        let last_state = LastState {
            last: (text.clone(), source, target),
            fixed,
            texts: texts.clone(),
            blocks: blocks.clone(),
            original,
        };
        let record = last_frame.and_then(|sig| {
            let region = self.deps.env.region()?;
            let fp = self.fingerprint(&region);
            let mut g = self.lock();
            g.frames.sync(fp);
            g.frames.remove(&sig);
            drop(g);
            Some(Recording {
                sig,
                fp,
                ocr: ocr_event.clone(),
                last: last_state,
            })
        });
        let texts = if per_block {
            blocks.into_iter().map(|b| b.text).collect()
        } else if texts.is_empty() {
            vec![text.clone()]
        } else {
            texts
        };
        let me = self.clone();
        tokio::spawn(async move {
            let plan = PlanJob {
                id,
                text,
                texts,
                per_block,
                fixed,
                target,
                forget: true,
                record,
            };
            me.translate_plan(plan, cancel).await
        });
        true
    }

    /// `translate.source` changed while running or held: the preflight runs again and
    /// the loop pauses with its reason when refused (SPEC-003 AC-003-19).
    pub fn source_changed(&self) -> std::result::Result<(), StartError> {
        let _starting = self.starting.lock().unwrap_or_else(|p| p.into_inner());
        if !self.is_running() && !self.is_held() {
            return Ok(());
        }
        if let Err(e) = self.deps.env.preflight() {
            self.stop(PipelineState::with(Status::Paused, e.reason, &e.message));
            return Err(e);
        }
        Ok(())
    }

    /// `translate.ocr_only` was switched while a loop may be running (SPEC-040).
    /// On: the running translation is dropped and the result on screen turns into
    /// the original text (AC-040-06). Off: the original on screen is translated
    /// once, or the pipeline pauses when translating is not possible (AC-040-07).
    /// A frozen result is released and the loop goes on in the new mode (AC-040-42).
    pub fn ocr_only_changed(&self) -> std::result::Result<(), StartError> {
        // Same order as `start` / `hold`: starting → order → inner.
        let starting = self.starting.lock().unwrap_or_else(|p| p.into_inner());
        if self.is_held() {
            if !self.deps.env.ocr_only()
                && let Err(e) = self.deps.env.preflight()
            {
                // AC-040-07: translating is not possible: paused with the reason.
                self.stop(PipelineState::with(Status::Paused, e.reason, &e.message));
                return Err(e);
            }
            let _ = self.resume_locked(true, &starting);
            return Ok(());
        }
        if !self.is_running() {
            return Ok(());
        }
        if self.deps.env.ocr_only() {
            if self.lock().state.status == Status::Ocr {
                // The job is still reading: it looks at the mode again when OCR ends.
                return Ok(());
            }
            let shown = self.can_hold().then(|| self.lock().last.clone()).flatten();
            let original = self.lock().last_original.clone();
            let Some((text, source, target)) = shown else {
                self.cancel_job();
                return Ok(());
            };
            let (id, _job) = self.new_job(); // cancels job N: no more chunk / done
            {
                let mut g = self.lock();
                g.last_frame = None;
                g.last_texts = vec![text.clone()];
            }
            self.emit_ocr(&OcrEvent {
                job_id: id,
                text,
                source: Some(source),
                target,
                ms: 0,
                blocks: Vec::new(),
                ocr_only: true,
                original,
            });
            self.back_to_watching(id);
            return Ok(());
        }
        if let Err(e) = self.deps.env.preflight() {
            self.stop(PipelineState::with(Status::Paused, e.reason, &e.message));
            return Err(e);
        }
        if self.can_hold() {
            // The target may have changed while only the original was shown.
            let target = self.deps.env.target();
            if let Some(l) = self.lock().last.as_mut() {
                l.2 = target;
            }
            self.retranslate();
        }
        Ok(())
    }

    /// Cancels the running OCR / translation job (the loop keeps running).
    fn cancel_job(&self) {
        let job = self.lock().job.take();
        if let Some(t) = job {
            t.cancel();
            if self.is_running() {
                self.set_state(PipelineState::new(Status::Watching));
            }
        }
    }

    /// Like `new_job`, but only while the loop `run` is still the live one: a freeze
    /// or pause that cancelled it meanwhile creates no job (AC-039-32).
    fn new_job_if_running(&self, run: &CancellationToken) -> Option<(u64, CancellationToken)> {
        let mut g = self.lock();
        if run.is_cancelled() {
            return None;
        }
        if let Some(old) = g.job.take() {
            old.cancel();
        }
        g.next_job += 1;
        let t = CancellationToken::new();
        g.job = Some(t.clone());
        Some((g.next_job, t))
    }

    fn new_job(&self) -> (u64, CancellationToken) {
        let mut g = self.lock();
        if let Some(old) = g.job.take() {
            old.cancel(); // AC-002-07
        }
        g.next_job += 1;
        let t = CancellationToken::new();
        g.job = Some(t.clone());
        (g.next_job, t)
    }

    /// Hash of everything a cached frame result depends on besides the pixels
    /// (SPEC-037 §6.3): region (screen and scale included), languages, display
    /// mode, sensitivity, OCR engine, and the model / glossary / context.
    fn fingerprint(&self, region: &PhysicalRegion) -> u64 {
        use std::hash::{Hash, Hasher};
        let env = &self.deps.env;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            region.x,
            region.y,
            region.width,
            region.height,
            &region.monitor_id,
            region.scale_factor.to_bits(),
        )
            .hash(&mut h);
        format!(
            "{:?}|{:?}|{:?}|{:?}",
            env.source(),
            env.target(),
            env.display(),
            env.realtime().sensitivity
        )
        .hash(&mut h);
        env.ocr_engine().hash(&mut h);
        self.deps.translator.fingerprint().hash(&mut h);
        h.finish()
    }

    /// A setting, the region, the model or the context changed: empties the frame
    /// memory early (SPEC-037 AC-037-77). The fingerprint is also checked when
    /// a frame is looked up, so this only frees memory sooner.
    pub fn params_changed(&self) {
        if self.lock().frames.is_empty() {
            return;
        }
        let Some(region) = self.deps.env.region() else {
            self.lock().frames.clear();
            return;
        };
        let fp = self.fingerprint(&region);
        self.lock().frames.sync(fp);
    }

    /// The context text changed (SPEC-038 saves it through `ContextService`):
    /// forget the remembered frames, then translate the one on screen again,
    /// which stores its new result (SPEC-037 AC-037-77, AC-037-78).
    pub fn retranslate_after_params_change(&self) -> bool {
        self.params_changed();
        self.retranslate()
    }

    /// Empties the frame memory ("Xoá bộ nhớ dịch", SPEC-037 AC-037-57).
    pub fn clear_frame_memory(&self) {
        let mut g = self.lock();
        g.frames.clear();
        g.last_frame = None;
    }

    /// Plays a remembered result again for job `id`: same events as the first
    /// run, no OCR and no model (SPEC-037 §6.3).
    fn replay(&self, id: u64, e: FrameEntry) {
        let t0 = std::time::Instant::now();
        {
            let mut g = self.lock();
            if let Some(l) = e.last {
                g.last = Some(l.last);
                g.last_fixed = l.fixed;
                g.last_texts = l.texts;
                g.last_blocks = l.blocks;
                g.last_original = l.original;
                g.last_frame = Some(e.sig.clone());
            }
        }
        let frame_text = e.finish.as_ref().map(|f| f.0.clone());
        for (source, translation) in e.remember {
            if let Some(frame) = &frame_text {
                self.remember(frame, source, translation);
            }
        }
        let mut done = None;
        for ev in e.events {
            match ev {
                Recorded::Ocr(mut o) => {
                    o.job_id = id;
                    o.ms = 0;
                    self.emit_ocr(&o);
                }
                Recorded::Block { index, text, kept } => {
                    self.deps.events.block_done(id, index, &text, kept);
                }
                Recorded::Done(mut d) => {
                    d.job_id = id;
                    d.cached = true;
                    d.ms = t0.elapsed().as_millis() as u64;
                    self.deps.events.done(&d);
                    done = Some(d);
                }
            }
        }
        if let (Some((text, source, target)), Some(d)) = (e.finish, done) {
            let job = Job {
                id,
                text: text.clone(),
                source,
                target,
                previous: self.previous_for(&text, &text),
            };
            self.deps.events.finished(&job, &d);
        }
        self.back_to_watching(id);
    }

    async fn run_loop(self, token: CancellationToken, mut capture_now: bool) {
        let mut region = self.deps.env.region();
        let mut failures = 0u32;
        let mut last_log: Option<tokio::time::Instant> = None;
        loop {
            let rt = self.deps.env.realtime();
            let now = tokio::time::Instant::now();
            let thr = threshold(rt.sensitivity);
            let deb_ms = Duration::from_millis(rt.debounce_ms as u64);
            let wait = {
                let deb = self.deb();
                next_wait(
                    self.deps.env.effective_fps(),
                    deb.is_idle(now),
                    deb.confirm_at(deb_ms, thr)
                        .map(|t| t.saturating_duration_since(now)),
                )
            };
            // Sleep in slices of the active period so a region change wakes an
            // idle loop within `P` (AC-021-10).
            let slice =
                Duration::from_millis(1000 / self.deps.env.effective_fps().clamp(1, 10) as u64);
            let mut left = if std::mem::take(&mut capture_now) {
                Duration::ZERO // "Dịch tiếp": the first capture comes at once (AC-039-80)
            } else {
                wait
            };
            while !left.is_zero() {
                let step = left.min(slice);
                tokio::select! {
                    _ = token.cancelled() => return,
                    _ = tokio::time::sleep(step) => {}
                }
                left -= step;
                if self.deps.env.region() != region {
                    break;
                }
            }
            if self.deps.env.selecting() || self.deps.env.popup_overlap() {
                continue; // AC-001-35: wait out the selector, keep the hash (AC-001-36)
            }
            let current = self.deps.env.region();
            let Some(r) = current.clone() else {
                // AC-002-10: region removed → pause.
                self.stop(PipelineState::with(
                    Status::Paused,
                    "no_region",
                    "the region was removed",
                ));
                return;
            };
            if current != region {
                region = current;
                // AC-001-37: drop the unfinished OCR / translation of the old
                // region and forget the hash, so the first stable frame of the
                // new one is read exactly once. The old translation stays on
                // screen until the new one replaces it.
                self.deb().reset();
                self.cancel_job();
                self.lock().frames.clear();
            }
            let cap = self.deps.capturer.clone();
            let job_region = r.clone();
            let frame = blocking(self.deps.blocking, move || {
                cap.capture(&r).map(|f| {
                    let h = dhash(&f);
                    (f, h)
                })
            })
            .await
            .and_then(|r| r);
            if token.is_cancelled() {
                return;
            }
            if self.deps.env.selecting() || self.deps.env.popup_overlap() {
                continue; // the overlay opened while capturing: discard the frame
            }
            let (frame, hash) = match frame {
                Ok(f) => {
                    failures = 0;
                    f
                }
                Err(e) => {
                    failures += 1;
                    let now = tokio::time::Instant::now();
                    if last_log.is_none_or(|t| now.duration_since(t) >= LOG_EVERY) {
                        last_log = Some(now);
                        eprintln!("[pipeline] capture failed: {e}");
                    }
                    if failures >= MAX_CAPTURE_FAILURES {
                        self.stop(PipelineState::with(
                            Status::Error,
                            "capture_failed",
                            &format!("capture failed: {e}"),
                        ));
                        return;
                    }
                    continue;
                }
            };
            let feed = self
                .deb()
                .feed(hash, tokio::time::Instant::now(), thr, deb_ms);
            if feed {
                // SPEC-037: a stable frame seen recently is answered from memory.
                let Ok((frame, thumb)) = blocking(self.deps.blocking, move || {
                    let t = thumb(&frame);
                    (frame, t)
                })
                .await
                else {
                    continue;
                };
                if token.is_cancelled() {
                    return; // held / paused while the thumbnail was made (AC-039-32)
                }
                let sig = FrameSig { hash, thumb };
                let fp = self.fingerprint(&job_region);
                let Some((id, cancel)) = self.new_job_if_running(&token) else {
                    return; // held / paused meanwhile
                };
                // AC-040-16 / 17: reading text only never touches the frame memory.
                let ocr_only = self.deps.env.ocr_only();
                let hit = if ocr_only {
                    None
                } else {
                    self.lock().frames.lookup(&sig, fp, thr)
                };
                if let Some(entry) = hit {
                    self.replay(id, entry);
                    continue;
                }
                let me = self.clone();
                tokio::spawn(
                    async move { me.ocr_job(id, frame, job_region, cancel, (sig, fp)).await },
                );
            }
        }
    }

    async fn ocr_job(
        self,
        id: u64,
        frame: Frame,
        region: PhysicalRegion,
        cancel: CancellationToken,
        frame_key: (FrameSig, u64),
    ) {
        self.set_job_state(
            PipelineState {
                last_change_ms: Some(epoch_ms()),
                ..PipelineState::new(Status::Ocr)
            },
            &cancel,
        );
        let t0 = tokio::time::Instant::now();
        let fixed = self.deps.env.source().lang();
        let reader = self.deps.reader.clone();
        let (frame_w, frame_h) = (frame.width, frame.height);
        let out = blocking(self.deps.blocking, move || reader.read(&frame, fixed))
            .await
            .unwrap_or_else(|e| Err(crate::error::CoreError::Ocr(e)));
        if cancel.is_cancelled() {
            return; // AC-002-07: result of a superseded frame is dropped.
        }
        let target = self.deps.env.target();
        let out = match out {
            Ok(o) => o,
            Err(e) => {
                // AC-003-11: drop this frame, report `error` once and keep
                // watching the next frames.
                let msg = e.to_string();
                let first = {
                    let mut g = self.lock();
                    let first = g.ocr_error.as_deref() != Some(msg.as_str());
                    g.ocr_error = Some(msg.clone());
                    first && g.run.is_some()
                };
                if first {
                    self.set_state(PipelineState::with(Status::Error, "ocr_failed", &msg));
                }
                return;
            }
        };
        self.lock().ocr_error = None;
        let text = out.text.trim().to_string();
        let source = fixed
            .or(out.lang)
            .or_else(|| crate::ocr::detect_lang(&text));
        let ocr_only = self.deps.env.ocr_only();
        // Blocks are kept in "read text only" too when the saved mode is the overlay,
        // so turning the mode off translates block by block (not announced meanwhile).
        let want_blocks = if ocr_only {
            self.deps.env.saved_display()
        } else {
            self.deps.env.display()
        } == DisplayMode::Overlay;
        let all_blocks: Vec<OverlayBlock> = if want_blocks && !text.is_empty() {
            out.blocks
                .iter()
                .filter(|b| !b.text.trim().is_empty())
                .map(|b| OverlayBlock {
                    text: b.text.clone(),
                    rect: map_block(&b.bbox, frame_w, frame_h, &region),
                })
                .collect()
        } else {
            Vec::new()
        };
        let blocks: Vec<OverlayBlock> = if ocr_only {
            Vec::new()
        } else {
            all_blocks.clone()
        };
        let ocr_event = OcrEvent {
            job_id: id,
            text: text.clone(),
            source,
            target,
            ms: t0.elapsed().as_millis() as u64,
            blocks: blocks.clone(),
            ocr_only,
            original: Some(out.original.trim().to_string()).filter(|o| !o.is_empty() && *o != text),
        };
        self.emit_ocr(&ocr_event);
        let (sig, fp) = frame_key;
        if ocr_only {
            // SPEC-040: stop after OCR. No translation, frame memory, translation
            // memory or history; the text stays for "Dịch tiếp" and for turning the
            // mode off (AC-040-07).
            if !text.is_empty() {
                let source = source.unwrap_or(Lang::En);
                let mut g = self.lock();
                g.last = Some((text.clone(), source, target));
                g.last_fixed = fixed;
                g.last_texts = vec![text];
                g.last_blocks = all_blocks;
                g.last_original = ocr_event.original.clone();
                g.last_frame = None;
            }
            self.back_to_watching(id);
            return;
        }
        if text.is_empty() {
            // A frame without text is remembered too (SPEC-037 AC-037-80).
            self.lock().frames.insert(FrameEntry {
                sig,
                fp,
                events: vec![Recorded::Ocr(ocr_event)],
                finish: None,
                last: None,
                remember: Vec::new(),
            });
            self.back_to_watching(id);
            return;
        }
        let source = source.unwrap_or(Lang::En);
        let per_block = !blocks.is_empty();
        let texts: Vec<String> = if per_block {
            blocks.iter().map(|b| b.text.clone()).collect()
        } else {
            let t: Vec<String> = out
                .blocks
                .iter()
                .map(|b| b.text.clone())
                .filter(|t| !t.trim().is_empty())
                .collect();
            if t.is_empty() { vec![text.clone()] } else { t }
        };
        let last_state = LastState {
            last: (text.clone(), source, target),
            fixed,
            texts: texts.clone(),
            blocks: blocks.clone(),
            original: ocr_event.original.clone(),
        };
        {
            let mut g = self.lock();
            g.last = Some((text.clone(), source, target));
            g.last_fixed = fixed;
            g.last_texts = texts.clone();
            g.last_blocks = blocks;
            g.last_original = ocr_event.original.clone();
            g.last_frame = Some(sig.clone());
        }
        let plan = PlanJob {
            id,
            text,
            texts,
            per_block,
            fixed,
            target,
            forget: false,
            record: Some(Recording {
                sig,
                fp,
                ocr: ocr_event,
                last: last_state,
            }),
        };
        self.translate_plan(plan, cancel).await;
    }

    /// Up to `context_sentences` previous (source, translation) pairs, never from
    /// the same frame (`frame`) nor for the same part (`part`): a re-translate must
    /// not see its own old translation.
    fn previous_for(&self, frame: &str, part: &str) -> Vec<(String, String)> {
        let n = self.deps.env.realtime().context_sentences as usize;
        let g = self.lock();
        let h: Vec<(String, String)> = g
            .history
            .iter()
            .filter(|p| p.frame != frame && p.source != part)
            .map(|p| (p.source.clone(), p.translation.clone()))
            .collect();
        h[h.len().saturating_sub(n)..].to_vec()
    }

    /// Keeps a (source, translation) pair of frame `frame` as context for the next lines.
    fn remember(&self, frame: &str, source: String, translation: String) {
        let mut g = self.lock();
        g.history.push(HistoryPair {
            frame: frame.to_string(),
            source,
            translation,
        });
        let len = g.history.len();
        if len > 3 {
            g.history.drain(..len - 3);
        }
    }

    /// Reports a translation error; `true` when the pipeline was stopped (AC-004-03).
    fn translate_failed(&self, id: u64, e: crate::error::CoreError) -> bool {
        let msg = e.to_string();
        self.deps.events.job_error(id, &msg);
        if self.is_held() {
            // AC-039-77: a failed re-translate while held shows the error block
            // and stays held; nothing retries by itself.
            return false;
        }
        if matches!(e, crate::error::CoreError::SandboxUnavailable(_)) {
            // SPEC-027 AC-027-14: nothing runs; the UI offers "Xem chi tiết".
            self.stop(PipelineState::with(
                Status::Error,
                "sandbox_unavailable",
                &msg,
            ));
            return true;
        }
        if msg.contains(crate::translate::llama::CRASH_MESSAGE) {
            self.stop(PipelineState::with(
                Status::Error,
                "translator_crashed",
                &msg,
            ));
            return true;
        }
        false
    }

    /// Decides per block what to translate (SPEC-036) and runs the model on the
    /// parts that need it. Overlay mode: one job per block (AC-007-12), each
    /// announced on `block_done`. Panel mode: all blocks to translate between two
    /// kept blocks form one part (one model call); blocks without letters join a
    /// neighbouring part. Ends with one combined `done`.
    async fn translate_plan(self, p: PlanJob, cancel: CancellationToken) {
        let PlanJob {
            id,
            text,
            texts,
            per_block,
            fixed,
            target,
            forget,
            record,
        } = p;
        self.set_job_state(PipelineState::new(Status::Translating), &cancel);
        let planned = plan_blocks(&texts, fixed, target);
        let mut parts = build_parts(&planned, per_block);
        let kept_blocks = parts.iter().filter(|p| p.source.is_none()).count();
        // One part covering the whole text: send the OCR text itself (AC-036-05).
        if !per_block && parts.len() == 1 && parts[0].source.is_some() {
            parts[0].text = text.clone();
        }
        let mut outs: Vec<String> = Vec::with_capacity(parts.len());
        let mut segments: Vec<KeptSegment> = Vec::with_capacity(parts.len());
        let mut pairs: Vec<(String, String)> = Vec::new();
        let (mut ms, mut cached, mut suspicious) = (0u64, true, false);
        let mut notes: Vec<Option<String>> = Vec::new();
        let mut first_source: Option<Lang> = None;
        // Block events of this run, for the frame memory (SPEC-037).
        let mut block_events: Vec<Recorded> = Vec::new();
        for part in parts {
            if cancel.is_cancelled() {
                return;
            }
            let Some(source) = part.source else {
                if per_block {
                    self.deps
                        .events
                        .block_done(id, part.first, &part.text, true);
                    block_events.push(Recorded::Block {
                        index: part.first,
                        text: part.text.clone(),
                        kept: true,
                    });
                }
                outs.push(part.text.clone());
                segments.push(KeptSegment {
                    text: part.text,
                    kept: true,
                });
                continue;
            };
            if forget {
                self.deps.translator.forget(&part.text, target);
            }
            let job = Job {
                id,
                text: part.text.clone(),
                source,
                target,
                previous: self.previous_for(&text, &part.text),
            };
            let sink = BlockChunks {
                events: self.deps.events.as_ref(),
                prefix: outs.join("\n"),
                index: part.first,
                per_block,
            };
            let r = self.deps.translator.run(&job, &cancel, &sink).await;
            if cancel.is_cancelled() {
                return;
            }
            match r {
                Ok(Some(done)) => {
                    if per_block {
                        self.deps
                            .events
                            .block_done(id, part.first, &done.text, false);
                        block_events.push(Recorded::Block {
                            index: part.first,
                            text: done.text.clone(),
                            kept: false,
                        });
                    }
                    ms += done.ms;
                    cached &= done.cached;
                    suspicious |= done.suspicious;
                    notes.push(done.note);
                    pairs.push((part.text, done.text.clone()));
                    segments.push(KeptSegment {
                        text: done.text.clone(),
                        kept: false,
                    });
                    outs.push(done.text);
                    first_source.get_or_insert(source);
                }
                Ok(None) => return,
                Err(e) => {
                    if !self.translate_failed(id, e) {
                        self.back_to_watching(id);
                    }
                    return;
                }
            }
        }
        if cancel.is_cancelled() {
            return;
        }
        let all_kept = notes.is_empty();
        let reason = if planned
            .iter()
            .any(|b| b.action == Action::Keep(KeepReason::SameAsTarget))
        {
            Some(KeepReason::SameAsTarget)
        } else if kept_blocks > 0 {
            Some(KeepReason::NoLetters)
        } else {
            None
        };
        // "already Vietnamese": every block was already in the target language, or
        // the engine's own safety net said so for every translated part.
        let note = if all_kept && reason == Some(KeepReason::SameAsTarget) {
            Some(already_note(target).to_string())
        } else if kept_blocks == 0 && !notes.is_empty() && notes.iter().all(Option::is_some) {
            notes.into_iter().flatten().next()
        } else {
            None
        };
        let kept = if kept_blocks == 0 {
            KeptInfo::default()
        } else {
            KeptInfo {
                all: all_kept,
                count: kept_blocks as u32,
                reason,
                lang: target,
                segments,
            }
        };
        let done = Done {
            job_id: id,
            text: outs.join("\n"),
            ms,
            cached: !all_kept && cached,
            suspicious,
            note,
            kept,
        };
        let valid = !all_kept && done.note.is_none() && !suspicious;
        // What the frame memory keeps if this run turns out valid (SPEC-037).
        let mut remembered: Vec<(String, String)> = Vec::new();
        if valid {
            // AC-036-13: only translated parts become context for the next frame.
            if kept_blocks == 0 {
                self.remember(&text, text.clone(), done.text.clone());
                remembered.push((text.clone(), done.text.clone()));
            } else {
                for (s, t) in pairs {
                    self.remember(&text, s.clone(), t.clone());
                    remembered.push((s, t));
                }
            }
        }
        self.deps.events.done(&done);
        if let (Some(rec), false) = (record, suspicious) {
            let mut events = Vec::with_capacity(block_events.len() + 2);
            events.push(Recorded::Ocr(rec.ocr));
            events.extend(block_events);
            events.push(Recorded::Done(done.clone()));
            self.lock().frames.insert(FrameEntry {
                sig: rec.sig,
                fp: rec.fp,
                events,
                finish: valid.then(|| (text.clone(), first_source.unwrap_or(Lang::En), target)),
                last: Some(rec.last),
                remember: remembered,
            });
        }
        if valid {
            let job = Job {
                id,
                text: text.clone(),
                source: first_source.unwrap_or(Lang::En),
                target,
                previous: self.previous_for(&text, &text),
            };
            self.deps.events.finished(&job, &done);
        }
        self.back_to_watching(id);
    }

    fn back_to_watching(&self, id: u64) {
        let current = {
            let g = self.lock();
            g.run.is_some() && g.next_job == id
        };
        if current {
            self.set_state(PipelineState::new(Status::Watching));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::diff::fixtures::subtitle;
    use super::*;
    use crate::settings::model::Sensitivity;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

    fn region(x: i32) -> PhysicalRegion {
        PhysicalRegion {
            x,
            y: 0,
            width: 1200,
            height: 150,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: 1.0,
        }
    }

    /// Frames come from a script: `seed` per call (changes with `set_seed`).
    struct FakeCapturer {
        seed: Mutex<u64>,
        calls: AtomicUsize,
        fail: Mutex<bool>,
        /// When each capture happened (paused tokio clock).
        times: Mutex<Vec<tokio::time::Instant>>,
    }
    impl Capturer for FakeCapturer {
        fn capture(&self, _r: &PhysicalRegion) -> std::result::Result<Frame, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.times.lock().unwrap().push(tokio::time::Instant::now());
            if *self.fail.lock().unwrap() {
                return Err("display gone".into());
            }
            Ok(subtitle(*self.seed.lock().unwrap(), None, None))
        }
    }

    struct FakeReader {
        fail: Mutex<bool>,
        calls: AtomicUsize,
        text: Mutex<String>,
        blocks: Mutex<Vec<crate::ocr::TextBlock>>,
        delay: Duration,
    }
    impl Reader for FakeReader {
        fn read(&self, _f: &Frame, _s: Option<Lang>) -> Result<OcrOutput> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            if *self.fail.lock().unwrap() {
                return Err(crate::error::CoreError::Ocr("Vision failed".into()));
            }
            let text = self.text.lock().unwrap().clone();
            Ok(OcrOutput {
                // A `|` in the fake text stands for a line break of the original.
                original: text.replace('|', "\n"),
                text,
                blocks: self.blocks.lock().unwrap().clone(),
                lang: Some(Lang::Ja),
                engine: "fake".into(),
                confidence: 0.9,
            })
        }
    }

    struct FakeTranslator {
        warmed: Arc<AtomicUsize>,
        started: AtomicUsize,
        delay: Duration,
        forgot: Mutex<Vec<String>>,
        note: Mutex<Option<String>>,
        /// Every job the model was asked to run (SPEC-036).
        jobs: Mutex<Vec<Job>>,
        /// What `fingerprint` answers (model / glossary / context, SPEC-039).
        fp: std::sync::atomic::AtomicU64,
        /// Makes the next runs fail with this message.
        fail: Mutex<Option<String>>,
    }
    impl TranslateStep for FakeTranslator {
        fn run<'a>(
            &'a self,
            job: &'a Job,
            cancel: &'a CancellationToken,
            sink: &'a dyn ChunkSink,
        ) -> BoxFuture<'a, Result<Option<Done>>> {
            Box::pin(async move {
                self.started.fetch_add(1, Ordering::SeqCst);
                self.jobs.lock().unwrap().push(job.clone());
                sink.chunk(job.id, "…");
                tokio::select! {
                    _ = cancel.cancelled() => return Ok(None),
                    _ = tokio::time::sleep(self.delay) => {}
                }
                if let Some(m) = self.fail.lock().unwrap().clone() {
                    return Err(crate::error::CoreError::Translate(m));
                }
                Ok(Some(Done {
                    job_id: job.id,
                    text: format!("vi:{}", job.text),
                    ms: 1,
                    cached: false,
                    suspicious: false,
                    note: self.note.lock().unwrap().clone(),
                    kept: KeptInfo::default(),
                }))
            })
        }
        fn forget(&self, text: &str, _target: Lang) {
            self.forgot.lock().unwrap().push(text.into());
        }
        fn fingerprint(&self) -> u64 {
            self.fp.load(Ordering::SeqCst)
        }
        fn warm_up(&self) -> BoxFuture<'static, ()> {
            let n = self.warmed.clone();
            Box::pin(async move {
                n.fetch_add(1, Ordering::SeqCst);
            })
        }
    }

    struct FakeEnv {
        saver: Mutex<bool>,
        warm_ok: Mutex<bool>,
        rt: Mutex<RealtimeSettings>,
        region: Mutex<Option<PhysicalRegion>>,
        preflight: Mutex<std::result::Result<(), StartError>>,
        display: Mutex<DisplayMode>,
        selecting: Mutex<bool>,
        source: Mutex<SourceLang>,
        target: Mutex<Lang>,
        ocr_only: AtomicBool,
    }
    impl Env for FakeEnv {
        fn realtime(&self) -> RealtimeSettings {
            self.rt.lock().unwrap().clone()
        }
        fn effective_fps(&self) -> u32 {
            let fps = self.realtime().capture_fps;
            if *self.saver.lock().unwrap() {
                fps.min(2)
            } else {
                fps
            }
        }
        fn warm_up_allowed(&self) -> bool {
            *self.warm_ok.lock().unwrap()
        }
        fn source(&self) -> SourceLang {
            *self.source.lock().unwrap()
        }
        fn target(&self) -> Lang {
            *self.target.lock().unwrap()
        }
        fn region(&self) -> Option<PhysicalRegion> {
            self.region.lock().unwrap().clone()
        }
        fn preflight(&self) -> std::result::Result<(), StartError> {
            self.preflight.lock().unwrap().clone()
        }
        fn display(&self) -> DisplayMode {
            *self.display.lock().unwrap()
        }
        fn selecting(&self) -> bool {
            *self.selecting.lock().unwrap()
        }
        fn ocr_only(&self) -> bool {
            self.ocr_only.load(Ordering::SeqCst)
        }
    }

    #[derive(Default)]
    struct Rec {
        states: Mutex<Vec<PipelineState>>,
        ocr: Mutex<Vec<OcrEvent>>,
        done: Mutex<Vec<Done>>,
        done_at: Mutex<Vec<tokio::time::Instant>>,
        finished: Mutex<Vec<(String, String)>>,
        chunks: AtomicU32,
        errors: AtomicU32,
        blocks: Mutex<Vec<(u64, usize, String)>>,
        block_kept: Mutex<Vec<(usize, bool)>>,
        block_chunks: Mutex<Vec<(u64, usize, String)>>,
        last_chunk: Mutex<String>,
    }
    impl Events for Rec {
        fn state(&self, s: &PipelineState) {
            self.states.lock().unwrap().push(s.clone());
        }
        fn ocr(&self, e: &OcrEvent) {
            self.ocr.lock().unwrap().push(e.clone());
        }
        fn chunk(&self, _id: u64, t: &str) {
            self.chunks.fetch_add(1, Ordering::SeqCst);
            *self.last_chunk.lock().unwrap() = t.into();
        }
        fn block_chunk(&self, id: u64, index: usize, text: &str) {
            self.block_chunks
                .lock()
                .unwrap()
                .push((id, index, text.into()));
        }
        fn block_done(&self, id: u64, index: usize, text: &str, kept: bool) {
            self.blocks.lock().unwrap().push((id, index, text.into()));
            self.block_kept.lock().unwrap().push((index, kept));
        }
        fn done(&self, d: &Done) {
            self.done.lock().unwrap().push(d.clone());
            self.done_at
                .lock()
                .unwrap()
                .push(tokio::time::Instant::now());
        }
        fn job_error(&self, _id: u64, _m: &str) {
            self.errors.fetch_add(1, Ordering::SeqCst);
        }
        fn finished(&self, job: &Job, d: &Done) {
            self.finished
                .lock()
                .unwrap()
                .push((job.text.clone(), d.text.clone()));
        }
    }

    struct T {
        p: Pipeline,
        cap: Arc<FakeCapturer>,
        reader: Arc<FakeReader>,
        tr: Arc<FakeTranslator>,
        env: Arc<FakeEnv>,
        rec: Arc<Rec>,
    }

    fn setup(fps: u32, translate_delay: Duration) -> T {
        setup_env(fps, translate_delay, |e| e)
    }

    /// `wrap` swaps the `Env` the pipeline reads (the fake one stays in `T.env`).
    fn setup_env(
        fps: u32,
        translate_delay: Duration,
        wrap: impl FnOnce(Arc<FakeEnv>) -> Arc<dyn Env>,
    ) -> T {
        setup_full(fps, translate_delay, wrap, |c| c)
    }

    /// Like `setup_env`, and `wrap_cap` swaps the `Capturer` the pipeline uses.
    fn setup_full(
        fps: u32,
        translate_delay: Duration,
        wrap: impl FnOnce(Arc<FakeEnv>) -> Arc<dyn Env>,
        wrap_cap: impl FnOnce(Arc<dyn Capturer>) -> Arc<dyn Capturer>,
    ) -> T {
        let cap = Arc::new(FakeCapturer {
            seed: Mutex::new(1),
            calls: AtomicUsize::new(0),
            fail: Mutex::new(false),
            times: Mutex::new(Vec::new()),
        });
        let reader = Arc::new(FakeReader {
            fail: Mutex::new(false),
            calls: AtomicUsize::new(0),
            text: Mutex::new("こんにちは".into()),
            blocks: Mutex::new(vec![]),
            delay: Duration::ZERO,
        });
        let tr = Arc::new(FakeTranslator {
            warmed: Arc::new(AtomicUsize::new(0)),
            started: AtomicUsize::new(0),
            delay: translate_delay,
            forgot: Mutex::new(vec![]),
            note: Mutex::new(None),
            jobs: Mutex::new(vec![]),
            fp: std::sync::atomic::AtomicU64::new(0),
            fail: Mutex::new(None),
        });
        let env = Arc::new(FakeEnv {
            saver: Mutex::new(false),
            warm_ok: Mutex::new(true),
            rt: Mutex::new(RealtimeSettings {
                debounce_ms: 300,
                capture_fps: fps,
                sensitivity: Sensitivity::Medium,
                keep_result_ms: 1500,
                context_sentences: 1,
            }),
            region: Mutex::new(Some(region(0))),
            preflight: Mutex::new(Ok(())),
            display: Mutex::new(DisplayMode::Panel),
            selecting: Mutex::new(false),
            source: Mutex::new(SourceLang::Auto),
            target: Mutex::new(Lang::Vi),
            ocr_only: AtomicBool::new(false),
        });
        let rec = Arc::new(Rec::default());
        let p = Pipeline::new(Deps {
            blocking: Blocking::Inline,
            capturer: wrap_cap(cap.clone()),
            reader: reader.clone(),
            translator: tr.clone(),
            env: wrap(env.clone()),
            events: rec.clone(),
        });
        T {
            p,
            cap,
            reader,
            tr,
            env,
            rec,
        }
    }

    /// Advances paused tokio time in small steps so spawned tasks and
    /// `spawn_blocking` calls get to run.
    async fn advance(ms: u64) {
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

    #[tokio::test(start_paused = true)]
    async fn ac_002_01_start_then_toggle_pauses() {
        let t = setup(3, Duration::ZERO);
        t.p.start().unwrap();
        assert_eq!(t.p.state().status, Status::Watching);
        advance(1000).await;
        t.p.toggle().unwrap();
        assert_eq!(t.p.state().status, Status::Paused);
        let n = t.cap.calls.load(Ordering::SeqCst);
        advance(1000).await;
        assert_eq!(
            t.cap.calls.load(Ordering::SeqCst),
            n,
            "no capture after pause"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_02_refuses_without_region_or_preconditions() {
        let t = setup(3, Duration::ZERO);
        *t.env.region.lock().unwrap() = None;
        assert_eq!(t.p.start().unwrap_err().reason, "no_region");
        *t.env.region.lock().unwrap() = Some(region(0));
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "missing_translate_model",
            message: "Chưa có model dịch".into(),
        });
        assert_eq!(t.p.start().unwrap_err().reason, "missing_translate_model");
        assert!(!t.p.is_running());
        assert_eq!(
            t.p.state().reason.as_deref(),
            Some("missing_translate_model")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_03_capture_rate_follows_fps_live() {
        let t = setup(3, Duration::ZERO);
        t.p.start().unwrap();
        advance(3000).await;
        let n = t.cap.calls.load(Ordering::SeqCst);
        assert!((8..=10).contains(&n), "3 fps × 3 s = {n}");
        t.env.rt.lock().unwrap().capture_fps = 5;
        advance(3000).await;
        let m = t.cap.calls.load(Ordering::SeqCst) - n;
        assert!((14..=16).contains(&m), "5 fps × 3 s = {m}");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_08_static_content_is_read_once() {
        let t = setup(3, Duration::ZERO);
        t.p.start().unwrap();
        advance(10_000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 1);
        assert_eq!(t.rec.done.lock().unwrap().len(), 1);
        assert_eq!(t.rec.done.lock().unwrap()[0].text, "vi:こんにちは");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_009_02_only_valid_translations_reach_the_history_hook() {
        let t = setup(5, Duration::ZERO);
        *t.tr.note.lock().unwrap() = Some("already Vietnamese".into());
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.rec.done.lock().unwrap().len(), 1);
        assert!(t.rec.finished.lock().unwrap().is_empty(), "note: not kept");
        *t.tr.note.lock().unwrap() = None;
        *t.reader.text.lock().unwrap() = "さようなら".into();
        *t.cap.seed.lock().unwrap() = 2;
        advance(1500).await;
        settle().await;
        assert_eq!(
            *t.rec.finished.lock().unwrap(),
            [("さようなら".to_string(), "vi:さようなら".to_string())]
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_05_changed_text_is_read_once_after_it_settles() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 1);
        // A new subtitle "types in" over 3 frames, then stays.
        for seed in [2, 3, 4] {
            *t.cap.seed.lock().unwrap() = seed;
            advance(200).await;
        }
        advance(1000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 2);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_07_new_frame_cancels_running_translation() {
        let t = setup(5, Duration::from_secs(5));
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 1);
        *t.cap.seed.lock().unwrap() = 9;
        *t.reader.text.lock().unwrap() = "さようなら".into();
        advance(1000).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 2);
        advance(6000).await;
        settle().await;
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done.len(), 1, "cancelled job never reports done");
        assert_eq!(done[0].text, "vi:さようなら");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_10_region_change_is_followed_and_removal_pauses() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        *t.env.region.lock().unwrap() = Some(region(50));
        advance(1000).await;
        settle().await;
        assert_eq!(
            t.reader.calls.load(Ordering::SeqCst),
            2,
            "new region is read again"
        );
        *t.env.region.lock().unwrap() = None;
        advance(500).await;
        assert_eq!(t.p.state().status, Status::Paused);
        assert!(!t.p.is_running());
    }

    /// `Env` whose region / selecting come from a real `RegionController`
    /// (windows faked), the rest from `FakeEnv`.
    struct RegionEnv {
        base: Arc<FakeEnv>,
        ctl: Arc<crate::region::RegionController>,
    }
    impl Env for RegionEnv {
        fn realtime(&self) -> RealtimeSettings {
            self.base.realtime()
        }
        fn source(&self) -> SourceLang {
            self.base.source()
        }
        fn target(&self) -> Lang {
            self.base.target()
        }
        fn region(&self) -> Option<PhysicalRegion> {
            let s = self.ctl.state();
            (s.status == crate::region::RegionStatus::Valid)
                .then_some(s.region)
                .flatten()
        }
        fn preflight(&self) -> std::result::Result<(), StartError> {
            self.base.preflight()
        }
        fn selecting(&self) -> bool {
            self.ctl.state().selecting
        }
    }

    /// Counts `show_frame` calls (SPEC-036 AC-036-41).
    #[derive(Default)]
    struct NoWindows {
        shows: AtomicUsize,
    }
    impl crate::region::WindowHost for NoWindows {
        fn monitors(&self) -> Vec<crate::region::MonitorInfo> {
            vec![crate::region::MonitorInfo {
                id: "m".into(),
                name: "M".into(),
                x: 0,
                y: 0,
                width: 2000,
                height: 1000,
                scale_factor: 1.0,
            }]
        }
        fn open_selectors(
            &self,
            _: &[crate::region::MonitorInfo],
        ) -> std::result::Result<(), String> {
            Ok(())
        }
        fn close_selectors(&self) {}
        fn hide_main(&self) {}
        fn show_main(&self) {}
        fn main_visible(&self) -> bool {
            false
        }
        fn show_frame(&self, _: &PhysicalRegion) {
            self.shows.fetch_add(1, Ordering::SeqCst);
        }
        fn hide_frame(&self) {}
    }
    struct NoSink;
    impl crate::region::RegionSink for NoSink {
        fn changed(&self, _: &crate::region::RegionState) {}
    }

    /// A pipeline following a real region controller holding a valid region.
    fn setup_region_ctl(dir: &std::path::Path) -> (T, Arc<crate::region::RegionController>) {
        let (t, ctl, _) = setup_region_ctl_host(dir);
        (t, ctl)
    }

    fn setup_region_ctl_host(
        dir: &std::path::Path,
    ) -> (T, Arc<crate::region::RegionController>, Arc<NoWindows>) {
        let host = Arc::new(NoWindows::default());
        let ctl = Arc::new(crate::region::RegionController::open(
            dir.join("region.json"),
            host.clone(),
            Arc::new(NoSink),
        ));
        ctl.start().unwrap();
        ctl.confirm(
            "m",
            crate::region::LogicalRect {
                x: 100.0,
                y: 100.0,
                width: 600.0,
                height: 100.0,
            },
        )
        .unwrap();
        let c = ctl.clone();
        let t = setup_env(3, Duration::ZERO, move |base| {
            Arc::new(RegionEnv { base, ctl: c })
        });
        (t, ctl, host)
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_06_all_blocks_to_translate_between_kept_ones_are_one_call() {
        // Review: one model call per run of blocks to translate (performance).
        let t = blocks_setup(DisplayMode::Panel, &[JA0, EN2, "保存", "Settings"]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].text, format!("{JA0}\n{EN2}\n保存\nSettings"));
        assert_eq!(sent[0].source, Lang::En, "most characters are English");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_06_blocks_without_letters_join_the_neighbouring_part() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, "12:30", "保存"]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].text, format!("{JA0}\n12:30\n保存"));
        assert_eq!(sent[0].source, Lang::Ja);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_06_a_kept_block_still_splits_two_languages() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, VI1, EN2]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 2);
        assert_eq!((sent[0].text.as_str(), sent[0].source), (JA0, Lang::Ja));
        assert_eq!((sent[1].text.as_str(), sent[1].source), (EN2, Lang::En));
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_06_overlay_still_runs_one_job_per_block() {
        let t = blocks_setup(DisplayMode::Overlay, &[JA0, EN2, "12:30"]);
        run_one_frame(&t).await;
        assert_eq!(jobs(&t).len(), 2);
        assert_eq!(
            t.rec.block_kept.lock().unwrap().clone(),
            vec![(0, false), (1, false), (2, true)]
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_13_retranslate_does_not_see_its_own_old_translation() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, VI1, "保存"]);
        run_one_frame(&t).await;
        t.p.pause();
        let before = jobs(&t).len();
        assert!(t.p.retranslate());
        settle().await;
        let sent = jobs(&t);
        assert!(sent.len() > before);
        for j in &sent[before..] {
            assert!(
                j.previous
                    .iter()
                    .all(|(s, _)| s != JA0 && s != "保存" && s != &j.text),
                "{:?}",
                j.previous
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_45_many_jobs_each_have_exactly_ocr_translating_watching() {
        for (display, texts) in [
            (DisplayMode::Panel, vec![JA0, VI1, "保存"]),
            (DisplayMode::Overlay, vec![JA0, VI1, EN2]),
        ] {
            let t = blocks_setup(display, &texts);
            t.p.start().unwrap();
            for job in 0..60u64 {
                for step in 0..3u64 {
                    *t.cap.seed.lock().unwrap() = 10 + job * 3 + step;
                    advance(200).await;
                }
                advance(1000).await;
                settle().await;
            }
            t.p.pause();
            let seen: Vec<Status> = t
                .rec
                .states
                .lock()
                .unwrap()
                .iter()
                .map(|s| s.status)
                .collect();
            assert_eq!(seen[0], Status::Watching);
            let mid = &seen[1..seen.len() - 1]; // the last one is `Paused`
            assert!(
                mid.len() >= 100 * 3 / 2 && mid.len().is_multiple_of(3),
                "{}",
                mid.len()
            );
            for c in mid.chunks(3) {
                assert_eq!(c, [Status::Ocr, Status::Translating, Status::Watching]);
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_41_busy_job_never_shows_a_hidden_frame_again() {
        let d = tempfile::TempDir::new().unwrap();
        let (t, ctl, host) = setup_region_ctl_host(d.path());
        assert!(!ctl.toggle_frame().unwrap().frame_visible);
        let shown_before = host.shows.load(Ordering::SeqCst);
        t.p.start().unwrap();
        advance(2000).await;
        settle().await;
        assert!(t.reader.calls.load(Ordering::SeqCst) >= 1, "a job ran");
        assert_eq!(host.shows.load(Ordering::SeqCst), shown_before);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_020_21_hiding_the_frame_does_not_stop_or_slow_the_loop() {
        let d = tempfile::TempDir::new().unwrap();
        let (t, ctl) = setup_region_ctl(d.path());
        t.p.start().unwrap();
        advance(1000).await;
        let before = t.cap.calls.load(Ordering::SeqCst);
        assert!(!ctl.toggle_frame().unwrap().frame_visible); // the tray / shortcut path
        advance(3000).await;
        let n = t.cap.calls.load(Ordering::SeqCst) - before;
        assert_eq!(t.p.state().status, Status::Watching);
        assert!((8..=10).contains(&n), "3 fps x 3 s = {n} (3N-1..3N+1, N=3)");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_020_23_clearing_the_region_while_watching_pauses_the_loop() {
        let d = tempfile::TempDir::new().unwrap();
        let (t, ctl) = setup_region_ctl(d.path());
        t.p.start().unwrap();
        advance(1000).await;
        assert_eq!(t.p.state().status, Status::Watching);
        ctl.clear_if_set().unwrap(); // the tray / shortcut path
        advance(500).await;
        let st = t.p.state();
        assert_eq!(st.status, Status::Paused);
        assert_eq!(st.reason.as_deref(), Some("no_region"));
        assert!(!t.p.is_running());
        // "Bắt đầu dịch" then reports the missing region (AC-002-02).
        assert_eq!(t.p.start().unwrap_err().reason, "no_region");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_35_no_capture_while_the_selector_is_open() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        *t.env.selecting.lock().unwrap() = true;
        advance(100).await; // let a capture already in flight finish
        let before = t.cap.calls.load(Ordering::SeqCst);
        advance(10_000).await;
        settle().await;
        assert_eq!(
            t.cap.calls.load(Ordering::SeqCst),
            before,
            "Capturer is not called while the overlay is open"
        );
        assert_eq!(t.p.state().status, Status::Watching, "state is unchanged");
        assert!(t.p.is_running());
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_36_cancelled_selector_resumes_within_one_period_without_ocr() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 1);
        *t.env.selecting.lock().unwrap() = true;
        advance(2000).await;
        let before = t.cap.calls.load(Ordering::SeqCst);
        *t.env.selecting.lock().unwrap() = false; // Esc, same region
        advance(230).await; // 1000 / 5 fps = 200 ms (+ one slice)
        settle().await;
        assert!(
            t.cap.calls.load(Ordering::SeqCst) > before,
            "captures again within one period"
        );
        advance(3000).await;
        settle().await;
        assert_eq!(
            t.reader.calls.load(Ordering::SeqCst),
            1,
            "same content: the old hash is kept, nothing goes to OCR"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_37_new_region_cancels_unfinished_job_and_is_read_exactly_once() {
        let t = setup(5, Duration::from_secs(5));
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 1, "job in flight");
        *t.env.selecting.lock().unwrap() = true;
        advance(1000).await;
        // Confirm a new region: it changes and the selector closes together.
        *t.env.region.lock().unwrap() = Some(region(50));
        *t.env.selecting.lock().unwrap() = false;
        advance(700).await; // one capture + debounce (300 ms) pass
        settle().await;
        assert_eq!(
            t.p.state().status,
            Status::Translating,
            "the cancelled job gave way to the new region's job"
        );
        advance(8000).await;
        settle().await;
        assert_eq!(
            t.reader.calls.load(Ordering::SeqCst),
            2,
            "first stable frame of the new region is read once"
        );
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done.len(), 1, "the old region's job was cancelled");
        t.p.pause();
    }

    /// `FakeEnv` plus the "context popup sits over the region" flag (SPEC-038).
    struct OverlapEnv {
        base: Arc<FakeEnv>,
        overlap: Arc<AtomicBool>,
    }
    impl Env for OverlapEnv {
        fn realtime(&self) -> RealtimeSettings {
            self.base.realtime()
        }
        fn effective_fps(&self) -> u32 {
            self.base.effective_fps()
        }
        fn warm_up_allowed(&self) -> bool {
            self.base.warm_up_allowed()
        }
        fn source(&self) -> SourceLang {
            self.base.source()
        }
        fn target(&self) -> Lang {
            self.base.target()
        }
        fn region(&self) -> Option<PhysicalRegion> {
            self.base.region()
        }
        fn preflight(&self) -> std::result::Result<(), StartError> {
            self.base.preflight()
        }
        fn selecting(&self) -> bool {
            self.base.selecting()
        }
        fn popup_overlap(&self) -> bool {
            self.overlap.load(Ordering::SeqCst)
        }
    }

    /// AC-038-27 / 28: a popup over the region pauses capture like the selector
    /// does, leaves the state alone, and capture resumes within one period
    /// without sending unchanged content to OCR.
    #[tokio::test(start_paused = true)]
    async fn ac_038_27_popup_over_the_region_suspends_capture_and_ac_038_28_resumes_without_ocr() {
        let overlap = Arc::new(AtomicBool::new(false));
        let o = overlap.clone();
        let t = setup_env(5, Duration::ZERO, move |base| {
            Arc::new(OverlapEnv { base, overlap: o })
        });
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 1);
        overlap.store(true, Ordering::SeqCst);
        advance(100).await; // a capture already in flight finishes
        let before = t.cap.calls.load(Ordering::SeqCst);
        advance(2000).await;
        settle().await;
        assert_eq!(
            t.cap.calls.load(Ordering::SeqCst),
            before,
            "Capturer is not called while the popup covers the region"
        );
        assert_eq!(t.p.state().status, Status::Watching, "state is unchanged");
        overlap.store(false, Ordering::SeqCst);
        advance(230).await; // 1000 / 5 fps = 200 ms (+ one slice)
        settle().await;
        assert!(
            t.cap.calls.load(Ordering::SeqCst) > before,
            "captures again"
        );
        advance(3000).await;
        settle().await;
        assert_eq!(
            t.reader.calls.load(Ordering::SeqCst),
            1,
            "same content: the old hash is kept, nothing goes to OCR"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_11_state_events_cover_the_cycle() {
        let t = setup(5, Duration::from_millis(100));
        t.p.start().unwrap();
        advance(1500).await;
        settle().await;
        let seen: Vec<Status> = t
            .rec
            .states
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.status)
            .collect();
        for s in [Status::Watching, Status::Ocr, Status::Translating] {
            assert!(seen.contains(&s), "{s:?} in {seen:?}");
        }
        assert_eq!(t.p.state().status, Status::Watching);
        let json = serde_json::to_value(t.p.state()).unwrap();
        assert_eq!(json["status"], "watching");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_12_three_capture_failures_stop_with_error() {
        let t = setup(5, Duration::ZERO);
        *t.cap.fail.lock().unwrap() = true;
        t.p.start().unwrap();
        advance(1000).await;
        let s = t.p.state();
        assert_eq!(s.status, Status::Error);
        assert_eq!(s.reason.as_deref(), Some("capture_failed"));
        assert_eq!(t.cap.calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_003_11_ocr_error_is_reported_once_and_loop_continues() {
        let t = setup(5, Duration::ZERO);
        *t.reader.fail.lock().unwrap() = true;
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        // Two different frames fail with the same error.
        *t.cap.seed.lock().unwrap() = 7;
        advance(1000).await;
        settle().await;
        let errors = t
            .rec
            .states
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.status == Status::Error)
            .count();
        assert_eq!(errors, 1);
        assert!(t.p.is_running(), "keeps capturing after an OCR error");
        assert!(t.p.state().running, "UI can still pause");
        *t.reader.fail.lock().unwrap() = false;
        *t.cap.seed.lock().unwrap() = 8;
        advance(1000).await;
        settle().await;
        assert_eq!(t.rec.done.lock().unwrap().len(), 1);
        assert_eq!(t.p.state().status, Status::Watching);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_005_07_retranslate_forgets_cache_and_runs_again() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(t.p.retranslate());
        settle().await;
        assert_eq!(t.tr.forgot.lock().unwrap().as_slice(), ["こんにちは"]);
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 2);
        // The UI follows job ids: the new job is announced, then finishes.
        let ocr = t.rec.ocr.lock().unwrap().clone();
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(ocr.last().unwrap().text, "こんにちは");
        assert_eq!(done.last().unwrap().job_id, ocr.last().unwrap().job_id);
        assert_eq!(done.len(), 2);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_004_08_retranslate_while_paused_keeps_paused_state() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        t.p.pause();
        assert!(t.p.retranslate());
        settle().await;
        assert_eq!(t.rec.done.lock().unwrap().len(), 2);
        let s = t.p.state();
        assert_eq!((s.status, s.running), (Status::Paused, false));
    }

    #[tokio::test(start_paused = true)]
    async fn ac_002_01_double_start_runs_a_single_loop() {
        let t = setup(3, Duration::ZERO);
        t.p.start().unwrap();
        t.p.start().unwrap();
        assert!(t.p.state().running);
        advance(3000).await;
        let n = t.cap.calls.load(Ordering::SeqCst);
        assert!((8..=10).contains(&n), "one loop at 3 fps: {n}");
        t.p.pause();
        advance(1000).await;
        assert_eq!(t.cap.calls.load(Ordering::SeqCst), n);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_005_14_empty_ocr_is_reported_as_cleared() {
        let t = setup(5, Duration::ZERO);
        *t.reader.text.lock().unwrap() = "   ".into();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        let ocr = t.rec.ocr.lock().unwrap().clone();
        assert_eq!(ocr.len(), 1);
        assert!(ocr[0].text.is_empty());
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        t.p.pause();
    }

    fn ocr_block(text: &str, x: i32, y: i32) -> crate::ocr::TextBlock {
        crate::ocr::TextBlock {
            text: text.into(),
            bbox: crate::ocr::Rect {
                x,
                y,
                width: 100,
                height: 20,
            },
            confidence: 0.9,
            lang: Some(Lang::Ja),
        }
    }

    fn overlay_setup() -> T {
        let t = setup(3, Duration::ZERO);
        *t.env.display.lock().unwrap() = DisplayMode::Overlay;
        *t.reader.text.lock().unwrap() = "名前\n数量".into();
        *t.reader.blocks.lock().unwrap() =
            vec![ocr_block("名前", 10, 0), ocr_block("数量", 300, 0)];
        t
    }

    #[tokio::test(start_paused = true)]
    async fn ac_007_12_overlay_mode_translates_each_block_and_combines_for_panel() {
        let t = overlay_setup();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        // Each block translated on its own, announced with its index.
        let blocks = t.rec.blocks.lock().unwrap().clone();
        let id = blocks[0].0;
        assert_eq!(
            blocks,
            vec![
                (id, 0, "vi:名前".to_string()),
                (id, 1, "vi:数量".to_string())
            ]
        );
        // The OCR event carries the blocks in overlay coordinates (region scale 1.0,
        // frame from the fake capturer).
        let ocr = t.rec.ocr.lock().unwrap().clone();
        let ev = ocr.iter().find(|e| e.job_id == id).unwrap();
        assert_eq!(ev.blocks.len(), 2);
        assert_eq!(ev.blocks[1].text, "数量");
        assert!(ev.blocks[1].rect.x > ev.blocks[0].rect.x);
        // One combined `done` keeps the result card / history working.
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done.last().unwrap().text, "vi:名前\nvi:数量");
        assert_eq!(done.last().unwrap().job_id, id);
        // Streaming shows finished blocks + the current one.
        assert!(t.rec.last_chunk.lock().unwrap().starts_with("vi:名前\n"));
    }

    #[tokio::test(start_paused = true)]
    async fn ac_007_13_overlay_streams_block_chunks_with_block_index() {
        let t = overlay_setup();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        let id = t.rec.blocks.lock().unwrap()[0].0;
        let got = t.rec.block_chunks.lock().unwrap().clone();
        // Only the block being translated, not the finished prefix.
        assert!(got.contains(&(id, 0, "…".to_string())), "{got:?}");
        assert!(got.contains(&(id, 1, "…".to_string())), "{got:?}");
        // The panel card still gets its combined chunks.
        assert!(t.rec.chunks.load(Ordering::SeqCst) >= 2);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_007_13_panel_mode_emits_no_block_chunk() {
        let t = setup(3, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(t.rec.block_chunks.lock().unwrap().is_empty());
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_009_02_overlay_mode_translation_reaches_the_history_hook() {
        // AC-007-12 + AC-009-02: the combined overlay result is saved once.
        let t = overlay_setup();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        let finished = t.rec.finished.lock().unwrap().clone();
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].1, "vi:名前\nvi:数量");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_007_12_panel_mode_still_translates_the_whole_text_once() {
        let t = setup(3, Duration::ZERO);
        *t.reader.text.lock().unwrap() = "名前\n数量".into();
        *t.reader.blocks.lock().unwrap() =
            vec![ocr_block("名前", 10, 0), ocr_block("数量", 300, 0)];
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(t.rec.blocks.lock().unwrap().is_empty());
        assert!(
            t.rec
                .ocr
                .lock()
                .unwrap()
                .iter()
                .all(|e| e.blocks.is_empty())
        );
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 1);
        assert_eq!(t.rec.done.lock().unwrap()[0].text, "vi:名前\n数量");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_007_12_retranslate_in_overlay_mode_forgets_and_redoes_each_block() {
        let t = overlay_setup();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        t.p.pause();
        t.rec.blocks.lock().unwrap().clear();
        assert!(t.p.retranslate());
        settle().await;
        assert_eq!(
            t.tr.forgot.lock().unwrap().clone(),
            vec!["名前".to_string(), "数量".to_string()]
        );
        let blocks = t.rec.blocks.lock().unwrap().clone();
        assert_eq!(blocks.len(), 2);
        let last_ocr = t.rec.ocr.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last_ocr.blocks.len(), 2, "overlay gets the blocks again");
    }

    // ------------------------------------------------ SPEC-036 §4.1 keep blocks already in the target

    const JA0: &str = "今日はいい天気です";
    const VI1: &str = "Xin chào các bạn";
    const EN2: &str = "Press A to continue";
    const VI_LINE: &str = "Tôi chưa bao giờ nghĩ";

    /// Frame with the given OCR blocks (one per text); target is always `vi`.
    fn blocks_setup(display: DisplayMode, texts: &[&str]) -> T {
        let t = setup(3, Duration::ZERO);
        *t.env.display.lock().unwrap() = display;
        *t.reader.text.lock().unwrap() = texts.join("\n");
        *t.reader.blocks.lock().unwrap() = texts
            .iter()
            .enumerate()
            .map(|(i, s)| ocr_block(s, 10 + 150 * i as i32, 0))
            .collect();
        t
    }

    async fn run_one_frame(t: &T) {
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
    }

    fn jobs(t: &T) -> Vec<Job> {
        t.tr.jobs.lock().unwrap().clone()
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_01_whole_region_in_target_language_never_calls_the_model() {
        let t = blocks_setup(DisplayMode::Panel, &[VI_LINE]);
        run_one_frame(&t).await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].text, VI_LINE);
        assert!(done[0].kept.all);
        assert_eq!(done[0].kept.reason, Some(KeepReason::SameAsTarget));
        assert_eq!(done[0].kept.lang, Lang::Vi);
        assert_eq!(done[0].note.as_deref(), Some("already Vietnamese"));
        assert_eq!(t.p.state().status, Status::Watching);
        // AC-036-14: nothing for the history.
        assert!(t.rec.finished.lock().unwrap().is_empty());
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_02_overlay_translates_only_blocks_in_other_languages() {
        let t = blocks_setup(DisplayMode::Overlay, &[JA0, VI1, EN2]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 2);
        assert_eq!((sent[0].text.as_str(), sent[0].source), (JA0, Lang::Ja));
        assert_eq!((sent[1].text.as_str(), sent[1].source), (EN2, Lang::En));
        assert!(sent.iter().all(|j| j.text != VI1));
        let chunks = t.rec.block_chunks.lock().unwrap().clone();
        assert!(chunks.iter().all(|(_, i, _)| *i != 1), "{chunks:?}");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_03_overlay_announces_kept_block_and_joins_lines_in_order() {
        let t = blocks_setup(DisplayMode::Overlay, &[JA0, VI1, EN2]);
        run_one_frame(&t).await;
        let blocks = t.rec.blocks.lock().unwrap().clone();
        let id = blocks[0].0;
        assert_eq!(
            blocks,
            vec![
                (id, 0, format!("vi:{JA0}")),
                (id, 1, VI1.to_string()),
                (id, 2, format!("vi:{EN2}")),
            ]
        );
        assert_eq!(
            t.rec.block_kept.lock().unwrap().clone(),
            vec![(0, false), (1, true), (2, false)]
        );
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done[0].text, format!("vi:{JA0}\n{VI1}\nvi:{EN2}"));
        assert_eq!(done[0].kept.count, 1);
        assert!(!done[0].kept.all);
        let flags: Vec<bool> = done[0].kept.segments.iter().map(|s| s.kept).collect();
        assert_eq!(flags, vec![false, true, false]);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_04_panel_splits_segments_around_a_kept_block() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, VI1, "保存"]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].text, JA0);
        assert_eq!(sent[1].text, "保存");
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done[0].text, format!("vi:{JA0}\n{VI1}\nvi:保存"));
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_05_panel_with_nothing_to_keep_sends_the_ocr_text_once() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, "保存", "名前"]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].text, format!("{JA0}\n保存\n名前"));
        assert_eq!(sent[0].source, Lang::Ja);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_06_panel_merges_neighbouring_blocks_of_the_same_source() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, "保存", VI1, EN2]);
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].text, format!("{JA0}\n保存"));
        assert_eq!(sent[0].source, Lang::Ja);
        assert_eq!((sent[1].text.as_str(), sent[1].source), (EN2, Lang::En));
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_07_stream_prefix_includes_kept_lines() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, VI1, "保存"]);
        run_one_frame(&t).await;
        // The last chunk is the one of segment 2: translated 0 + kept 1 + partial.
        assert_eq!(
            t.rec.last_chunk.lock().unwrap().clone(),
            format!("vi:{JA0}\n{VI1}\n…")
        );
        assert!(t.rec.block_chunks.lock().unwrap().is_empty());
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_08_fixed_source_still_keeps_a_block_in_the_target_language() {
        let t = blocks_setup(DisplayMode::Panel, &[VI_LINE]);
        *t.env.source.lock().unwrap() = SourceLang::En;
        run_one_frame(&t).await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done[0].text, VI_LINE);
        assert!(done[0].kept.all);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_09_fixed_source_wins_for_a_block_that_needs_translating() {
        let t = blocks_setup(DisplayMode::Panel, &["Press A"]);
        *t.env.source.lock().unwrap() = SourceLang::Ja;
        run_one_frame(&t).await;
        let sent = jobs(&t);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].source, Lang::Ja);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_10_blocks_without_letters_are_kept_silently() {
        let t = blocks_setup(DisplayMode::Panel, &["12:30", "100%", "— ★ —"]);
        run_one_frame(&t).await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done[0].text, "12:30\n100%\n— ★ —");
        assert!(done[0].kept.all);
        assert_eq!(done[0].kept.reason, Some(KeepReason::NoLetters));
        assert_eq!(done[0].note, None, "no \"Đã là…\" note");
        assert!(t.rec.finished.lock().unwrap().is_empty());
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_13_context_holds_only_translated_pairs() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, VI1, "保存"]);
        run_one_frame(&t).await;
        // A new subtitle over 3 frames, then stays.
        *t.reader.blocks.lock().unwrap() = vec![ocr_block("名前", 10, 0)];
        *t.reader.text.lock().unwrap() = "名前".into();
        for seed in [2, 3, 4] {
            *t.cap.seed.lock().unwrap() = seed;
            advance(200).await;
        }
        advance(1000).await;
        settle().await;
        let sent = jobs(&t);
        let last = sent.last().unwrap();
        assert_eq!(last.text, "名前");
        assert!(!last.previous.is_empty());
        for (src, tr) in &last.previous {
            assert_ne!(src, VI1, "kept line is not context");
            assert_ne!(tr, VI1);
            assert!(tr.starts_with("vi:"), "{tr}");
        }
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_15_partly_kept_result_is_saved_as_one_history_entry() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0, VI1, "保存"]);
        run_one_frame(&t).await;
        let finished = t.rec.finished.lock().unwrap().clone();
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].0, format!("{JA0}\n{VI1}\n保存"));
        assert_eq!(finished[0].1, format!("vi:{JA0}\n{VI1}\nvi:保存"));
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_16_retranslate_keeps_a_region_already_in_the_target_language() {
        let t = blocks_setup(DisplayMode::Panel, &[VI_LINE]);
        run_one_frame(&t).await;
        t.p.pause();
        t.rec.done.lock().unwrap().clear();
        assert!(t.p.retranslate());
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].text, VI_LINE);
        assert!(done[0].kept.all);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_45_state_events_per_job_are_unchanged() {
        let t = blocks_setup(DisplayMode::Panel, &[JA0]);
        run_one_frame(&t).await;
        let seen: Vec<Status> = t
            .rec
            .states
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.status)
            .collect();
        assert_eq!(
            seen,
            vec![
                Status::Watching,
                Status::Ocr,
                Status::Translating,
                Status::Watching
            ]
        );
        t.p.pause();
    }

    /// SPEC-036 AC-036-105: the run feedback of §4.4 is frontend-only; one job still emits
    /// exactly 1 `ocr`, 1 `done`, 4 `state`, no periodic or extra event.
    #[tokio::test(start_paused = true)]
    async fn ac_036_105_events_per_job_are_unchanged_by_the_run_feedback() {
        for (display, texts) in [
            (DisplayMode::Panel, vec![JA0, VI1, "保存"]),
            (DisplayMode::Overlay, vec![JA0, VI1, EN2]),
        ] {
            let t = blocks_setup(display, &texts);
            t.p.start().unwrap();
            for job in 0..100u64 {
                for step in 0..3u64 {
                    *t.cap.seed.lock().unwrap() = 10 + job * 3 + step;
                    advance(200).await;
                }
                advance(1000).await;
                settle().await;
            }
            advance(12_000).await; // past the 10 s "slow" mark: nothing periodic is emitted
            t.p.pause();
            let seen: Vec<Status> = t
                .rec
                .states
                .lock()
                .unwrap()
                .iter()
                .map(|s| s.status)
                .collect();
            let mid = &seen[1..seen.len() - 1]; // first `Watching`, last `Paused`
            let jobs = t.rec.ocr.lock().unwrap().len();
            assert!(jobs >= 100, "{jobs} jobs");
            // Exactly the pre-amendment 3 state events per job (ocr, translating, watching).
            assert_eq!(mid.len(), jobs * 3, "{display:?}");
            for c in mid.chunks(3) {
                assert_eq!(c, [Status::Ocr, Status::Translating, Status::Watching]);
            }
            assert_eq!(t.rec.errors.load(Ordering::SeqCst), 0);
        }
    }

    /// AC-036-105, read-text-only mode: per job exactly 1 `ocr` and 2 `state`
    /// (ocr, watching), no `done` / chunk / error, nothing periodic.
    #[tokio::test(start_paused = true)]
    async fn ac_036_105_events_per_job_in_ocr_only_mode_are_unchanged_by_the_run_feedback() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        settle().await;
        frames(&t, 100, 10).await;
        advance(12_000).await; // past the 10 s "slow" mark
        t.p.pause();
        let jobs = t.rec.ocr.lock().unwrap().len();
        assert_eq!(jobs, 100);
        assert_eq!(t.rec.done.lock().unwrap().len(), 0, "no done in this mode");
        assert_eq!(translate_events(&t), 0);
        assert_eq!(t.rec.errors.load(Ordering::SeqCst), 0);
        let seen = statuses(&t);
        assert!(!seen.contains(&Status::Translating), "{seen:?}");
        let ocr_states = seen.iter().filter(|s| **s == Status::Ocr).count();
        assert_eq!(ocr_states, jobs, "one `ocr` state per job");
    }

    // ------------------------------------------------ SPEC-021 §4.2 capture schedule

    /// Like `advance` but in 1 ms steps, so timings can be asserted to ±2 ms.
    async fn advance_fine(ms: u64) {
        for _ in 0..ms {
            tokio::time::advance(Duration::from_millis(1)).await;
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
        }
    }

    fn ms(a: tokio::time::Instant, b: tokio::time::Instant) -> i64 {
        b.duration_since(a).as_millis() as i64
    }

    fn setup_with(fps: u32, debounce_ms: u32) -> T {
        let t = setup(fps, Duration::ZERO);
        t.env.rt.lock().unwrap().debounce_ms = debounce_ms;
        t
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_06_changed_frame_is_confirmed_after_debounce_not_after_a_full_period() {
        let t = setup_with(1, 300); // P = 1000 ms, D = 300 ms
        t.p.start().unwrap();
        advance_fine(1700).await;
        let times = t.cap.times.lock().unwrap().clone();
        assert!(times.len() >= 2, "{times:?}");
        // First frame (counts as changed) at 1000 ms → next capture at +300.
        let gap = ms(times[0], times[1]);
        assert!((299..=302).contains(&gap), "gap {gap} ms");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_07_pipeline_cost_is_at_most_period_plus_debounce() {
        for fps in [1u32, 3, 10] {
            for d in [100u32, 300, 2000] {
                let t = setup_with(fps, d);
                let p = 1000 / fps as u64;
                t.p.start().unwrap();
                advance_fine(p + d as u64 + 150).await;
                assert_eq!(t.rec.done.lock().unwrap().len(), 1, "fps {fps} D {d}");
                let t0 = tokio::time::Instant::now();
                *t.cap.seed.lock().unwrap() = 2;
                advance_fine(p + d as u64 + 150).await;
                let at = t.rec.done_at.lock().unwrap().clone();
                assert_eq!(at.len(), 2, "fps {fps} D {d}: second text must finish");
                let cost = ms(t0, at[1]);
                assert!(
                    cost <= (p + d as u64 + 20) as i64,
                    "fps {fps} D {d}: {cost} ms > {} ms",
                    p + d as u64 + 20
                );
                t.p.pause();
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_08_idle_frame_slows_capture_to_double_period() {
        let t = setup_with(3, 300);
        t.p.start().unwrap();
        let start = tokio::time::Instant::now();
        advance_fine(30_500).await;
        let n = t
            .cap
            .times
            .lock()
            .unwrap()
            .iter()
            .filter(|x| {
                let s = ms(start, **x);
                (10_400..=30_400).contains(&s)
            })
            .count();
        assert!((29..=31).contains(&n), "{n} captures in 20 s of idle");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_09_a_changed_frame_brings_back_the_normal_period() {
        let t = setup_with(3, 300);
        t.p.start().unwrap();
        advance_fine(11_000).await; // idle by now
        let changed_at = tokio::time::Instant::now();
        *t.cap.seed.lock().unwrap() = 2;
        advance_fine(3000).await;
        let times: Vec<_> = t
            .cap
            .times
            .lock()
            .unwrap()
            .iter()
            .copied()
            .filter(|x| *x >= changed_at)
            .collect();
        // [changed frame, confirm +300, then back to P = 333, 333 …]
        assert!(times.len() >= 5, "{times:?}");
        let gaps: Vec<i64> = times.windows(2).map(|w| ms(w[0], w[1])).collect();
        assert!((299..=302).contains(&gaps[0]), "confirm gap {gaps:?}");
        for g in &gaps[1..5] {
            assert!((331..=336).contains(g), "normal period again: {gaps:?}");
        }
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_10_region_change_wakes_an_idle_loop_within_one_period() {
        let t = setup_with(3, 300);
        t.p.start().unwrap();
        advance_fine(12_000).await;
        let before = t.cap.calls.load(Ordering::SeqCst);
        let at = tokio::time::Instant::now();
        *t.env.region.lock().unwrap() = Some(region(40));
        advance_fine(340).await;
        let times = t.cap.times.lock().unwrap().clone();
        assert!(times.len() > before, "captured the new region");
        assert!(ms(at, times[before]) <= 334, "{} ms", ms(at, times[before]));
        // And the new region is read again.
        advance_fine(1000).await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 2);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_11_idle_pipeline_cost_is_idle_period_plus_debounce() {
        let t = setup_with(3, 300);
        t.p.start().unwrap();
        advance_fine(11_000).await;
        let t0 = tokio::time::Instant::now();
        *t.cap.seed.lock().unwrap() = 2;
        advance_fine(1500).await;
        let at = t.rec.done_at.lock().unwrap().clone();
        assert_eq!(at.len(), 2);
        let cost = ms(t0, at[1]);
        assert!(cost <= 667 + 300 + 20, "{cost} ms");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_36_battery_saver_caps_capture_rate_at_2_fps_immediately() {
        let t = setup_with(3, 300);
        *t.env.saver.lock().unwrap() = true;
        t.p.start().unwrap();
        advance_fine(3000).await;
        let n = t.cap.calls.load(Ordering::SeqCst);
        assert!((5..=7).contains(&n), "{n} captures in 3 s at ≤ 2 fps");
        // Switching it off applies without pausing.
        *t.env.saver.lock().unwrap() = false;
        let before = t.cap.calls.load(Ordering::SeqCst);
        advance_fine(3000).await;
        let m = t.cap.calls.load(Ordering::SeqCst) - before;
        assert!((8..=10).contains(&m), "{m} captures in 3 s at 3 fps");
        t.p.pause();
    }

    #[test]
    fn ac_021_07_next_wait_table() {
        let ms = Duration::from_millis;
        assert_eq!(next_wait(3, false, None), ms(333));
        assert_eq!(next_wait(3, true, None), ms(666));
        assert_eq!(
            next_wait(1, true, None),
            ms(1000),
            "idle period capped at 1 s"
        );
        assert_eq!(next_wait(1, false, Some(ms(300))), ms(300));
        assert_eq!(next_wait(10, false, Some(ms(300))), ms(100));
    }

    // ------------------------------------------------ SPEC-021 §4.3 warm-up

    #[tokio::test(start_paused = true)]
    async fn ac_021_13_no_warm_up_when_ram_is_short() {
        let t = setup(3, Duration::ZERO);
        *t.env.warm_ok.lock().unwrap() = false;
        t.p.start().unwrap();
        settle().await;
        assert_eq!(t.tr.warmed.load(Ordering::SeqCst), 0);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_12_start_warms_the_translator_up_once() {
        let t = setup(3, Duration::ZERO);
        t.p.start().unwrap();
        settle().await;
        assert_eq!(t.tr.warmed.load(Ordering::SeqCst), 1);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_14_refused_start_does_not_warm_up() {
        let t = setup(3, Duration::ZERO);
        *t.env.region.lock().unwrap() = None;
        assert!(t.p.start().is_err());
        *t.env.region.lock().unwrap() = Some(region(0));
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "missing_translate_model",
            message: "x".into(),
        });
        assert!(t.p.start().is_err());
        settle().await;
        assert_eq!(t.tr.warmed.load(Ordering::SeqCst), 0);
    }

    // ------------------------------------------------------------ SPEC-039

    /// Starts and waits for the first finished translation (a result is on screen).
    async fn shown(t: &T) {
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.rec.done.lock().unwrap().len(), 1, "one finished job");
    }

    fn held_events(t: &T) -> usize {
        t.rec
            .states
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.status == Status::Held)
            .count()
    }

    fn counts(t: &T) -> (usize, usize, usize) {
        (
            t.cap.calls.load(Ordering::SeqCst),
            t.reader.calls.load(Ordering::SeqCst),
            t.tr.started.load(Ordering::SeqCst),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_30_hold_keeps_the_result_and_stops_capture_ocr_and_translation() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        assert!(t.p.can_hold());
        t.p.hold().unwrap();
        let st = t.p.state();
        assert_eq!(
            (st.status, st.running, st.reason.clone()),
            (Status::Held, false, None)
        );
        assert_eq!(held_events(&t), 1, "one state event");
        let before = counts(&t);
        advance(60_000).await;
        settle().await;
        assert_eq!(counts(&t), before, "0 capture / OCR / translate in 60 s");
        assert_eq!(t.p.state().status, Status::Held);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_31_a_job_that_already_showed_its_ocr_runs_on_to_done() {
        let t = setup(5, Duration::from_secs(5));
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.rec.ocr.lock().unwrap().len(), 1);
        assert!(t.rec.done.lock().unwrap().is_empty(), "still translating");
        t.p.hold().unwrap();
        let captures = t.cap.calls.load(Ordering::SeqCst);
        advance(6000).await;
        settle().await;
        assert_eq!(
            t.rec.done.lock().unwrap().len(),
            1,
            "done is still announced"
        );
        assert_eq!(t.p.state().status, Status::Held, "held the whole time");
        assert_eq!(
            t.cap.calls.load(Ordering::SeqCst),
            captures,
            "no new capture"
        );
        // The finished job is recorded once (AC-039-37).
        assert_eq!(t.rec.finished.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_32_a_job_that_has_not_shown_its_ocr_is_cancelled() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        // Job M exists (capturing / reading) but has not announced anything.
        let (_, m) = t.p.new_job();
        let ocr_before = t.rec.ocr.lock().unwrap().len();
        t.p.hold().unwrap();
        assert!(m.is_cancelled());
        advance(2000).await;
        settle().await;
        assert_eq!(t.rec.ocr.lock().unwrap().len(), ocr_before, "0 ocr of M");
        assert_eq!(t.rec.done.lock().unwrap().len(), 1, "0 done of M");
        assert!(t.p.is_held());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_33_hold_needs_a_running_pipeline() {
        let t = setup(5, Duration::ZERO);
        // idle
        assert_eq!(t.p.hold().unwrap_err().reason, "not_running");
        assert_eq!(t.p.state().status, Status::Idle);
        // paused
        shown(&t).await;
        t.p.pause();
        let events = t.rec.states.lock().unwrap().len();
        assert_eq!(t.p.hold().unwrap_err().reason, "not_running");
        assert_eq!(t.p.state().status, Status::Paused);
        // error
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "missing_translate_model",
            message: "x".into(),
        });
        let _ = t.p.start();
        let events = events + 1;
        assert_eq!(t.p.hold().unwrap_err().reason, "not_running");
        assert_eq!(t.p.state().status, Status::Error);
        assert_eq!(t.rec.states.lock().unwrap().len(), events, "0 event");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_34_nothing_to_hold_without_a_result_or_after_it_faded() {
        let t = setup(5, Duration::ZERO);
        *t.reader.text.lock().unwrap() = String::new();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(!t.p.can_hold(), "no text yet");
        let events = t.rec.states.lock().unwrap().len();
        assert_eq!(t.p.hold().unwrap_err().reason, "nothing_to_hold");
        assert_eq!(t.rec.states.lock().unwrap().len(), events);
        assert_eq!(t.p.state().status, Status::Watching);
        t.p.pause();

        // A result that has been gone for longer than `keep_result_ms`.
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        *t.reader.text.lock().unwrap() = String::new();
        *t.cap.seed.lock().unwrap() = 2;
        advance(1000).await;
        settle().await;
        assert!(t.p.can_hold(), "still within keep_result_ms");
        advance(2500).await;
        assert_eq!(t.p.hold().unwrap_err().reason, "nothing_to_hold");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_35_a_fading_result_can_be_held() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        *t.reader.text.lock().unwrap() = String::new();
        *t.cap.seed.lock().unwrap() = 2;
        advance(800).await;
        settle().await;
        assert_eq!(t.rec.ocr.lock().unwrap().last().unwrap().text, "");
        assert!(t.p.hold().is_ok());
        assert!(t.p.is_held());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_36_37_held_adds_nothing_to_memory_or_history() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        let frames = t.p.lock().frames.len();
        t.p.hold().unwrap();
        advance(60_000).await;
        settle().await;
        assert_eq!(t.p.lock().frames.len(), frames, "AC-039-36");
        t.p.resume().unwrap();
        advance(2000).await;
        settle().await;
        assert_eq!(t.rec.finished.lock().unwrap().len(), 1, "AC-039-37");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_38_hold_again_is_ok_and_silent() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        let events = t.rec.states.lock().unwrap().len();
        assert!(t.p.hold().is_ok());
        assert_eq!(t.rec.states.lock().unwrap().len(), events);
        assert_eq!(t.p.state().status, Status::Held);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_41_no_capture_hide_calls_while_held() {
        use crate::overlay::{
            CaptureStrategy, OverlayAwareCapturer, OverlayController, OverlayHost,
            OverlayWindowSpec,
        };
        #[derive(Default)]
        struct Host(AtomicUsize);
        impl OverlayHost for Host {
            fn show(&self, _s: &OverlayWindowSpec) {}
            fn hide(&self) {}
            fn set_capture_hidden(&self, _h: bool) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let host = Arc::new(Host::default());
        let overlay = OverlayController::new(host.clone(), CaptureStrategy::HideWhileCapturing);
        overlay.show(&region(0));
        let t = setup_full(5, Duration::ZERO, |e| e, {
            let overlay = overlay.clone();
            move |c| {
                Arc::new(OverlayAwareCapturer {
                    inner: c,
                    overlay: overlay.clone(),
                    settle: Duration::ZERO,
                })
            }
        });
        shown(&t).await;
        assert!(host.0.load(Ordering::SeqCst) > 0, "running flickers");
        t.p.hold().unwrap();
        overlay.on_pipeline_state(&t.p.state());
        let n = host.0.load(Ordering::SeqCst);
        advance(60_000).await;
        assert_eq!(host.0.load(Ordering::SeqCst), n, "0 after the freeze");
        assert!(overlay.is_shown());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_70_a_new_context_while_held_translates_the_held_text_once() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        let (cap, _, started) = counts(&t);
        t.tr.fp.store(7, Ordering::SeqCst);
        assert!(t.p.retranslate_after_params_change());
        advance(500).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), started + 1);
        assert_eq!(t.cap.calls.load(Ordering::SeqCst), cap, "0 capture");
        assert_eq!(t.p.state().status, Status::Held);
        assert_eq!(
            t.rec.done.lock().unwrap().len(),
            2,
            "the new result replaces"
        );
        // The listener that watches the model / glossary does not do it twice.
        assert!(!t.p.retranslate_if_held_changed());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_71_model_target_glossary_changes_retranslate_once_and_stay_held() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        // Not held: the listener does nothing.
        assert!(!t.p.retranslate_if_held_changed());
        t.p.hold().unwrap();
        assert!(!t.p.retranslate_if_held_changed(), "nothing changed");
        for fp in [11u64, 12, 13] {
            // model / glossary / target each change what the result depends on
            t.tr.fp.store(fp, Ordering::SeqCst);
            let started = t.tr.started.load(Ordering::SeqCst);
            assert!(t.p.retranslate_if_held_changed());
            advance(300).await;
            settle().await;
            assert_eq!(t.tr.started.load(Ordering::SeqCst), started + 1);
            assert!(!t.p.retranslate_if_held_changed(), "only once per change");
            assert_eq!(t.p.state().status, Status::Held);
        }
        // "Dịch lại" button.
        let started = t.tr.started.load(Ordering::SeqCst);
        assert!(t.p.retranslate());
        advance(300).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), started + 1);
        assert_eq!(t.p.state().status, Status::Held);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_71_a_new_target_while_held_translates_into_the_new_target() {
        // the held text was translated again with the old target.
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        assert_eq!(t.tr.jobs.lock().unwrap().last().unwrap().target, Lang::Vi);
        t.p.hold().unwrap();
        *t.env.target.lock().unwrap() = Lang::En;
        let started = t.tr.started.load(Ordering::SeqCst);
        assert!(t.p.retranslate_if_held_changed());
        advance(300).await;
        settle().await;
        assert_eq!(
            t.tr.started.load(Ordering::SeqCst),
            started + 1,
            "exactly once"
        );
        assert_eq!(t.tr.jobs.lock().unwrap().last().unwrap().target, Lang::En);
        assert_eq!(t.p.state().status, Status::Held);
        assert!(!t.p.retranslate_if_held_changed(), "only once per change");
        // What is kept for the next run (and the frame memory) carries the new target.
        assert_eq!(t.p.lock().last.as_ref().unwrap().2, Lang::En);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_72_75_release_ends_the_hold_clears_the_result_and_reads_again() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        let reads = t.reader.calls.load(Ordering::SeqCst);
        assert!(t.p.release_hold());
        assert_eq!(t.p.state().status, Status::Watching);
        assert!(t.p.is_running());
        assert!(!t.p.can_hold(), "the held result is cleared");
        advance(1500).await;
        settle().await;
        assert_eq!(
            t.reader.calls.load(Ordering::SeqCst),
            reads + 1,
            "the same frame is read again"
        );
        assert!(!t.p.release_hold(), "not held: nothing to release");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_73_pause_and_a_vanished_region_end_a_hold_in_paused() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        t.p.pause();
        assert_eq!(t.p.state().status, Status::Paused);
        assert!(!t.p.can_hold());

        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        *t.env.region.lock().unwrap() = None;
        assert_eq!(t.p.resume().unwrap_err().reason, "no_region");
        assert_eq!(t.p.state().status, Status::Paused);
        assert!(!t.p.is_running());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_74_hiding_the_frame_or_opening_the_selector_keeps_the_hold() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        *t.env.selecting.lock().unwrap() = true;
        let before = counts(&t);
        advance(3000).await;
        *t.env.selecting.lock().unwrap() = false; // cancelled
        advance(3000).await;
        settle().await;
        assert_eq!(counts(&t), before);
        assert_eq!(t.p.state().status, Status::Held);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_76_a_new_pipeline_after_a_restart_is_idle_and_holds_nothing() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        drop(t);
        let t = setup(5, Duration::ZERO);
        assert_eq!(t.p.state().status, Status::Idle);
        assert!(!t.p.can_hold());
        assert_eq!(t.p.hold().unwrap_err().reason, "not_running");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_77_a_failed_retranslate_while_held_reports_and_stays_held() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        *t.tr.fail.lock().unwrap() = Some(crate::translate::llama::CRASH_MESSAGE.to_string());
        assert!(t.p.retranslate());
        advance(500).await;
        settle().await;
        assert_eq!(t.rec.errors.load(Ordering::SeqCst), 1, "the error block");
        assert_eq!(t.p.state().status, Status::Held, "still held");
        let started = t.tr.started.load(Ordering::SeqCst);
        advance(5000).await;
        assert_eq!(
            t.tr.started.load(Ordering::SeqCst),
            started,
            "no retry loop"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_80_resume_captures_within_one_period_even_after_a_long_hold() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        advance(30_000).await; // long enough for the loop to count as idle
        let before = t.cap.calls.load(Ordering::SeqCst);
        let resumed = tokio::time::Instant::now();
        t.p.resume().unwrap();
        let st = t.p.state();
        assert_eq!((st.status, st.running), (Status::Watching, true));
        advance(250).await;
        let times = t.cap.times.lock().unwrap().clone();
        assert!(t.cap.calls.load(Ordering::SeqCst) > before, "captured");
        assert!(
            times[before] - resumed <= Duration::from_millis(200),
            "first capture within 1000 / fps ms"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_81_an_unchanged_frame_is_not_read_again_after_resume() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        advance(5000).await;
        let reads = t.reader.calls.load(Ordering::SeqCst);
        t.p.resume().unwrap();
        advance(3000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), reads, "0 OCR");
        assert!(t.p.can_hold(), "the result on screen is kept, not faded");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_82_changed_content_is_read_as_a_new_frame_after_resume() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        *t.cap.seed.lock().unwrap() = 9;
        *t.reader.text.lock().unwrap() = "さようなら".into();
        t.p.resume().unwrap();
        advance(2000).await;
        settle().await;
        let done = t.rec.done.lock().unwrap().clone();
        assert_eq!(done.len(), 2);
        assert_eq!(done[1].text, "vi:さようなら");
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_84_pause_from_held_and_toggle_pause_it() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        t.p.toggle().unwrap(); // AC-039-59: ⏸ while held
        assert_eq!(t.p.state().status, Status::Paused);
        assert!(!t.p.is_running());
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        t.p.pause();
        assert_eq!(t.p.state().status, Status::Paused);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_85_resume_without_a_hold_is_refused() {
        let t = setup(5, Duration::ZERO);
        assert_eq!(t.p.resume().unwrap_err().reason, "not_held");
        shown(&t).await;
        let events = t.rec.states.lock().unwrap().len();
        assert_eq!(t.p.resume().unwrap_err().reason, "not_held");
        assert_eq!(t.p.state().status, Status::Watching);
        assert_eq!(t.rec.states.lock().unwrap().len(), events);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_93_a_revoked_permission_on_resume_takes_the_permission_route() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "permission_denied",
            message: "screen recording permission is not granted".into(),
        });
        let e = t.p.resume().unwrap_err();
        assert_eq!(e.reason, "permission_denied");
        let st = t.p.state();
        assert_eq!(st.status, Status::Error);
        assert_eq!(st.reason.as_deref(), Some("permission_denied"));
        assert!(!t.p.is_running());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_90_nothing_private_in_state_events_or_errors() {
        let canary = "GIU_BAN_DICH_MOI_日本語_839";
        let t = setup(5, Duration::ZERO);
        *t.reader.text.lock().unwrap() = canary.into();
        shown(&t).await;
        t.p.hold().unwrap();
        advance(60_000).await;
        t.p.resume().unwrap();
        advance(1000).await;
        settle().await;
        let json = serde_json::to_string(&*t.rec.states.lock().unwrap()).unwrap();
        assert!(!json.contains(canary), "0 times in the state events");
        t.p.pause();
        let err = serde_json::to_string(&t.p.hold().unwrap_err()).unwrap();
        assert!(!err.contains(canary));
    }

    /// AC-039-90 / 91 for the code itself: the pipeline module writes no file and its
    /// log lines carry no screen text. (A runtime check of the data folder is part of
    /// the manual checklist; the pipeline has no file API to exercise.)
    #[test]
    fn ac_039_91_pipeline_code_writes_no_file_and_logs_no_screen_text() {
        for (name, src) in [
            ("runner.rs", include_str!("runner.rs")),
            ("hold.rs", include_str!("../hold.rs")),
        ] {
            let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
            for banned in ["std::fs", "fs::write", "File::create", "OpenOptions"] {
                assert!(!prod.contains(banned), "{name}: {banned}");
            }
            for line in prod
                .lines()
                .filter(|l| l.contains("eprintln!") || l.contains("tracing::"))
            {
                assert!(
                    !line.contains("text") && !line.contains("translation"),
                    "{name}: log line carries text: {line}"
                );
            }
        }
    }

    /// What the last state event said is what the pipeline is (no stale `Held`
    /// after a pause, no loop without `running`).
    fn assert_consistent(t: &T, label: &str) {
        let last = t.rec.states.lock().unwrap().last().cloned().unwrap();
        let now = t.p.state();
        assert_eq!(last.status, now.status, "{label}: last event vs state");
        assert_eq!(
            now.running,
            t.p.lock().run.is_some(),
            "{label}: running flag"
        );
        if now.status == Status::Held {
            assert!(!now.running, "{label}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_33_hold_racing_pause_never_leaves_held_after_paused() {
        for round in 0..40 {
            let t = setup(5, Duration::ZERO);
            shown(&t).await;
            let (a, b) = (t.p.clone(), t.p.clone());
            let h1 = std::thread::spawn(move || {
                let _ = a.hold();
            });
            let h2 = std::thread::spawn(move || b.pause());
            h1.join().unwrap();
            h2.join().unwrap();
            assert_consistent(&t, &format!("round {round}"));
            // Either order ends in a legal state; a `Held` can only be the freeze that came first.
            let st = t.p.state().status;
            assert!(matches!(st, Status::Held | Status::Paused), "{st:?}");
            t.p.pause();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_30_hold_racing_start_keeps_one_loop() {
        for round in 0..40 {
            let t = setup(5, Duration::ZERO);
            shown(&t).await;
            let (a, b) = (t.p.clone(), t.p.clone());
            let h1 = std::thread::spawn(move || {
                let _ = a.hold();
            });
            let rt = tokio::runtime::Handle::current();
            let h2 = std::thread::spawn(move || {
                let _enter = rt.enter(); // `start` / release spawn the loop
                let _ = b.start();
            });
            h1.join().unwrap();
            h2.join().unwrap();
            assert_consistent(&t, &format!("round {round}"));
            t.p.pause();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_32_no_job_is_created_after_the_loop_was_cancelled() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        let run = t.p.lock().run.clone().unwrap();
        let before = t.p.lock().next_job;
        t.p.hold().unwrap();
        assert!(run.is_cancelled());
        assert!(
            t.p.new_job_if_running(&run).is_none(),
            "no job for a held loop"
        );
        assert_eq!(t.p.lock().next_job, before);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_039_72_start_while_held_releases_the_hold_and_clears_its_leftovers() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        assert!(t.p.lock().held_fp.is_some());
        t.p.start().unwrap();
        {
            let g = t.p.lock();
            assert!(g.held_fp.is_none() && g.shown.is_none());
            assert_eq!(g.state.status, Status::Watching);
        }
        advance(1500).await;
        settle().await;
        assert_eq!(t.p.state().status, Status::Watching);
        t.p.pause();
    }

    // ------------------------------------------------------------ SPEC-040

    fn ocr_only_on(t: &T, on: bool) {
        t.env.ocr_only.store(on, Ordering::SeqCst);
    }

    /// Shows `n` different frames, one after the other.
    async fn frames(t: &T, n: u64, first_seed: u64) {
        for i in 0..n {
            *t.cap.seed.lock().unwrap() = first_seed + i;
            advance(1000).await;
            settle().await;
        }
    }

    fn statuses(t: &T) -> Vec<Status> {
        t.rec
            .states
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.status)
            .collect()
    }

    fn translate_events(t: &T) -> usize {
        t.rec.chunks.load(Ordering::SeqCst) as usize
            + t.rec.done.lock().unwrap().len()
            + t.rec.blocks.lock().unwrap().len()
            + t.rec.block_chunks.lock().unwrap().len()
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_11_a_stable_frame_emits_ocr_only_and_never_translates() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        let ocr = t.rec.ocr.lock().unwrap().clone();
        assert_eq!(ocr.len(), 1);
        assert!(ocr[0].ocr_only);
        assert_eq!(ocr[0].text, "こんにちは");
        assert_eq!(translate_events(&t), 0, "no chunk / block / done");
        let json = serde_json::to_value(&ocr[0]).unwrap();
        assert_eq!(json["ocr_only"], true);
        // watching → ocr → watching, never `translating`.
        let seen = statuses(&t);
        assert!(seen.contains(&Status::Ocr), "{seen:?}");
        assert!(!seen.contains(&Status::Translating), "{seen:?}");
        assert_eq!(*seen.last().unwrap(), Status::Watching);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_12_twenty_frames_never_call_the_translator_or_warm_it_up() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        settle().await;
        assert_eq!(t.tr.warmed.load(Ordering::SeqCst), 0, "no warm-up at start");
        frames(&t, 20, 10).await;
        assert_eq!(t.rec.ocr.lock().unwrap().len(), 20);
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0, "0 translate calls");
        assert_eq!(t.tr.warmed.load(Ordering::SeqCst), 0, "0 warm-ups");
        // The sidecar is only ever started by the translator: 0 calls = 0 starts.
        assert!(t.tr.forgot.lock().unwrap().is_empty());
        t.p.pause();
    }

    /// AC-040-13: the llama sidecar is only ever started by the translator
    /// (`run` / `warm_up`); the pipeline never reaches it in "read text only", from
    /// the first start on. Unloading by idling (SPEC-021) is the engine's own job.
    #[tokio::test(start_paused = true)]
    async fn ac_040_13_no_sidecar_is_started_from_the_first_start_to_the_twentieth_frame() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        settle().await;
        frames(&t, 20, 300).await;
        t.p.hold().unwrap();
        t.p.resume().unwrap();
        frames(&t, 1, 330).await;
        assert_eq!(
            (
                t.tr.started.load(Ordering::SeqCst),
                t.tr.warmed.load(Ordering::SeqCst)
            ),
            (0, 0),
            "0 model runs, 0 warm-ups = 0 sidecar starts"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_14_the_language_is_still_detected_as_in_translate_mode() {
        let sources = |on: bool| async move {
            let t = setup(5, Duration::ZERO);
            ocr_only_on(&t, on);
            t.p.start().unwrap();
            frames(&t, 5, 20).await;
            t.p.pause();
            let o = t.rec.ocr.lock().unwrap().clone();
            o.into_iter().map(|e| e.source).collect::<Vec<_>>()
        };
        let (a, b) = (sources(false).await, sources(true).await);
        assert_eq!(a.len(), 5);
        assert_eq!(a, b);
        assert!(b.iter().all(|s| *s == Some(Lang::Ja)));
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_15_unchanged_content_is_read_once() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(10_000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), 1);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_16_and_18_no_frame_memory_no_translation_memory_no_history() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        // 20 frames, every second one repeats the one before it.
        for i in 0..10u64 {
            for seed in [30 + i, 40 + i] {
                *t.cap.seed.lock().unwrap() = seed;
                advance(1000).await;
                settle().await;
            }
        }
        assert_eq!(t.rec.ocr.lock().unwrap().len(), 20);
        let (len, compares) = {
            let g = t.p.lock();
            (g.frames.len(), g.frames.compares())
        };
        assert_eq!(
            (len, compares),
            (0, 0),
            "frame memory: no insert, no lookup"
        );
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0, "translation memory");
        assert!(
            t.rec.finished.lock().unwrap().is_empty(),
            "AC-040-18: no history"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_17_a_frame_of_the_translate_mode_is_read_again_in_ocr_only() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        frames(&t, 1, 50).await; // frame K, translated and remembered
        frames(&t, 1, 51).await;
        assert_eq!(t.rec.done.lock().unwrap().len(), 2);
        assert_eq!(t.p.lock().frames.len(), 2);
        ocr_only_on(&t, true);
        t.p.ocr_only_changed().unwrap();
        let reads = t.reader.calls.load(Ordering::SeqCst);
        let dones = t.rec.done.lock().unwrap().len();
        frames(&t, 1, 50).await; // frame K comes back
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), reads + 1, "OCR ran");
        assert_eq!(
            t.rec.done.lock().unwrap().len(),
            dones,
            "no stored translation"
        );
        let last = t.rec.ocr.lock().unwrap().last().cloned().unwrap();
        assert!(last.ocr_only);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_06_switching_on_cancels_the_running_job_and_shows_the_original() {
        let t = setup(5, Duration::from_secs(5));
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.p.state().status, Status::Translating);
        ocr_only_on(&t, true);
        t.p.ocr_only_changed().unwrap();
        let ocr = t.rec.ocr.lock().unwrap().clone();
        assert_eq!(ocr.len(), 2, "the shown result is announced again");
        let (first, second) = (&ocr[0], &ocr[1]);
        assert!(!first.ocr_only && second.ocr_only);
        assert!(second.job_id > first.job_id);
        assert_eq!(second.text, first.text);
        let (chunks, dones) = (
            t.rec.chunks.load(Ordering::SeqCst),
            t.rec.done.lock().unwrap().len(),
        );
        advance(10_000).await;
        settle().await;
        assert_eq!(t.rec.chunks.load(Ordering::SeqCst), chunks, "0 chunk after");
        assert_eq!(t.rec.done.lock().unwrap().len(), dones, "0 done after");
        assert_eq!(t.p.state().status, Status::Watching);
        assert!(t.p.is_running(), "no new Bắt đầu needed");
        // The loop goes on in the new mode.
        let reads = t.reader.calls.load(Ordering::SeqCst);
        frames(&t, 1, 60).await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), reads + 1);
        assert!(t.rec.ocr.lock().unwrap().last().unwrap().ocr_only);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_30_re_announced_results_keep_the_original_line_breaks() {
        let t = setup(5, Duration::ZERO);
        *t.reader.text.lock().unwrap() = "猫が|好きです".into();
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        let first = t.rec.ocr.lock().unwrap().last().unwrap().clone();
        assert_eq!(first.original.as_deref(), Some("猫が\n好きです"));
        assert!(t.p.retranslate());
        settle().await;
        let again = t.rec.ocr.lock().unwrap().last().unwrap().clone();
        assert!(again.job_id > first.job_id);
        assert_eq!(again.original.as_deref(), Some("猫が\n好きです"));
        ocr_only_on(&t, true);
        t.p.ocr_only_changed().unwrap();
        let shown = t.rec.ocr.lock().unwrap().last().unwrap().clone();
        assert!(shown.ocr_only);
        assert_eq!(shown.original.as_deref(), Some("猫が\n好きです"));
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_07_switching_off_translates_the_shown_text_once() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        ocr_only_on(&t, false);
        t.p.ocr_only_changed().unwrap();
        advance(300).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 1, "one re-translate");
        assert_eq!(t.rec.done.lock().unwrap().len(), 1);
        let ocr = t.rec.ocr.lock().unwrap().clone();
        assert!(ocr[0].ocr_only && !ocr.last().unwrap().ocr_only);
        advance(5000).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 1, "not again");
        t.p.pause();
    }

    /// AC-003-19: a new source the OCR cannot read pauses a running loop with the
    /// reason; a source that is fine leaves it running; idle does nothing.
    #[tokio::test(start_paused = true)]
    async fn ac_003_19_source_changed_to_an_unreadable_language_pauses_with_the_reason() {
        let t = setup(5, Duration::ZERO);
        assert!(t.p.source_changed().is_ok(), "idle: nothing to do");
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(t.p.source_changed().is_ok(), "readable: keeps running");
        assert!(t.p.is_running());
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "ocr_unreadable_ja",
            message: "no OCR engine can read Japanese".into(),
        });
        let reads = t.reader.calls.load(Ordering::SeqCst);
        let err = t.p.source_changed().unwrap_err();
        assert_eq!(err.reason, "ocr_unreadable_ja");
        let st = t.p.state();
        assert_eq!(st.status, Status::Paused);
        assert_eq!(st.reason.as_deref(), Some("ocr_unreadable_ja"));
        advance(1000).await;
        settle().await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), reads, "no more OCR");
    }

    /// AC-003-19: resume re-runs the preflight, so the same reason refuses it.
    #[tokio::test(start_paused = true)]
    async fn ac_003_19_resume_is_refused_with_the_unreadable_reason() {
        let t = setup(5, Duration::ZERO);
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "ocr_unreadable_vi",
            message: "no OCR engine can read Vietnamese".into(),
        });
        let err = t.p.start().unwrap_err();
        assert_eq!(err.reason, "ocr_unreadable_vi");
        assert!(!t.p.is_running());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_07_switching_off_without_a_model_pauses_with_the_reason() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        ocr_only_on(&t, false);
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "missing_translate_model",
            message: "no translation model installed".into(),
        });
        let err = t.p.ocr_only_changed().unwrap_err();
        assert_eq!(err.reason, "missing_translate_model");
        let st = t.p.state();
        assert_eq!(st.status, Status::Paused);
        assert_eq!(st.reason.as_deref(), Some("missing_translate_model"));
        assert!(!st.running);
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_42_switching_on_while_frozen_releases_and_keeps_reading() {
        let t = setup(5, Duration::ZERO);
        shown(&t).await;
        t.p.hold().unwrap();
        assert!(t.p.is_held());
        ocr_only_on(&t, true);
        t.p.ocr_only_changed().unwrap();
        assert!(!t.p.is_held());
        assert!(t.p.is_running());
        let reads = t.reader.calls.load(Ordering::SeqCst);
        frames(&t, 1, 70).await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), reads + 1);
        assert!(t.rec.ocr.lock().unwrap().last().unwrap().ocr_only);
        assert_eq!(
            t.tr.started.load(Ordering::SeqCst),
            1,
            "only the first result"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_41_a_frozen_original_is_never_translated_on_changes() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(t.p.can_hold(), "the original on screen can be frozen");
        t.p.hold().unwrap();
        let (cap, reads, _) = counts(&t);
        t.tr.fp.store(9, Ordering::SeqCst); // a new context / model / glossary
        assert!(!t.p.retranslate_after_params_change());
        assert!(!t.p.retranslate_if_held_changed());
        advance(1000).await;
        settle().await;
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0, "0 translation");
        assert_eq!(counts(&t), (cap, reads, 0), "and nothing was captured");
        assert_eq!(t.p.state().status, Status::Held);
        // Dịch tiếp: reading goes on.
        t.p.resume().unwrap();
        frames(&t, 1, 80).await;
        assert_eq!(t.reader.calls.load(Ordering::SeqCst), reads + 1);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_43_retranslate_does_nothing_in_ocr_only() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        assert!(!t.p.retranslate());
        assert_eq!(t.tr.started.load(Ordering::SeqCst), 0);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_24_a_table_keeps_one_cell_per_line_like_translate_mode() {
        let grid = "A1\nB1\nC1\nA2\nB2\nC2\nA3\nB3\nC3";
        let text_of = |on: bool| async move {
            let t = setup(5, Duration::ZERO);
            *t.reader.text.lock().unwrap() = grid.into();
            ocr_only_on(&t, on);
            t.p.start().unwrap();
            advance(1000).await;
            settle().await;
            t.p.pause();
            let o = t.rec.ocr.lock().unwrap().clone();
            o[0].text.clone()
        };
        let (translating, reading) = (text_of(false).await, text_of(true).await);
        assert_eq!(reading, grid);
        assert_eq!(reading, translating);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_55_same_fixture_gives_the_same_original_in_both_modes() {
        let run = |on: bool| async move {
            let t = setup(5, Duration::ZERO);
            *t.reader.text.lock().unwrap() = "猫が\n好きです".into();
            ocr_only_on(&t, on);
            t.p.start().unwrap();
            advance(1000).await;
            settle().await;
            t.p.pause();
            let o = t.rec.ocr.lock().unwrap().clone();
            (o[0].text.clone(), o[0].source)
        };
        assert_eq!(run(false).await, run(true).await);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_53_a_refused_permission_takes_the_permission_route() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "permission_denied",
            message: "screen recording permission is not granted".into(),
        });
        let e = t.p.start().unwrap_err();
        assert_eq!(e.reason, "permission_denied");
        let st = t.p.state();
        assert_eq!(
            (st.status, st.reason.as_deref()),
            (Status::Error, Some("permission_denied"))
        );
        assert!(!t.p.is_running());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_54_a_failing_ocr_is_reported_once_and_never_panics() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        *t.reader.fail.lock().unwrap() = true;
        t.p.start().unwrap();
        frames(&t, 3, 90).await;
        let errors: Vec<_> = t
            .rec
            .states
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.status == Status::Error)
            .cloned()
            .collect();
        assert_eq!(errors.len(), 1, "reported once");
        assert_eq!(errors[0].reason.as_deref(), Some("ocr_failed"));
        assert!(t.p.is_running());
        *t.reader.fail.lock().unwrap() = false;
        frames(&t, 1, 95).await;
        assert!(t.rec.ocr.lock().unwrap().last().unwrap().ocr_only);
        assert_eq!(t.p.state().status, Status::Watching);
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn nfr_040_01_the_original_shows_within_period_plus_debounce() {
        for fps in [1u32, 3, 10] {
            for d in [100u32, 300, 2000] {
                let t = setup_with(fps, d);
                ocr_only_on(&t, true);
                let p = 1000 / fps as u64;
                t.p.start().unwrap();
                advance_fine(p + d as u64 + 150).await;
                assert_eq!(t.rec.ocr.lock().unwrap().len(), 1, "fps {fps} D {d}");
                let t0 = tokio::time::Instant::now();
                *t.cap.seed.lock().unwrap() = 2;
                for _ in 0..(p + d as u64 + 150) {
                    advance_fine(1).await;
                    if t.rec.ocr.lock().unwrap().len() == 2 {
                        break;
                    }
                }
                assert_eq!(t.rec.ocr.lock().unwrap().len(), 2, "fps {fps} D {d}");
                let cost = ms(t0, tokio::time::Instant::now());
                assert!(
                    cost <= (p + d as u64 + 20) as i64 + 1,
                    "fps {fps} D {d}: {cost} ms"
                );
                t.p.pause();
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_50_nothing_private_in_states_or_errors() {
        let canary = "CHI_DOC_CHU_MOI_日本語_840";
        let t = setup(5, Duration::ZERO);
        *t.reader.text.lock().unwrap() = canary.into();
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        frames(&t, 10, 100).await;
        t.p.hold().unwrap();
        t.p.resume().unwrap();
        frames(&t, 1, 120).await;
        let json = serde_json::to_string(&*t.rec.states.lock().unwrap()).unwrap();
        assert!(!json.contains(canary), "0 times in the state events");
        t.p.pause();
        let err = serde_json::to_string(&t.p.hold().unwrap_err()).unwrap();
        assert!(!err.contains(canary));
    }

    /// AC-040-51 as far as the pipeline can show it: it holds no data folder and no
    /// file API, so "no file written" means no memory writes: the frame memory stays
    /// empty, the translator is never asked to remember or forget, no history entry.
    /// The data-folder snapshot of the app is in the manual checklist.
    #[tokio::test(start_paused = true)]
    async fn ac_040_51_twenty_frames_write_nothing_anywhere() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        frames(&t, 20, 200).await;
        t.p.pause();
        assert_eq!(t.p.lock().frames.len(), 0, "frame memory");
        assert!(t.tr.forgot.lock().unwrap().is_empty());
        assert_eq!(
            t.tr.started.load(Ordering::SeqCst),
            0,
            "no translation to store"
        );
        assert!(t.rec.finished.lock().unwrap().is_empty(), "history hook");
        let src = include_str!("runner.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        for banned in ["std::fs", "fs::write", "File::create", "OpenOptions"] {
            assert!(!prod.contains(banned), "{banned}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_07_switching_off_while_frozen_without_a_model_pauses_with_the_reason() {
        let t = setup(5, Duration::ZERO);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        t.p.hold().unwrap();
        ocr_only_on(&t, false);
        *t.env.preflight.lock().unwrap() = Err(StartError {
            reason: "missing_translate_model",
            message: "no translation model installed".into(),
        });
        let err = t.p.ocr_only_changed().unwrap_err();
        assert_eq!(err.reason, "missing_translate_model");
        let st = t.p.state();
        assert_eq!(st.status, Status::Paused, "paused, not error");
        assert_eq!(st.reason.as_deref(), Some("missing_translate_model"));
        assert!(!t.p.is_running() && !t.p.is_held());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_07_switching_off_in_overlay_mode_translates_block_by_block() {
        let t = blocks_setup(DisplayMode::Overlay, &[JA0, EN2]);
        ocr_only_on(&t, true);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        let ocr = t.rec.ocr.lock().unwrap().clone();
        assert!(
            ocr[0].ocr_only && ocr[0].blocks.is_empty(),
            "nothing to draw meanwhile"
        );
        ocr_only_on(&t, false);
        t.p.ocr_only_changed().unwrap();
        advance(300).await;
        settle().await;
        let last = t.rec.ocr.lock().unwrap().last().cloned().unwrap();
        assert!(!last.ocr_only);
        assert_eq!(last.blocks.len(), 2, "the overlay gets its blocks again");
        assert_eq!(
            t.rec.blocks.lock().unwrap().len(),
            2,
            "one block event each"
        );
        t.p.pause();
    }

    #[tokio::test(start_paused = true)]
    async fn ac_040_06_switching_on_while_the_job_is_reading_does_not_cancel_it() {
        let t = setup(5, Duration::ZERO);
        t.p.start().unwrap();
        advance(1000).await;
        settle().await;
        // A newer job is at the OCR step.
        t.p.set_state(PipelineState::new(Status::Ocr));
        let (job, ocr_events) = (t.p.lock().job.clone(), t.rec.ocr.lock().unwrap().len());
        ocr_only_on(&t, true);
        t.p.ocr_only_changed().unwrap();
        assert_eq!(
            t.rec.ocr.lock().unwrap().len(),
            ocr_events,
            "nothing announced"
        );
        assert!(
            job.is_none_or(|j| !j.is_cancelled()),
            "the reading job lives"
        );
        assert_eq!(t.p.state().status, Status::Ocr);
        t.p.pause();
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
pub(crate) mod frame_tests;
