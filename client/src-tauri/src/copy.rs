//! Copy the latest original / translation to the clipboard (SPEC-005
//! AC-005-27..30), shared by the global shortcuts (SPEC-008 AC-008-24) and the
//! tray menu (SPEC-020 AC-020-25..29).
//!
//! The text never leaves this process except into the clipboard: logs carry
//! lengths only, events and notifications carry fixed messages (ADR-004,
//! AC-005-28).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::i18n::UiLang;
use crate::settings::ShortcutAction;
use crate::toast::{Notifier, ToastKind, ToastPayload};

/// Event the floating result window listens to (SPEC-005 AC-005-29).
pub const EVENT_FEEDBACK: &str = "copy://feedback";
/// Fixed error text; never contains the copied text.
/// Fixed technical text (the UI words the failure itself, `error.clipboard_failed`).
pub const CLIPBOARD_ERROR: &str = "clipboard write failed";
/// The same system notification is not sent again within this window.
pub const NOTICE_REPEAT: Duration = Duration::from_millis(3000);
const NOTICE_TITLE: &str = "FlashTransAI";

// -------------------------------------------------------------- clipboard

/// Writes plain text to the system clipboard. Tests use a fake.
pub trait Clipboard: Send + Sync {
    fn write_text(&self, text: &str) -> Result<(), String>;
}

pub struct TauriClipboard(pub AppHandle);

impl Clipboard for TauriClipboard {
    fn write_text(&self, text: &str) -> Result<(), String> {
        // The plugin's error text is dropped: only a fixed message goes on.
        self.0
            .clipboard()
            .write_text(text.to_string())
            .map_err(|_| CLIPBOARD_ERROR.to_string())
    }
}

/// Writes through `clipboard` and logs only the length (AC-005-28).
pub fn write_logged(clipboard: &dyn Clipboard, text: &str) -> Result<(), String> {
    let len = text.chars().count();
    match clipboard.write_text(text) {
        Ok(()) => {
            tracing::debug!(len, "clipboard written");
            Ok(())
        }
        Err(_) => {
            tracing::warn!(len, "clipboard write failed");
            Err(CLIPBOARD_ERROR.to_string())
        }
    }
}

/// `clipboard_write_text(text)`: the one way the UI writes the clipboard
/// (SPEC-005 Q7).
#[tauri::command]
pub async fn clipboard_write_text(
    clipboard: State<'_, Arc<dyn Clipboard>>,
    text: String,
) -> Result<(), String> {
    write_logged(clipboard.inner().as_ref(), &text)
}

// ---------------------------------------------------------- latest result

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyAvailability {
    /// An original text can be copied.
    pub source: bool,
    /// A finished translation can be copied.
    pub translation: bool,
}

#[derive(Default)]
struct Latest {
    job_id: u64,
    original: String,
    translation: Option<String>,
    /// Shown (not yet hidden after `keep_result_ms`, AC-005-14).
    visible: bool,
    /// Bumped on every OCR event; an old fade-out timer then does nothing.
    generation: u64,
    /// Newest non-empty OCR event and its `done`, to show again in a window that opens
    /// late.
    ocr: Option<crate::pipeline::runner::OcrEvent>,
    done: Option<crate::translate::engine::Done>,
    /// Translation error of the remembered job, so a late window stops "streaming".
    error: Option<(u64, String)>,
}

/// What a floating window that opened after the events needs to show the result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResultReplay {
    pub ocr: crate::pipeline::runner::OcrEvent,
    pub done: Option<crate::translate::engine::Done>,
    /// The translation of this job failed (message as the event carried it).
    pub error: Option<String>,
}

impl Latest {
    fn availability(&self) -> CopyAvailability {
        CopyAvailability {
            source: self.visible && !self.original.is_empty(),
            translation: self.visible && self.translation.is_some(),
        }
    }
}

/// The newest result the pipeline produced. Holds the text itself (so a
/// shortcut can copy it), but only the flags are ever published.
pub struct LatestResult {
    inner: Mutex<Latest>,
    tx: watch::Sender<CopyAvailability>,
}

