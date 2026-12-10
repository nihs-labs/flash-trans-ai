//! Saving the translation context from any window and telling the others
//! (SPEC-038 AC-038-47, 53, 60, 61, 65, 66, 68, 80; SPEC-004 AC-004-08).
//!
//! One path only: every save goes through [`ContextService::set`] (the
//! `context_set` command, the popup on the frame, a failed-save retry), so the
//! line on screen is re-translated once and `context://changed` is sent once.
//! The event carries flags only, never the text (AC-038-61, 80).

use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;

use super::context::ContextState;
use super::prompt::{family_for, uses_context};

pub const EVENT_CONTEXT_CHANGED: &str = "context://changed";
/// A save or a popup open failed; payload [`ContextFailure`] (AC-038-53, 85).
pub const EVENT_CONTEXT_FAILED: &str = "context://failed";
/// The popup opened / closed; payload [`PopupState`] (button `aria-expanded`, AC-038-29, 35).
pub const EVENT_POPUP_STATE: &str = "context://popup";

/// Why the context cannot be used (`reason` of [`ContextSupport`], AC-038-65).
pub const REASON_MODEL: &str = "model";
pub const REASON_REMOTE_PROMPT: &str = "remote_prompt";
pub const REASON_REMOTE_OFF: &str = "remote_off";
/// "Read text only" is on: nothing is translated (SPEC-040 AC-040-40).
pub const REASON_OCR_ONLY: &str = "ocr_only";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextSupport {
    pub supported: bool,
    pub reason: Option<&'static str>,
}

impl ContextSupport {
    const YES: Self = Self {
        supported: true,
        reason: None,
    };
    const fn no(reason: &'static str) -> Self {
        Self {
            supported: false,
            reason: Some(reason),
        }
    }
}

/// What translates the text (AC-038-65 table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslateBackend {
    /// "Chỉ đọc chữ" (SPEC-040): no translation, so no context.
    OcrOnly,
    /// Local model; `None` = no translation model installed yet.
    Local {
        model_id: Option<String>,
        prompt_family: Option<String>,
    },
    /// Internal AI server (SPEC-029, not built yet: nothing creates this).
    #[allow(dead_code)]
    Remote {
        prompt_style: String,
        send_context: bool,
    },
}

/// Single source of truth for "does the context apply" (AC-038-65, 67).
pub fn context_support(b: &TranslateBackend) -> ContextSupport {
    match b {
        TranslateBackend::OcrOnly => ContextSupport::no(REASON_OCR_ONLY),
        TranslateBackend::Local {
            model_id: Some(id),
            prompt_family,
        } => {
            if uses_context(family_for(id, prompt_family.as_deref())) {
                ContextSupport::YES
            } else {
                ContextSupport::no(REASON_MODEL)
            }
        }
        TranslateBackend::Local { model_id: None, .. } => ContextSupport::YES,
        TranslateBackend::Remote {
            prompt_style,
            send_context,
        } => {
            if prompt_style == "translategemma" {
                ContextSupport::no(REASON_REMOTE_PROMPT)
            } else if !send_context {
                ContextSupport::no(REASON_REMOTE_OFF)
            } else {
                ContextSupport::YES
            }
        }
    }
}

/// Payload of `context://changed`: flags only (AC-038-61).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextChanged {
    pub has_text: bool,
    pub supported: bool,
    pub reason: Option<&'static str>,
}

/// Payload of `context://failed`: only a fixed kind, no text, no path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextFailure {
    pub kind: &'static str,
}

/// Payload of `context://popup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PopupState {
    pub open: bool,
}

/// What the service needs from the app.
pub trait ContextBackend: Send + Sync {
    fn text(&self) -> String;
    fn set(&self, text: &str) -> Result<ContextState, String>;
    /// Translate the line on screen again (AC-004-08).
    fn retranslate(&self);
    fn backend(&self) -> TranslateBackend;
}

pub trait ContextEvents: Send + Sync {
    fn changed(&self, payload: &ContextChanged);
    fn failed(&self, payload: &ContextFailure);
    fn popup(&self, payload: &PopupState);
}

pub struct ContextService {
    backend: Arc<dyn ContextBackend>,
    events: Arc<dyn ContextEvents>,
    /// Text the popup could not save (kept in RAM only, AC-038-53).
    draft: Mutex<Option<String>>,
    /// Compare + save as one step, so two windows saving at once cannot both
    /// see the same "before" and announce / re-translate twice or not at all.
    set_gate: Mutex<()>,
}

impl ContextService {
    pub fn new(backend: Arc<dyn ContextBackend>, events: Arc<dyn ContextEvents>) -> Self {
        Self {
            backend,
            events,
            draft: Mutex::new(None),
            set_gate: Mutex::new(()),
        }
    }

