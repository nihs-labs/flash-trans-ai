//! Toast notifications (SPEC-025): the `toast://show` event the main window
//! renders, and system notifications when the main window is hidden.
//!
//! Only status messages travel here — never captured pixels, OCR text or
//! translations (ADR-004).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio::time::Instant;

use crate::i18n::{UiLang, raw, tr};
use crate::pipeline::runner::{PipelineState, Status};

/// Event the main window listens to (AC-025-18).
pub const EVENT_SHOW: &str = "toast://show";
/// Key the pipeline-error toast merges under (AC-025-20 / AC-025-24).
pub const PIPELINE_ERROR_KEY: &str = "pipeline-error";
/// The same reason is not announced again within this window (AC-025-19).
pub const REPEAT_WINDOW: Duration = Duration::from_secs(60);
const TITLE: &str = "FlashTransAI";
const BODY_MAX_CHARS: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastKind {
    Error,
    Warn,
    Success,
    Info,
}

/// Payload of `toast://show`: `{ kind, code, params, key? }` (SPEC-030 AC-030-25).
/// The main window words it in the UI language at the moment it shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastPayload {
    pub kind: ToastKind,
    pub code: String,
    pub params: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl ToastPayload {
    pub fn new(kind: ToastKind, code: &str) -> Self {
        Self {
            kind,
            code: code.to_string(),
            params: Map::new(),
            key: None,
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn with_param(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.params.insert(name.to_string(), value.into());
        self
    }
}

/// Text of a toast code in `lang`: `toast.<code>`, then `error.<code>`.
pub fn toast_text(lang: UiLang, code: &str, params: &[(&str, &str)]) -> String {
    let key = if raw(lang, &format!("toast.{code}")).is_some() {
        format!("toast.{code}")
    } else {
        format!("error.{code}")
    };
    tr(lang, &key, params)
}

/// Sends a toast to the main window.
pub fn emit(app: &AppHandle, payload: &ToastPayload) {
    let _ = app.emit_to(crate::tray::tauri_tray::MAIN_LABEL, EVENT_SHOW, payload);
}

/// System notification channel (wraps `tauri-plugin-notification`).
pub trait Notifier: Send + Sync {
    fn notify(&self, title: &str, body: &str);
}

pub struct TauriNotifier(pub AppHandle);

impl Notifier for TauriNotifier {
    fn notify(&self, title: &str, body: &str) {
        // No notification service (some Linux setups): skip quietly, one log line.
        if let Err(e) = crate::sysnotify::show(&self.0, title, body) {
            eprintln!("[toast] system notification unavailable: {e}");
        }
    }
}

/// Tells the user, through a system notification, that translating stopped
/// while the main window is hidden (AC-025-19).
pub struct StopAlerts {
    notifier: Arc<dyn Notifier>,
    last: Mutex<HashMap<String, Instant>>,
}

impl StopAlerts {
    pub fn new(notifier: Arc<dyn Notifier>) -> Self {
        Self {
            notifier,
            last: Mutex::new(HashMap::new()),
        }
    }

    /// Returns true when a notification was sent. Nothing is sent while the
    /// main window is visible (it shows a toast itself) or when the same
    /// `reason` was announced less than 60 seconds ago.
    pub fn stopped(&self, main_visible: bool, reason: &str, lang: UiLang) -> bool {
        if main_visible {
            return false;
        }
        let now = Instant::now();
        {
            let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(at) = last.get(reason)
                && now.duration_since(*at) < REPEAT_WINDOW
            {
                return false;
            }
            last.insert(reason.to_string(), now);
        }
        self.notifier
            .notify(TITLE, &short_body(&notification_text(lang, reason)));
        true
    }
}

/// Notification body, cut to a short length.
fn short_body(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= BODY_MAX_CHARS {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(BODY_MAX_CHARS).collect();
    cut.push('…');
    cut
}

/// Toast for a pipeline in the `error` status (AC-025-20), merged by key.
pub fn pipeline_error_payload(state: &PipelineState) -> Option<ToastPayload> {
    if state.status != Status::Error {
        return None;
    }
    // an `error` left by a refused start is not a stopped loop; replay the
    // refusal toast itself (same key as AC-025-21, so it merges with one on screen).
    if let Some(r) = state
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|r| START_REFUSAL_REASONS.contains(r))
    {
        return Some(crate::pipeline_commands::start_error_toast(r));
    }
    // Same wording as the Translate page so both merge under one key.
    let payload = match state.reason.as_deref().map(str::trim) {
        Some(r) if !r.is_empty() => {
            ToastPayload::new(ToastKind::Error, "pipeline_stopped").with_param("reason", r)
        }
        _ => ToastPayload::new(ToastKind::Error, "pipeline_stopped_plain"),
    };
    Some(payload.with_key(PIPELINE_ERROR_KEY))
}

/// Main window visible and not minimised.
pub fn main_visible(app: &AppHandle) -> bool {
    app.get_webview_window(crate::tray::tauri_tray::MAIN_LABEL)
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
        .unwrap_or(false)
}

/// Fixed text for a stop reason, in `lang` (`notify.stopped.<reason>`, then
/// `error.<reason>`, then a generic line). The system notification never
/// carries the runtime message, which may embed raw error text (ADR-004).
pub fn notification_text(lang: UiLang, reason: &str) -> String {
    for key in [
        format!("notify.stopped.{reason}"),
        format!("error.{reason}"),
    ] {
        if raw(lang, &key).is_some() {
            return tr(lang, &key, &[]);
        }
    }
    tr(lang, "notify.stopped", &[])
}

/// Pipeline stopped (error state, or start refused from shortcut / tray).
pub fn announce_stop(app: &AppHandle, reason: &str) {
    if let Some(alerts) = app.try_state::<Arc<StopAlerts>>() {
        let lang = crate::window_titles::current_lang(app);
        alerts.stopped(main_visible(app), reason, lang);
    }
}

/// A start refused from the shortcut / tray. Main window visible: the error
/// toast in it, without raising the window (AC-025-21); hidden: one system
/// notification (AC-025-19).
pub fn announce_start_refused(app: &AppHandle, reason: &str) {
    match start_refused_toast(main_visible(app), reason) {
        Some(payload) => emit(app, &payload),
        None => announce_stop(app, reason),
    }
}

/// The toast to send to the main window for a refused start, or `None` when
/// the window is hidden and a system notification is used instead.
pub fn start_refused_toast(main_visible: bool, reason: &str) -> Option<ToastPayload> {
    main_visible.then(|| crate::pipeline_commands::start_error_toast(reason))
}

/// Only a state that really stopped the capture loop is announced; an
/// `ocr_failed` error keeps the loop running (AC-025-19).
pub fn should_announce(state: &PipelineState) -> bool {
    state.status == Status::Error && !state.running
}

/// Reasons the core refuses a start / resume with (`StartError`); kept in step with
/// `START_REFUSAL_REASONS` in `src/lib/pipeline.svelte.ts`.
pub const START_REFUSAL_REASONS: &[&str] = &[
    "no_region",
    "missing_ocr_model",
    "missing_translate_model",
    "missing_translator_runtime",
    "permission_denied",
    "update_required",
    "ocr_unreadable_ja",
    "ocr_unreadable_en",
    "ocr_unreadable_vi",
];

/// The main window was just shown again while the pipeline is still in error:
/// show the toast (the UI merges it with one already on screen, AC-025-20).
pub fn replay_pipeline_error(app: &AppHandle, state: &PipelineState) {
    if let Some(p) = pipeline_error_payload(state) {
        emit(app, &p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_025_21_start_refused_with_visible_main_window_emits_the_error_toast() {
        let p = start_refused_toast(true, "no_region").expect("toast");
        assert_eq!(p.kind, ToastKind::Error);
        assert_eq!(p.code, "no_region");
        assert_eq!(p.key.as_deref(), Some("start-no_region"));
        // Hidden window: no toast, the system notification path is used (AC-025-19).
        assert!(start_refused_toast(false, "no_region").is_none());
    }

    #[derive(Default)]
    struct Fake(Mutex<Vec<(String, String)>>);
    impl Notifier for Fake {
        fn notify(&self, title: &str, body: &str) {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push((title.into(), body.into()));
        }
    }
    impl Fake {
        fn sent(&self) -> Vec<(String, String)> {
            self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
        }
    }

    fn alerts() -> (Arc<Fake>, StopAlerts) {
        let fake = Arc::new(Fake::default());
        (fake.clone(), StopAlerts::new(fake))
    }

    #[test]
    fn ac_030_25_payload_is_kind_code_params_key() {
        let p = ToastPayload::new(ToastKind::Warn, "not_done")
            .with_param("n", 2)
            .with_key("k");
        let v = serde_json::to_value(&p).expect("serialize");
        assert_eq!(
            v,
            serde_json::json!({"kind":"warn","code":"not_done","params":{"n":2},"key":"k"})
        );
        let no_key = ToastPayload::new(ToastKind::Error, "x");
        let v = serde_json::to_value(&no_key).expect("serialize");
        assert_eq!(
            v,
            serde_json::json!({"kind":"error","code":"x","params":{}})
        );
        assert_eq!(EVENT_SHOW, "toast://show");
    }

    #[test]
    fn ac_030_25_every_toast_code_has_text_in_all_three_languages() {
        for code in [
            "copied_source",
            "copied_translation",
            "nothing_source",
            "nothing_translation",
            "not_done",
            "clipboard_failed",
            "pipeline_stopped",
            "pipeline_stopped_plain",
            "open_failed",
            "update_required",
            "permission_denied",
            "missing_ocr_model",
            "missing_translator_runtime",
            "missing_translate_model",
            "no_region",
        ] {
            for lang in UiLang::ALL {
                let text = toast_text(lang, code, &[("reason", "x")]);
                assert!(
                    raw(lang, &format!("toast.{code}")).is_some()
                        || raw(lang, &format!("error.{code}")).is_some(),
                    "{code} {}",
                    lang.code()
                );
                assert!(!text.trim().is_empty());
            }
        }
    }

    #[test]
    fn ac_025_18_all_kinds_serialize_lowercase() {
        for (k, s) in [
            (ToastKind::Error, "error"),
            (ToastKind::Warn, "warn"),
            (ToastKind::Success, "success"),
            (ToastKind::Info, "info"),
        ] {
            assert_eq!(serde_json::to_value(k).expect("serialize"), s);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_025_19_one_notification_with_title_and_reason_when_hidden() {
        let (fake, a) = alerts();
        assert!(a.stopped(false, "capture_failed", UiLang::En));
        assert_eq!(
            fake.sent(),
            [(
                "FlashTransAI".to_string(),
                tr(UiLang::En, "notify.stopped.capture_failed", &[])
            )]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_030_20_notification_text_comes_from_notify_keys_without_vietnamese() {
        for lang in [UiLang::En, UiLang::Ja] {
            let (fake, a) = alerts();
            for reason in [
                "capture_failed",
                "translator_crashed",
                "ocr_failed",
                "no_region",
            ] {
                a.stopped(false, reason, lang);
            }
            for (title, body) in fake.sent() {
                assert_eq!(title, "FlashTransAI");
                assert!(!body.trim().is_empty());
                assert!(!crate::i18n::has_vietnamese_chars(&body), "{body}");
            }
        }
        let (fake, a) = alerts();
        a.stopped(false, "ocr_failed", UiLang::En);
        assert_eq!(
            fake.sent()[0].1,
            tr(UiLang::En, "notify.stopped.ocr_failed", &[])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_025_19_not_sent_when_main_window_visible() {
        let (fake, a) = alerts();
        assert!(!a.stopped(true, "capture_failed", UiLang::Vi));
        assert!(fake.sent().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_025_19_same_reason_not_repeated_within_60s() {
        let (fake, a) = alerts();
        assert!(a.stopped(false, "capture_failed", UiLang::Vi));
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(!a.stopped(false, "capture_failed", UiLang::Vi));
        // A different reason is independent.
        assert!(a.stopped(false, "missing_translate_model", UiLang::Vi));
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(a.stopped(false, "capture_failed", UiLang::Vi));
        assert_eq!(fake.sent().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_025_19_unknown_reason_gets_the_generic_line() {
        let (fake, a) = alerts();
        a.stopped(false, "no-such-reason", UiLang::En);
        assert_eq!(fake.sent()[0].1, tr(UiLang::En, "notify.stopped", &[]));
        assert!(short_body(&"a".repeat(500)).ends_with('…'));
        assert_eq!(
            short_body(&"a".repeat(500)).chars().count(),
            BODY_MAX_CHARS + 1
        );
    }

    #[test]
    fn ac_025_19_only_a_stopped_loop_is_announced_with_fixed_text() {
        let mut s = PipelineState {
            status: Status::Error,
            reason: Some("ocr_failed".into()),
            message: Some("raw ocr text".into()),
            last_change_ms: None,
            running: true,
        };
        assert!(
            !should_announce(&s),
            "ocr_failed keeps running: no notification"
        );
        s.running = false;
        assert!(should_announce(&s));
        s.status = Status::Paused;
        assert!(!should_announce(&s));
        // The runtime message never reaches the notification (ADR-004): only the code does.
        let t = notification_text(UiLang::En, "capture_failed");
        assert!(!t.contains("secret"));
        assert_eq!(
            notification_text(UiLang::En, "missing_translate_model"),
            tr(UiLang::En, "error.missing_translate_model", &[])
        );
    }

    #[test]
    fn ac_003_12_notification_text_uses_the_error_key_in_every_language() {
        for reason in [
            "ocr_unreadable_ja",
            "ocr_unreadable_en",
            "ocr_unreadable_vi",
        ] {
            for lang in [UiLang::Vi, UiLang::En, UiLang::Ja] {
                let t = notification_text(lang, reason);
                assert_eq!(t, tr(lang, &format!("error.{reason}"), &[]));
                assert!(!t.is_empty());
            }
        }
    }

    #[test]
    fn ac_025_24_replay_payload_carries_the_reason_code() {
        let s = PipelineState {
            status: Status::Error,
            reason: Some("capture_failed".into()),
            message: Some("technical detail".into()),
            last_change_ms: None,
            running: false,
        };
        let p = pipeline_error_payload(&s).expect("p");
        assert_eq!(p.code, "pipeline_stopped");
        assert_eq!(p.params["reason"], "capture_failed");
    }

    #[test]
    fn ac_025_20_error_state_maps_to_keyed_error_toast() {
        let mut s = PipelineState {
            status: Status::Error,
            reason: Some("capture_failed".into()),
            message: Some("capture failed".into()),
            last_change_ms: None,
            running: false,
        };
        let p = pipeline_error_payload(&s).expect("payload");
        assert_eq!(p.kind, ToastKind::Error);
        assert_eq!(p.key.as_deref(), Some(PIPELINE_ERROR_KEY));
        assert_eq!(p.code, "pipeline_stopped");
        s.reason = None;
        assert_eq!(
            pipeline_error_payload(&s).expect("payload").code,
            "pipeline_stopped_plain"
        );
        s.status = Status::Watching;
        assert!(pipeline_error_payload(&s).is_none());
    }

    #[test]
    fn ac_025_20_flas_232_replay_after_refused_start_is_the_refusal_toast_not_stopped() {
        for reason in START_REFUSAL_REASONS {
            let s = PipelineState {
                status: Status::Error,
                reason: Some((*reason).into()),
                message: Some("detail".into()),
                last_change_ms: None,
                running: false,
            };
            let p = pipeline_error_payload(&s).expect("payload");
            assert_eq!(p.kind, ToastKind::Error);
            assert_eq!(p.code, *reason, "{reason}");
            assert_eq!(p.key.as_deref(), Some(format!("start-{reason}").as_str()));
        }
    }

    #[test]
    fn flas_232_refusal_reasons_match_the_ui_list() {
        let ts = include_str!("../../src/lib/pipeline.svelte.ts");
        let start = ts
            .find("START_REFUSAL_REASONS: readonly string[] = [")
            .expect("TS list");
        let body = &ts[start..start + ts[start..].find("];").expect("end")];
        let ui: Vec<&str> = body.split('"').skip(1).step_by(2).collect();
        assert_eq!(ui, START_REFUSAL_REASONS);
    }
}
