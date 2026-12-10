//! Tauri glue of the translation-context popup (SPEC-038): the app-side
//! [`ContextBackend`] and the commands the button, the popup, the shortcut and
//! the Translate page call.

use std::sync::Arc;

use tauri::State;

use crate::models::{ModelKind, ModelStore};
use crate::pipeline_commands::Translation;
use crate::region::context_button::{ContextButtonController, OpenOutcome};
use crate::translate::context::ContextState;
use crate::translate::context_service::{
    ContextBackend, ContextService, ContextSupport, TranslateBackend,
};

/// What the context service reads from the running app.
pub struct AppContextBackend {
    pub translation: Arc<Translation>,
    pub models: ModelStore,
}

impl ContextBackend for AppContextBackend {
    fn text(&self) -> String {
        self.translation.engine.context.text()
    }

    fn set(&self, text: &str) -> Result<ContextState, String> {
        self.translation
            .engine
            .context
            .set(text)
            .map_err(|e| e.to_string())
    }

    fn retranslate(&self) {
        self.translation.pipeline.retranslate_after_params_change();
    }

    fn backend(&self) -> TranslateBackend {
        if self.translation.pipeline.ocr_only() {
            return TranslateBackend::OcrOnly; // SPEC-040 AC-040-40
        }
        // SPEC-029 (internal AI server) is not in the app yet: always local.
        let active = self.models.active_installed(ModelKind::Translate);
        TranslateBackend::Local {
            model_id: active.as_ref().map(|(e, _)| e.id.clone()),
            prompt_family: active.and_then(|(e, _)| e.prompt_family),
        }
    }
}

/// Does the active model / mode take a context? (AC-038-65, 67)
#[tauri::command]
pub fn context_support(svc: State<'_, Arc<ContextService>>) -> ContextSupport {
    svc.support()
}

/// Text the popup could not save last time, kept in RAM only (AC-038-53).
#[tauri::command]
pub fn context_draft_get(svc: State<'_, Arc<ContextService>>) -> Option<String> {
    svc.draft()
}

/// The button was clicked (AC-038-29). Does nothing for a model without context.
#[tauri::command]
pub async fn context_popup_open(
    svc: State<'_, Arc<ContextService>>,
    ctl: State<'_, Arc<ContextButtonController>>,
) -> Result<bool, String> {
    match ctl.open_popup(svc.support().supported) {
        OpenOutcome::Opened => Ok(true),
        // A click while the popup is open closes it like a focus loss, saving
        // what is typed, and never reopens it (AC-038-35).
        OpenOutcome::AlreadyOpen => {
            ctl.request_close(true, true);
            Ok(false)
        }
        _ => Ok(false),
    }
}

/// The Translate page asks on load whether it must show and focus the
/// context box (`edit_context` shortcut without a region, AC-038-93).
#[tauri::command]
pub fn context_take_focus_request(ctl: State<'_, Arc<ContextButtonController>>) -> bool {
    ctl.take_focus_request()
}

/// The popup is done. `save_text`: text to save first (focus lost, region
/// changed, shortcut — AC-038-44); `None`: cancelled or already saved.
#[tauri::command]
pub async fn context_popup_close(
    svc: State<'_, Arc<ContextService>>,
    ctl: State<'_, Arc<ContextButtonController>>,
    save_text: Option<String>,
) -> Result<(), String> {
    match save_text {
        Some(text) => {
            svc.save_from_popup(&text);
        }
        None => svc.discard_draft(),
    }
    ctl.popup_closed();
    Ok(())
}