impl LatestResult {
    pub fn new() -> Arc<Self> {
        let (tx, _) = watch::channel(CopyAvailability::default());
        Arc::new(Self {
            inner: Mutex::new(Latest::default()),
            tx,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Latest> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Fires only when a flag changes — never per streamed chunk.
    pub fn subscribe(&self) -> watch::Receiver<CopyAvailability> {
        self.tx.subscribe()
    }

    pub fn availability(&self) -> CopyAvailability {
        self.lock().availability()
    }

    /// Keeps the newest non-empty OCR event (and drops the `done` / error of the older
    /// one). An empty event (the text vanished) forgets the result: the window that
    /// already got it is fading it out, a window opened mid-fade must not bring it back.
    pub fn remember_ocr(&self, e: &crate::pipeline::runner::OcrEvent) {
        let mut g = self.lock();
        g.done = None;
        g.error = None;
        g.ocr = if e.text.is_empty() {
            None
        } else {
            Some(e.clone())
        };
    }

    /// Keeps the translation error of the remembered OCR event.
    pub fn remember_error(&self, job_id: u64, message: &str) {
        let mut g = self.lock();
        if g.ocr.as_ref().is_some_and(|o| o.job_id == job_id) {
            g.error = Some((job_id, message.to_string()));
        }
    }

    /// Keeps the `done` of the remembered OCR event.
    pub fn remember_done(&self, d: &crate::translate::engine::Done) {
        let mut g = self.lock();
        if g.ocr.as_ref().is_some_and(|o| o.job_id == d.job_id) {
            g.done = Some(d.clone());
        }
    }

    /// The result on screen, if any: the same one the copy shortcut would read.
    ///
    /// Rule: pause / stop does NOT clear it. The main Result card and the copy shortcut
    /// keep the last result after a stop, so a floating window opened while paused
    /// (tray "Show floating window", Panel mode) shows that same last result. Only an
    /// empty OCR (the text vanished, after `keep_ms`) or a removed region (no window at
    /// all: `FloatController::show()` is `false`) leaves nothing to show.
    pub fn replay(&self) -> Option<ResultReplay> {
        let g = self.lock();
        if !g.visible {
            return None;
        }
        let ocr = g.ocr.clone().filter(|o| o.job_id == g.job_id)?;
        Some(ResultReplay {
            ocr,
            done: g.done.clone().filter(|d| d.job_id == g.job_id),
            error: g
                .error
                .clone()
                .filter(|(id, _)| *id == g.job_id)
                .map(|(_, m)| m),
        })
    }

    fn publish(&self, now: CopyAvailability) {
        self.tx.send_if_modified(|cur| {
            let changed = *cur != now;
            *cur = now;
            changed
        });
    }

    /// OCR finished for job `job_id`. Non-empty text replaces the result at
    /// once (AC-005-15); empty text (the text vanished) hides it after
    /// `keep_ms` (AC-005-14, `0` = now).
    pub fn on_ocr(self: &Arc<Self>, job_id: u64, text: &str, keep_ms: u32) {
        let (now, fade_gen) = {
            let mut g = self.lock();
            g.generation += 1;
            if text.is_empty() {
                if keep_ms == 0 {
                    g.visible = false;
                }
            } else {
                g.job_id = job_id;
                g.original = text.to_string();
                g.translation = None;
                g.visible = true;
            }
            (g.availability(), g.generation)
        };
        self.publish(now);
        if text.is_empty() && keep_ms > 0 {
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(keep_ms.into())).await;
                this.hide_if_unchanged(fade_gen);
            });
        }
    }

    fn hide_if_unchanged(&self, generation: u64) {
        let now = {
            let mut g = self.lock();
            if g.generation != generation {
                return;
            }
            g.visible = false;
            g.availability()
        };
        self.publish(now);
    }

    /// Translation of job `job_id` finished (`translate://done`).
    pub fn on_done(&self, job_id: u64, text: &str) {
        let now = {
            let mut g = self.lock();
            if g.job_id != job_id {
                return;
            }
            g.translation = Some(text.to_string());
            g.availability()
        };
        self.publish(now);
    }

    fn read(&self, kind: CopyKind) -> Read {
        let g = self.lock();
        if !g.visible {
            return Read::Nothing;
        }
        match kind {
            CopyKind::Source if g.original.is_empty() => Read::Nothing,
            CopyKind::Source => Read::Text(g.original.clone()),
            CopyKind::Translation => match &g.translation {
                Some(t) => Read::Text(t.clone()),
                None if g.original.is_empty() => Read::Nothing,
                None => Read::NotDone,
            },
        }
    }
}

enum Read {
    Text(String),
    Nothing,
    NotDone,
}

// ------------------------------------------------------------- copy_current

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
    Source,
    Translation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    /// No result, or it is already hidden.
    NothingToCopy,
    /// `Translation` asked while the translation is still streaming.
    NotDone,
    /// `Translation` asked in "read text only" mode: nothing is written
    /// (SPEC-040 AC-040-32).
    OcrOnly,
    Failed,
}