    fn draft_lock(&self) -> MutexGuard<'_, Option<String>> {
        self.draft.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn support(&self) -> ContextSupport {
        context_support(&self.backend.backend())
    }

    fn payload(&self, has_text: bool) -> ContextChanged {
        let s = self.support();
        ContextChanged {
            has_text,
            supported: s.supported,
            reason: s.reason,
        }
    }

    /// Saves, re-translates once and announces once — only when the text
    /// really changed (AC-038-47, 60, 61).
    pub fn set(&self, text: &str) -> Result<ContextState, String> {
        let (state, changed) = {
            let _gate = self.set_gate.lock().unwrap_or_else(|p| p.into_inner());
            let before = self.backend.text();
            let state = self.backend.set(text)?;
            *self.draft_lock() = None;
            let changed = state.text != before;
            (state, changed)
        };
        if changed {
            self.backend.retranslate();
            self.events.changed(&self.payload(!state.text.is_empty()));
        }
        Ok(state)
    }

    /// The model or the remote settings changed (AC-038-66).
    pub fn announce(&self) {
        let has_text = !self.backend.text().is_empty();
        self.events.changed(&self.payload(has_text));
    }

    /// Save of the popup text on close (focus lost, region changed, shortcut).
    /// A failure keeps the text as a draft and tells the button (AC-038-53).
    pub fn save_from_popup(&self, text: &str) -> bool {
        match self.set(text) {
            Ok(_) => true,
            Err(_) => {
                *self.draft_lock() = Some(text.to_string());
                self.events.failed(&ContextFailure { kind: "save" });
                false
            }
        }
    }

    pub fn draft(&self) -> Option<String> {
        self.draft_lock().clone()
    }