/// Writes the newest original / translation to the clipboard, exactly once on
/// success and not at all otherwise (AC-005-27, AC-005-30).
pub fn copy_current(
    kind: CopyKind,
    latest: &LatestResult,
    clipboard: &dyn Clipboard,
) -> CopyOutcome {
    match latest.read(kind) {
        Read::Nothing => CopyOutcome::NothingToCopy,
        Read::NotDone => CopyOutcome::NotDone,
        Read::Text(t) => match write_logged(clipboard, &t) {
            Ok(()) => CopyOutcome::Copied,
            Err(_) => CopyOutcome::Failed,
        },
    }
}

/// Which copy a shortcut action stands for.
pub fn kind_of(action: ShortcutAction) -> Option<CopyKind> {
    match action {
        ShortcutAction::CopySource => Some(CopyKind::Source),
        ShortcutAction::CopyTranslation => Some(CopyKind::Translation),
        _ => None,
    }
}

// ----------------------------------------------------------------- feedback

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Floating result window (event to the window).
    Float,
    /// Toast in the main window.
    Toast,
    /// System notification.
    System,
}

/// AC-005-29: exactly one channel, in this order of preference.
pub fn feedback_channel(float_visible: bool, main_visible: bool) -> Channel {
    if float_visible {
        Channel::Float
    } else if main_visible {
        Channel::Toast
    } else {
        Channel::System
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feedback {
    pub channel: Channel,
    pub toast_kind: ToastKind,
    /// Toast code (`toast.<code>` / `error.<code>`), never the copied text.
    pub code: &'static str,
    /// Payload value of `copy://feedback`.
    pub outcome: &'static str,
}

/// Pure: what to say and where.
pub fn plan_feedback(
    kind: CopyKind,
    outcome: CopyOutcome,
    float_visible: bool,
    main_visible: bool,
) -> Feedback {
    let (toast_kind, code, tag) = match (outcome, kind) {
        (CopyOutcome::Copied, CopyKind::Source) => {
            (ToastKind::Success, "copied_source", "copied_source")
        }
        (CopyOutcome::Copied, CopyKind::Translation) => (
            ToastKind::Success,
            "copied_translation",
            "copied_translation",
        ),
        (CopyOutcome::NothingToCopy, CopyKind::Source) => {
            (ToastKind::Info, "nothing_source", "nothing_source")
        }
        (CopyOutcome::NothingToCopy, CopyKind::Translation) => (
            ToastKind::Info,
            "nothing_translation",
            "nothing_translation",
        ),
        (CopyOutcome::NotDone, _) => (ToastKind::Info, "not_done", "not_done"),
        (CopyOutcome::OcrOnly, _) => (ToastKind::Info, "ocr_only_copy", "ocr_only"),
        (CopyOutcome::Failed, _) => (ToastKind::Error, "clipboard_failed", "failed"),
    };
    Feedback {
        channel: feedback_channel(float_visible, main_visible),
        toast_kind,
        code,
        outcome: tag,
    }
}

/// Payload of `copy://feedback`: only the outcome tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeedbackPayload {
    pub outcome: &'static str,
}

/// Where feedback goes. Tauri implementation: [`TauriFeedback`].
pub trait FeedbackUi: Send + Sync {
    fn float_visible(&self) -> bool;
    fn main_visible(&self) -> bool;
    /// `copy://feedback` to the floating window only.
    fn emit_float(&self, payload: &FeedbackPayload);
    /// `toast://show` in the main window.
    fn toast(&self, payload: &ToastPayload);
    /// Language of the text of system notifications (SPEC-030).
    fn lang(&self) -> UiLang {
        UiLang::Vi
    }
}

pub struct TauriFeedback {
    pub app: AppHandle,
    pub float: Arc<crate::float_window::FloatController>,
}

impl FeedbackUi for TauriFeedback {
    fn float_visible(&self) -> bool {
        self.float.is_visible()
    }
    fn main_visible(&self) -> bool {
        crate::toast::main_visible(&self.app)
    }
    fn emit_float(&self, payload: &FeedbackPayload) {
        let _ = self
            .app
            .emit_to(crate::float_window::FLOAT_LABEL, EVENT_FEEDBACK, payload);
    }
    fn toast(&self, payload: &ToastPayload) {
        crate::toast::emit(&self.app, payload);
    }
    fn lang(&self) -> UiLang {
        crate::window_titles::current_lang(&self.app)
    }
}

/// Everything a shortcut or a tray item needs to copy and tell the user.
pub struct CopyService {
    latest: Arc<LatestResult>,
    clipboard: Arc<dyn Clipboard>,
    ui: Arc<dyn FeedbackUi>,
    notifier: Arc<dyn Notifier>,
    /// Key `copy` of the system-notification dedupe (AC-005-29).
    last_notice: Mutex<Option<(&'static str, Instant)>>,
    /// "Read text only" is on (SPEC-040): there is no translation to copy.
    ocr_only: Option<OcrOnlyFlag>,
}

/// Live value of `translate.ocr_only`.
pub type OcrOnlyFlag = Arc<dyn Fn() -> bool + Send + Sync>;

impl CopyService {
    pub fn new(
        latest: Arc<LatestResult>,
        clipboard: Arc<dyn Clipboard>,
        ui: Arc<dyn FeedbackUi>,
        notifier: Arc<dyn Notifier>,
    ) -> Self {
        Self {
            latest,
            clipboard,
            ui,
            notifier,
            last_notice: Mutex::new(None),
            ocr_only: None,
        }
    }

    /// Tells the service where to read `translate.ocr_only` (SPEC-040).
    pub fn with_ocr_only(mut self, flag: OcrOnlyFlag) -> Self {
        self.ocr_only = Some(flag);
        self
    }

    pub fn latest(&self) -> &Arc<LatestResult> {
        &self.latest
    }

    /// Copies and reports through the right channel. Never shows the main
    /// window (AC-005-27).
    pub fn run(&self, kind: CopyKind) -> CopyOutcome {
        let ocr_only = self.ocr_only.as_ref().is_some_and(|f| f());
        let outcome = if ocr_only && kind == CopyKind::Translation {
            CopyOutcome::OcrOnly // AC-040-32: the clipboard stays untouched
        } else {
            copy_current(kind, &self.latest, self.clipboard.as_ref())
        };
        let fb = plan_feedback(
            kind,
            outcome,
            self.ui.float_visible(),
            self.ui.main_visible(),
        );
        match fb.channel {
            Channel::Float => self.ui.emit_float(&FeedbackPayload {
                outcome: fb.outcome,
            }),
            Channel::Toast => self.ui.toast(&ToastPayload::new(fb.toast_kind, fb.code)),
            Channel::System => self.notify_once(fb.code),
        }
        outcome
    }

    /// A copy shortcut was pressed (AC-008-24). `false` = not a copy action.
    pub fn on_shortcut(&self, action: ShortcutAction) -> bool {
        match kind_of(action) {
            Some(kind) => {
                self.run(kind);
                true
            }
            None => false,
        }
    }

    fn notify_once(&self, code: &'static str) {
        let message = crate::toast::toast_text(self.ui.lang(), code, &[]);
        let now = Instant::now();
        {
            let mut last = self.last_notice.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((c, at)) = *last
                && c == code
                && now.duration_since(at) < NOTICE_REPEAT
            {
                return;
            }
            *last = Some((code, now));
        }
        self.notifier.notify(NOTICE_TITLE, &message);
    }
}

/// Convenience for adapters that only hold an `AppHandle`.
pub fn service(app: &AppHandle) -> Option<Arc<CopyService>> {
    app.try_state::<Arc<CopyService>>()
        .map(|s| s.inner().clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn ac_005_15_flas_212_replay_gives_the_visible_result_to_a_late_window() {
        use crate::lang::Lang;
        use crate::pipeline::runner::OcrEvent;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _g = rt.enter();
        let latest = LatestResult::new();
        assert!(latest.replay().is_none(), "nothing yet");
        let e = OcrEvent {
            job_id: 3,
            text: "原文".into(),
            source: Some(Lang::Ja),
            target: Lang::Vi,
            ms: 4,
            blocks: vec![],
            ocr_only: true,
            original: None,
        };
        latest.remember_ocr(&e);
        latest.on_ocr(3, &e.text, 1500);
        let r = latest.replay().expect("result on screen");
        assert_eq!(r.ocr.text, "原文");
        assert!(r.ocr.ocr_only && r.done.is_none());
        // The text vanishes and the keep time is over: nothing to show.
        latest.remember_ocr(&OcrEvent {
            text: String::new(),
            ..e.clone()
        });
        latest.on_ocr(4, "", 0);
        assert!(latest.replay().is_none());
    }

    fn ocr_event(job_id: u64, text: &str) -> crate::pipeline::runner::OcrEvent {
        crate::pipeline::runner::OcrEvent {
            job_id,
            text: text.into(),
            source: Some(crate::lang::Lang::Ja),
            target: crate::lang::Lang::Vi,
            ms: 4,
            blocks: vec![],
            ocr_only: false,
            original: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_005_14_flas_212_replay_is_empty_while_the_vanished_text_fades() {
        let latest = LatestResult::new();
        let e = ocr_event(3, "原文");
        latest.remember_ocr(&e);
        latest.on_ocr(3, &e.text, 1500);
        assert!(latest.replay().is_some());
        // The text vanishes; the keep time (fade) has not ended yet.
        let gone = ocr_event(4, "");
        latest.remember_ocr(&gone);
        latest.on_ocr(4, "", 1500);
        assert!(
            latest.availability().source,
            "copy still works during the fade"
        );
        assert!(
            latest.replay().is_none(),
            "a window opened mid-fade shows nothing"
        );
        // New text brings the replay back.
        let e2 = ocr_event(5, "新");
        latest.remember_ocr(&e2);
        latest.on_ocr(5, &e2.text, 1500);
        assert_eq!(latest.replay().map(|r| r.ocr.job_id), Some(5));
    }

    #[test]
    fn ac_005_15_flas_212_replay_keeps_the_last_result_after_pause() {
        // `Translation::pause` never touches `LatestResult`: replay is what it was.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _g = rt.enter();
        let latest = LatestResult::new();
        let e = ocr_event(3, "原文");
        latest.remember_ocr(&e);
        latest.on_ocr(3, &e.text, 1500);
        let before = latest.replay();
        assert!(before.is_some());
        // (pause = pipeline stop + float/overlay hide; no call reaches `latest`)
        assert_eq!(latest.replay(), before);
        assert!(latest.availability().source, "copy keeps working too");
    }

    #[test]
    fn ac_005_15_flas_212_replay_carries_the_translation_error() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _g = rt.enter();
        let latest = LatestResult::new();
        let e = ocr_event(3, "原文");
        latest.remember_ocr(&e);
        latest.on_ocr(3, &e.text, 0);
        latest.remember_error(2, "old job"); // another job: ignored
        assert!(latest.replay().is_some_and(|r| r.error.is_none()));
        latest.remember_error(3, "boom");
        assert_eq!(latest.replay().and_then(|r| r.error), Some("boom".into()));
        // A new result clears the error.
        let e2 = ocr_event(4, "新");
        latest.remember_ocr(&e2);
        latest.on_ocr(4, &e2.text, 0);
        assert!(latest.replay().is_some_and(|r| r.error.is_none()));
    }

    #[derive(Default)]
    struct FakeClipboard {
        writes: Mutex<Vec<String>>,
        fail: bool,
    }
    impl Clipboard for FakeClipboard {
        fn write_text(&self, text: &str) -> Result<(), String> {
            if self.fail {
                return Err(format!("os says no about {text}"));
            }
            self.writes.lock().unwrap().push(text.to_string());
            Ok(())
        }
    }
    impl FakeClipboard {
        fn writes(&self) -> Vec<String> {
            self.writes.lock().unwrap().clone()
        }
    }

    #[derive(Default)]
    struct FakeUi {
        float: bool,
        main: bool,
        floats: Mutex<Vec<String>>,
        toasts: Mutex<Vec<(ToastKind, String)>>,
        show_main_calls: AtomicUsize,
    }
    impl FeedbackUi for FakeUi {
        fn float_visible(&self) -> bool {
            self.float
        }
        fn main_visible(&self) -> bool {
            self.main
        }
        fn emit_float(&self, p: &FeedbackPayload) {
            self.floats
                .lock()
                .unwrap()
                .push(serde_json::to_string(p).unwrap());
        }
        fn toast(&self, p: &ToastPayload) {
            self.toasts.lock().unwrap().push((p.kind, p.code.clone()));
        }
    }

    #[derive(Default)]
    struct FakeNotifier(Mutex<Vec<(String, String)>>);
    impl Notifier for FakeNotifier {
        fn notify(&self, title: &str, body: &str) {
            self.0.lock().unwrap().push((title.into(), body.into()));
        }
    }

    struct Rig {
        latest: Arc<LatestResult>,
        clip: Arc<FakeClipboard>,
        ui: Arc<FakeUi>,
        notes: Arc<FakeNotifier>,
        svc: CopyService,
    }

    fn rig(float: bool, main: bool, fail: bool) -> Rig {
        let latest = LatestResult::new();
        let clip = Arc::new(FakeClipboard {
            fail,
            ..Default::default()
        });
        let ui = Arc::new(FakeUi {
            float,
            main,
            ..Default::default()
        });
        let notes = Arc::new(FakeNotifier::default());
        let svc = CopyService::new(latest.clone(), clip.clone(), ui.clone(), notes.clone());
        Rig {
            latest,
            clip,
            ui,
            notes,
            svc,
        }
    }

    fn with_result(r: &Rig, original: &str, translation: Option<&str>) {
        r.latest.on_ocr(1, original, 1500);
        if let Some(t) = translation {
            r.latest.on_done(1, t);
        }
    }

    #[tokio::test]
    async fn ac_005_27_shortcut_copies_newest_original_and_translation_once() {
        let r = rig(false, false, false);
        with_result(&r, "猫が\n好きです", Some("Tôi thích mèo"));
        assert!(r.svc.on_shortcut(ShortcutAction::CopySource));
        assert_eq!(r.clip.writes(), ["猫が\n好きです"]);
        assert!(r.svc.on_shortcut(ShortcutAction::CopyTranslation));
        assert_eq!(r.clip.writes(), ["猫が\n好きです", "Tôi thích mèo"]);
        assert!(!r.svc.on_shortcut(ShortcutAction::SelectRegion));
        assert_eq!(r.clip.writes().len(), 2, "not a copy action: no write");
        // The newest result wins.
        r.latest.on_ocr(2, "新しい", 1500);
        r.latest.on_done(2, "Mới");
        r.svc.run(CopyKind::Translation);
        assert_eq!(r.clip.writes().last().map(String::as_str), Some("Mới"));
        // The feedback never touches the main window.
        assert_eq!(r.ui.show_main_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn ac_005_27_old_translation_is_not_copied_for_a_new_original() {
        let r = rig(false, false, false);
        with_result(&r, "古い", Some("Cũ"));
        r.latest.on_ocr(2, "新しい", 1500); // job 2 still streaming
        assert_eq!(
            copy_current(CopyKind::Translation, &r.latest, r.clip.as_ref()),
            CopyOutcome::NotDone
        );
        // A late `done` of the old job is ignored.
        r.latest.on_done(1, "Cũ");
        assert!(!r.latest.availability().translation);
        assert!(r.clip.writes().is_empty());
    }

    #[tokio::test]
    async fn ac_005_30_nothing_or_streaming_never_writes_the_clipboard() {
        let r = rig(false, true, false);
        // No result yet.
        assert_eq!(r.svc.run(CopyKind::Source), CopyOutcome::NothingToCopy);
        assert_eq!(r.svc.run(CopyKind::Translation), CopyOutcome::NothingToCopy);
        // Streaming: the original can be copied, the translation cannot.
        r.latest.on_ocr(1, "猫", 1500);
        assert_eq!(r.svc.run(CopyKind::Translation), CopyOutcome::NotDone);
        assert_eq!(r.clip.writes().len(), 0);
        let toasts = r.ui.toasts.lock().unwrap().clone();
        assert_eq!(
            toasts,
            [
                (ToastKind::Info, "nothing_source".to_string()),
                (ToastKind::Info, "nothing_translation".to_string()),
                (ToastKind::Info, "not_done".to_string()),
            ]
        );
    }

    #[tokio::test]
    async fn ac_040_32_copy_translation_in_ocr_only_writes_nothing_and_points_to_copy_source() {
        let r = rig(false, true, false);
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let f = flag.clone();
        let svc = CopyService::new(
            r.latest.clone(),
            r.clip.clone(),
            r.ui.clone(),
            r.notes.clone(),
        )
        .with_ocr_only(Arc::new(move || f.load(Ordering::SeqCst)));
        r.latest.on_ocr(1, "猫が\n好きです", 1500);
        assert!(svc.on_shortcut(ShortcutAction::CopyTranslation));
        assert!(r.clip.writes().is_empty(), "AC-040-32: no clipboard write");
        assert_eq!(
            r.ui.toasts.lock().unwrap().clone(),
            [(ToastKind::Info, "ocr_only_copy".to_string())]
        );
        // AC-040-31: Chép gốc keeps every character, `\n` included, written once.
        assert!(svc.on_shortcut(ShortcutAction::CopySource));
        assert_eq!(r.clip.writes(), ["猫が\n好きです"]);
        // Off again: the translation path is the old one.
        flag.store(false, Ordering::SeqCst);
        assert_eq!(svc.run(CopyKind::Translation), CopyOutcome::NotDone);
    }

    /// AC-040-31: the original is written once, character for character (line
    /// breaks included).
    #[tokio::test]
    async fn ac_040_31_copy_source_in_ocr_only_writes_the_original_once_exactly() {
        let r = rig(false, true, false);
        let svc = CopyService::new(
            r.latest.clone(),
            r.clip.clone(),
            r.ui.clone(),
            r.notes.clone(),
        )
        .with_ocr_only(Arc::new(|| true));
        r.latest.on_ocr(1, "猫が\n好きです", 1500);
        assert_eq!(svc.run(CopyKind::Source), CopyOutcome::Copied);
        assert_eq!(
            r.clip.writes(),
            ["猫が\n好きです"],
            "exactly once, same bytes"
        );
        let toasts = r.ui.toasts.lock().unwrap().clone();
        assert_eq!(toasts, [(ToastKind::Success, "copied_source".to_string())]);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_005_30_hidden_result_after_keep_result_ms_cannot_be_copied() {
        let r = rig(false, true, false);
        with_result(&r, "猫", Some("Mèo"));
        assert_eq!(
            r.latest.availability(),
            CopyAvailability {
                source: true,
                translation: true
            }
        );
        r.latest.on_ocr(2, "", 1500); // text vanished
        for _ in 0..5 {
            tokio::task::yield_now().await; // timer task starts its sleep
        }
        tokio::time::advance(Duration::from_millis(1499)).await;
        tokio::task::yield_now().await;
        assert!(r.latest.availability().source, "kept for keep_result_ms");
        tokio::time::advance(Duration::from_millis(2)).await;
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert_eq!(r.latest.availability(), CopyAvailability::default());
        assert_eq!(r.svc.run(CopyKind::Source), CopyOutcome::NothingToCopy);
        assert!(r.clip.writes().is_empty());
        // keep_result_ms = 0 hides at once.
        with_result(&r, "犬", Some("Chó"));
        r.latest.on_ocr(4, "", 0);
        assert_eq!(r.latest.availability(), CopyAvailability::default());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_005_15_new_text_cancels_a_pending_fade_out() {
        let r = rig(false, true, false);
        with_result(&r, "猫", Some("Mèo"));
        r.latest.on_ocr(2, "", 1500);
        tokio::time::advance(Duration::from_millis(500)).await;
        r.latest.on_ocr(3, "犬", 1500);
        tokio::time::advance(Duration::from_millis(2000)).await;
        tokio::task::yield_now().await;
        assert!(r.latest.availability().source, "the old timer did nothing");
    }

    #[tokio::test]
    async fn ac_005_29_channel_order_float_then_toast_then_system() {
        use Channel::*;
        assert_eq!(feedback_channel(true, true), Float);
        assert_eq!(feedback_channel(true, false), Float);
        assert_eq!(feedback_channel(false, true), Toast);
        assert_eq!(feedback_channel(false, false), System);
        // Exactly one channel is used.
        for (float, main) in [(true, true), (true, false), (false, true), (false, false)] {
            let r = rig(float, main, false);
            with_result(&r, "猫", Some("Mèo"));
            r.svc.run(CopyKind::Source);
            let n = r.ui.floats.lock().unwrap().len()
                + r.ui.toasts.lock().unwrap().len()
                + r.notes.0.lock().unwrap().len();
            assert_eq!(n, 1, "float={float} main={main}");
        }
    }

    #[tokio::test]
    async fn ac_005_29_float_event_has_only_the_outcome_tag() {
        let r = rig(true, true, false);
        with_result(&r, "猫", Some("Mèo"));
        r.svc.run(CopyKind::Source);
        r.svc.run(CopyKind::Translation);
        r.latest.on_ocr(2, "犬", 1500);
        r.svc.run(CopyKind::Translation);
        assert_eq!(
            r.ui.floats.lock().unwrap().clone(),
            [
                r#"{"outcome":"copied_source"}"#,
                r#"{"outcome":"copied_translation"}"#,
                r#"{"outcome":"not_done"}"#,
            ]
        );
        assert_eq!(EVENT_FEEDBACK, "copy://feedback");
        let r = rig(true, true, false);
        r.svc.run(CopyKind::Source);
        assert_eq!(
            r.ui.floats.lock().unwrap().clone(),
            [r#"{"outcome":"nothing_source"}"#]
        );
    }

    #[tokio::test]
    async fn ac_005_29_toast_channel_kinds_and_messages() {
        let r = rig(false, true, false);
        with_result(&r, "猫", Some("Mèo"));
        r.svc.run(CopyKind::Source);
        r.svc.run(CopyKind::Translation);
        assert_eq!(
            r.ui.toasts.lock().unwrap().clone(),
            [
                (ToastKind::Success, "copied_source".to_string()),
                (ToastKind::Success, "copied_translation".to_string()),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_005_29_system_notification_once_per_3000_ms_per_message() {
        let r = rig(false, false, false);
        with_result(&r, "猫", Some("Mèo"));
        r.svc.run(CopyKind::Source);
        r.svc.run(CopyKind::Source); // repeat inside the window
        tokio::time::advance(Duration::from_millis(2999)).await;
        r.svc.run(CopyKind::Source);
        assert_eq!(r.notes.0.lock().unwrap().len(), 1);
        // A different message is independent of the first.
        r.svc.run(CopyKind::Translation);
        assert_eq!(r.notes.0.lock().unwrap().len(), 2);
        tokio::time::advance(Duration::from_millis(2)).await;
        r.svc.run(CopyKind::Source);
        let sent = r.notes.0.lock().unwrap().clone();
        assert_eq!(
            sent,
            [
                ("FlashTransAI".to_string(), "Đã chép chữ gốc".to_string()),
                ("FlashTransAI".to_string(), "Đã chép bản dịch".to_string()),
                ("FlashTransAI".to_string(), "Đã chép chữ gốc".to_string()),
            ]
        );
        assert!(r.ui.floats.lock().unwrap().is_empty());
        assert!(r.ui.toasts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn ac_005_25_clipboard_failure_is_reported_with_a_fixed_message() {
        let r = rig(false, true, true);
        with_result(&r, "bí mật", Some("secret"));
        assert_eq!(r.svc.run(CopyKind::Source), CopyOutcome::Failed);
        let toasts = r.ui.toasts.lock().unwrap().clone();
        assert_eq!(toasts, [(ToastKind::Error, "clipboard_failed".to_string())]);
        assert_eq!(
            write_logged(r.clip.as_ref(), "bí mật"),
            Err(CLIPBOARD_ERROR.to_string())
        );
    }

    // ---- AC-005-28: nothing but the length may reach logs / events -------

    /// Everything any test logged (a process-wide subscriber: scoped ones
    /// lose to callsite caching when tests run in parallel).
    static CAUGHT: Mutex<String> = Mutex::new(String::new());
    struct LogCatcher;
    struct Visit<'a>(&'a mut String);
    impl tracing::field::Visit for Visit<'_> {
        fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
            let _ = write!(self.0, "{}={v:?} ", f.name());
        }
    }
    impl tracing::Subscriber for LogCatcher {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true // trace level and up
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, e: &tracing::Event<'_>) {
            let mut out = CAUGHT.lock().unwrap_or_else(|p| p.into_inner());
            e.record(&mut Visit(&mut out));
            out.push('\n');
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[tokio::test]
    async fn ac_005_28_long_text_never_appears_in_logs_events_or_notifications() {
        let original = "あ".repeat(10_000);
        let translation = "Dịch bí mật ".repeat(900); // ~10 800 chars
        let _ = tracing::subscriber::set_global_default(LogCatcher);
        for (float, main) in [(true, false), (false, true), (false, false)] {
            let r = rig(float, main, false);
            with_result(&r, &original, Some(&translation));
            r.svc.run(CopyKind::Source);
            r.svc.run(CopyKind::Translation);
            let all = format!(
                "{:?} {:?} {:?}",
                r.ui.floats.lock().unwrap(),
                r.ui.toasts.lock().unwrap(),
                r.notes.0.lock().unwrap()
            );
            assert!(!all.contains("あああ"), "events leak the original");
            assert!(!all.contains("Dịch bí mật"), "events leak the translation");
            // The clipboard itself did get the full text.
            assert_eq!(r.clip.writes()[0].chars().count(), 10_000);
        }
        // A failing write must not log the text either.
        let r = rig(false, true, true);
        with_result(&r, &original, Some(&translation));
        r.svc.run(CopyKind::Source);
        // The command path logs the length only.
        let ok = FakeClipboard::default();
        write_logged(&ok, &original).unwrap();
        let logged = CAUGHT.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert!(
            !logged.contains("あああ"),
            "log leaks the original: {logged}"
        );
        assert!(!logged.contains("Dịch bí mật"), "log leaks the translation");
        assert!(logged.contains("len=10000"), "length is logged: {logged}");
    }

    #[test]
    fn ac_005_29_failed_copy_uses_the_error_message_on_every_channel() {
        let fb = plan_feedback(CopyKind::Source, CopyOutcome::Failed, false, true);
        assert_eq!(fb.toast_kind, ToastKind::Error);
        assert_eq!(fb.code, "clipboard_failed");
        assert_eq!(fb.outcome, "failed");
    }

    // ---- AC-020-29 support: the flags change rarely ---------------------

    #[tokio::test]
    async fn ac_020_29_availability_signal_fires_on_flag_changes_only() {
        let latest = LatestResult::new();
        let mut rx = latest.subscribe();
        let mut fired = 0;
        for i in 0..100u64 {
            latest.on_ocr(i, "猫", 1500);
            // Streaming chunks do not reach `LatestResult` at all.
            latest.on_done(i, "Mèo");
            while rx.has_changed().unwrap_or(false) {
                rx.borrow_and_update();
                fired += 1;
            }
        }
        // First result: source + translation flip; every other result flips
        // the translation flag twice (hidden while streaming, then back).
        assert!(fired <= 2 * 100 + 1, "{fired} signals for 100 results");
    }
}