    /// The user cancelled: the unsaved draft is dropped (AC-038-45).
    pub fn discard_draft(&self) {
        *self.draft_lock() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::translate::context::ContextStore;

    const BAIT: &str = "NGU_CANH_MOI_日本語_838";

    struct Real {
        store: ContextStore,
        retranslates: AtomicUsize,
        backend: Mutex<TranslateBackend>,
        fail: Mutex<bool>,
        _dir: tempfile::TempDir,
    }

    fn local(id: Option<&str>) -> TranslateBackend {
        TranslateBackend::Local {
            model_id: id.map(str::to_string),
            prompt_family: None,
        }
    }

    impl ContextBackend for Real {
        fn text(&self) -> String {
            self.store.text()
        }
        fn set(&self, text: &str) -> Result<ContextState, String> {
            if *self.fail.lock().unwrap() {
                return Err("không ghi được".into());
            }
            self.store.set(text).map_err(|e| e.to_string())
        }
        fn retranslate(&self) {
            self.retranslates.fetch_add(1, Ordering::SeqCst);
        }
        fn backend(&self) -> TranslateBackend {
            self.backend.lock().unwrap().clone()
        }
    }

    #[derive(Default)]
    struct Rec {
        changed: Mutex<Vec<ContextChanged>>,
        failed: Mutex<Vec<ContextFailure>>,
    }

    impl ContextEvents for Rec {
        fn changed(&self, p: &ContextChanged) {
            self.changed.lock().unwrap().push(p.clone());
        }
        fn failed(&self, p: &ContextFailure) {
            self.failed.lock().unwrap().push(p.clone());
        }
        fn popup(&self, _: &PopupState) {}
    }

    fn setup() -> (ContextService, Arc<Real>, Arc<Rec>) {
        let dir = tempfile::TempDir::new().unwrap();
        let real = Arc::new(Real {
            store: ContextStore::open(dir.path().join("ctx.json")),
            retranslates: AtomicUsize::new(0),
            backend: Mutex::new(local(Some("qwen3-4b"))),
            fail: Mutex::new(false),
            _dir: dir,
        });
        let rec = Arc::new(Rec::default());
        (ContextService::new(real.clone(), rec.clone()), real, rec)
    }

    #[test]
    fn ac_038_60_saving_a_new_text_retranslates_exactly_once() {
        let (svc, real, _) = setup();
        svc.set("A").unwrap();
        let n = real.retranslates.load(Ordering::SeqCst);
        svc.set("B").unwrap();
        assert_eq!(real.retranslates.load(Ordering::SeqCst), n + 1);
        assert_eq!(real.store.text(), "B");
    }

    #[test]
    fn ac_038_61_changed_event_has_flags_only_and_is_sent_once_per_real_change() {
        let (svc, _, rec) = setup();
        svc.set(BAIT).unwrap();
        svc.set(BAIT).unwrap(); // unchanged → silent (AC-038-47)
        svc.set("  NGU_CANH_MOI_日本語_838  ").unwrap(); // same after trim
        {
            let ev = rec.changed.lock().unwrap();
            assert_eq!(ev.len(), 1);
            assert_eq!(
                ev[0],
                ContextChanged {
                    has_text: true,
                    supported: true,
                    reason: None
                }
            );
            let json = serde_json::to_string(&ev[0]).unwrap();
            assert_eq!(json, r#"{"has_text":true,"supported":true,"reason":null}"#);
        }
        svc.set("").unwrap();
        let ev = rec.changed.lock().unwrap();
        assert_eq!(ev.len(), 2);
        assert!(!ev[1].has_text);
    }

    #[test]
    fn ac_038_47_same_text_neither_retranslates_nor_announces() {
        let (svc, real, rec) = setup();
        svc.set("Game").unwrap();
        let (n, e) = (
            real.retranslates.load(Ordering::SeqCst),
            rec.changed.lock().unwrap().len(),
        );
        svc.set("Game").unwrap();
        assert_eq!(real.retranslates.load(Ordering::SeqCst), n);
        assert_eq!(rec.changed.lock().unwrap().len(), e);
    }

    /// Rows of the AC-038-65 table that exist today (local models).
    #[test]
    fn ac_038_65_support_table_for_local_models() {
        let cases = [
            (local(Some("qwen3-4b-instruct")), true, None),
            (local(Some("gemma-3-4b-it")), true, None),
            (local(Some("hy-mt2-7b")), true, None),
            (local(Some("translategemma-4b")), false, Some("model")),
            (local(None), true, None),
        ];
        for (b, supported, reason) in cases {
            let s = context_support(&b);
            assert_eq!((s.supported, s.reason), (supported, reason), "{b:?}");
        }
        // The catalog's `prompt_family` wins over the id.
        let b = TranslateBackend::Local {
            model_id: Some("custom-model".into()),
            prompt_family: Some("translategemma".into()),
        };
        assert_eq!(context_support(&b), ContextSupport::no("model"));
    }

    /// AC-040-40: reading text only never uses the context; the support flag
    /// carries the reason `ocr_only`, and switching announces it once.
    #[test]
    fn ac_040_40_ocr_only_has_no_context_and_the_switch_is_announced_once() {
        let s = context_support(&TranslateBackend::OcrOnly);
        assert_eq!((s.supported, s.reason), (false, Some("ocr_only")));
        let (svc, real, rec) = setup();
        assert!(svc.support().supported);
        *real.backend.lock().unwrap() = TranslateBackend::OcrOnly;
        svc.announce();
        let got = rec.changed.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].supported, got[0].reason), (false, Some("ocr_only")));
        *real.backend.lock().unwrap() = local(Some("qwen3-4b"));
        svc.announce();
        assert!(rec.changed.lock().unwrap()[1].supported);
    }

    #[test]
    #[ignore = "chờ SPEC-029 (máy chủ AI nội bộ chưa có trong app)"]
    fn ac_038_65_support_table_for_remote_servers() {
        let r = |style: &str, send| TranslateBackend::Remote {
            prompt_style: style.into(),
            send_context: send,
        };
        assert_eq!(
            context_support(&r("translategemma", true)),
            ContextSupport::no("remote_prompt")
        );
        assert_eq!(
            context_support(&r("chat", false)),
            ContextSupport::no("remote_off")
        );
        assert_eq!(context_support(&r("chat", true)), ContextSupport::YES);
    }

    #[test]
    fn ac_038_66_announce_reports_the_new_support_after_a_model_change() {
        let (svc, real, rec) = setup();
        svc.set("Game").unwrap();
        rec.changed.lock().unwrap().clear();
        *real.backend.lock().unwrap() = local(Some("translategemma-4b"));
        svc.announce();
        let ev = rec.changed.lock().unwrap();
        assert_eq!(ev.len(), 1);
        assert_eq!(
            ev[0],
            ContextChanged {
                has_text: true,
                supported: false,
                reason: Some("model")
            }
        );
    }

    #[test]
    fn ac_038_84_no_model_installed_is_supported_and_saving_works() {
        let (svc, real, _) = setup();
        *real.backend.lock().unwrap() = local(None);
        assert!(svc.support().supported);
        assert!(svc.set("Game").is_ok());
    }

    /// Enter fails on a real disk error, then the focus is lost: the save on
    /// close must fail again (draft kept, button told), not pass as "unchanged".
    #[test]
    fn ac_038_53_disk_failure_after_enter_still_fails_on_focus_loss() {
        let (svc, real, rec) = setup();
        svc.set("Phần mềm quản lý kho").unwrap();
        let blocker = real._dir.path().join("ctx.json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        assert!(svc.set(BAIT).is_err()); // Enter
        assert_eq!(real.store.text(), "Phần mềm quản lý kho");
        assert!(!svc.save_from_popup(BAIT)); // focus lost
        assert_eq!(svc.draft().as_deref(), Some(BAIT));
        assert_eq!(
            *rec.failed.lock().unwrap(),
            vec![ContextFailure { kind: "save" }]
        );
        assert_eq!(real.retranslates.load(Ordering::SeqCst), 1); // only the first real save
        std::fs::remove_dir(&blocker).unwrap();
    }

    #[test]
    fn ac_038_53_failed_popup_save_keeps_a_draft_in_ram_and_reports_a_fixed_kind() {
        let (svc, real, rec) = setup();
        *real.fail.lock().unwrap() = true;
        assert!(!svc.save_from_popup(BAIT));
        assert_eq!(svc.draft().as_deref(), Some(BAIT));
        assert_eq!(
            *rec.failed.lock().unwrap(),
            vec![ContextFailure { kind: "save" }]
        );
        // A later successful save clears the draft.
        *real.fail.lock().unwrap() = false;
        assert!(svc.save_from_popup(BAIT));
        assert_eq!(svc.draft(), None);
        // Cancelling drops a draft too.
        *real.fail.lock().unwrap() = true;
        svc.save_from_popup("x");
        svc.discard_draft();
        assert_eq!(svc.draft(), None);
    }

    #[test]
    fn ac_038_80_events_and_errors_never_contain_the_context_text() {
        let (svc, real, rec) = setup();
        svc.set(BAIT).unwrap();
        *real.fail.lock().unwrap() = true;
        svc.save_from_popup(&format!("{BAIT}!"));
        let changed = rec.changed.lock().unwrap().clone();
        let failed = rec.failed.lock().unwrap().clone();
        let all = format!(
            "{changed:?}{failed:?}{}",
            serde_json::to_string(&changed).unwrap()
        );
        assert!(!all.contains("NGU_CANH_MOI"), "{all}");
    }

    #[test]
    #[ignore = "chờ SPEC-034 (báo cáo lỗi chưa có trong app)"]
    fn ac_038_82_crash_reports_never_contain_the_context_text() {
        // Bật khi SPEC-034 đã code: lưu ngữ cảnh mồi `BAIT`, tạo báo cáo tự động +
        // thủ công, rồi kiểm payload và file trong `reports/` có 0 lần chuỗi mồi.
        unreachable!("chờ SPEC-034");
    }

    /// Context backend over a real pipeline: saving moves the engine's
    /// fingerprint (here a number derived from the text) like the real one.
    struct PipeBackend {
        store: ContextStore,
        t: crate::pipeline::runner::frame_tests::T,
        _dir: tempfile::TempDir,
    }

    impl ContextBackend for PipeBackend {
        fn text(&self) -> String {
            self.store.text()
        }
        fn set(&self, text: &str) -> Result<ContextState, String> {
            let state = self.store.set(text).map_err(|e| e.to_string())?;
            let h = state
                .text
                .bytes()
                .fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
            self.t.tr.context.store(h, Ordering::SeqCst);
            Ok(state)
        }
        fn retranslate(&self) {
            self.t.p.retranslate_after_params_change();
        }
        fn backend(&self) -> TranslateBackend {
            local(Some("qwen3-4b"))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_038_68_saving_from_the_popup_clears_the_frame_memory() {
        use crate::pipeline::runner::frame_tests::{a, advance, b, mem_len, show};
        let dir = tempfile::TempDir::new().unwrap();
        let backend = Arc::new(PipeBackend {
            store: ContextStore::open(dir.path().join("ctx.json")),
            t: crate::pipeline::runner::frame_tests::setup(),
            _dir: dir,
        });
        let svc = ContextService::new(backend.clone(), Arc::new(Rec::default()));
        let t = &backend.t;
        t.p.start().unwrap();
        show(t, a()).await;
        show(t, b()).await;
        assert_eq!(mem_len(t), 2);
        // Same text: nothing is forgotten (AC-038-47).
        svc.set("").unwrap();
        assert_eq!(mem_len(t), 2);
        // New text from the popup: the old frames are gone, and the re-translate
        // of the frame on screen stores its new result (AC-037-78).
        svc.save_from_popup("Phụ đề phim");
        assert_eq!(mem_len(t), 0, "remembered frames under the old context");
        advance(100).await;
        assert_eq!(mem_len(t), 1, "the re-translated frame is remembered again");
        t.p.pause();
    }
}
