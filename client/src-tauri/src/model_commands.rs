//! Tauri glue for the model store: commands and events (SPEC-006 §6.2).

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::models::{
    EventSink, ModelError, ModelKind, ModelState, ModelStore, ProgressEvent, store::Listing,
};

pub const EVENT_STATE: &str = "model://state";
pub const EVENT_PROGRESS: &str = "model://progress";
/// The catalog changed (SPEC-017 AC-11): the UI reloads `models_list`.
pub const EVENT_CATALOG: &str = "model://catalog";
/// An installed model became active on its own (SPEC-038 AC-038-66: the context
/// button re-reads whether the model takes a context). No payload.
pub const EVENT_ACTIVE: &str = "model://active";

#[derive(Serialize, Clone)]
struct StateEvent<'a> {
    id: &'a str,
    state: &'a ModelState,
    version: u64,
}

pub struct TauriEvents(pub AppHandle);

impl EventSink for TauriEvents {
    fn state_changed(&self, id: &str, state: &ModelState, version: u64) {
        // Emitting only fails if the app is shutting down; nothing to do then.
        let _ = self.0.emit(EVENT_STATE, StateEvent { id, state, version });
        // An install / removal can change which model explains (SPEC-045).
        if matches!(state, ModelState::Installed | ModelState::NotInstalled) {
            crate::explain_commands::refresh_later(&self.0);
        }
    }

    fn progress(&self, event: &ProgressEvent) {
        let _ = self.0.emit(EVENT_PROGRESS, event);
    }

    fn catalog_changed(&self) {
        let _ = self.0.emit(EVENT_CATALOG, ());
        crate::explain_commands::refresh_later(&self.0);
    }

    fn active_changed(&self) {
        let _ = self.0.emit(EVENT_ACTIVE, ());
        crate::explain_commands::refresh_later(&self.0);
    }
}

#[tauri::command]
pub fn models_list(store: State<'_, ModelStore>) -> Listing {
    store.listing()
}

// Mutating commands are async so they run on the Tokio runtime the store spawns on.

#[tauri::command]
pub async fn model_download(store: State<'_, ModelStore>, id: String) -> Result<(), ModelError> {
    store.download(&id)
}

#[tauri::command]
pub async fn model_pause(store: State<'_, ModelStore>, id: String) -> Result<(), ModelError> {
    store.pause(&id)
}

#[tauri::command]
pub async fn model_resume(store: State<'_, ModelStore>, id: String) -> Result<(), ModelError> {
    store.resume(&id)
}

#[tauri::command]
pub async fn model_cancel(store: State<'_, ModelStore>, id: String) -> Result<(), ModelError> {
    store.cancel(&id)
}

#[tauri::command]
pub async fn model_delete(
    store: State<'_, ModelStore>,
    dict: State<'_, std::sync::Arc<crate::dictionary::Dictionary>>,
    host: State<'_, std::sync::Arc<crate::translate::explainer::ExplainerHost>>,
    svc: State<'_, std::sync::Arc<crate::explain_commands::ExplainService>>,
    ctx: State<'_, std::sync::Arc<crate::translate::context_service::ContextService>>,
    id: String,
) -> Result<(), ModelError> {
    // The dictionary keeps its pack open; close it first (SPEC-014).
    if store
        .list()
        .iter()
        .any(|m| m.id == id && m.kind == ModelKind::Dictionary)
    {
        dict.release();
    }
    // An explanation still streaming from this model stops before its file
    // goes (SPEC-045 AC-045-53).
    host.release_model(&id);
    store.delete(&id)?;
    svc.refresh();
    ctx.announce(); // the active translation model may be gone (SPEC-038 AC-038-66)
    Ok(())
}

#[tauri::command]
pub async fn model_set_active(
    store: State<'_, ModelStore>,
    ctx: State<'_, std::sync::Arc<crate::translate::context_service::ContextService>>,
    svc: State<'_, std::sync::Arc<crate::explain_commands::ExplainService>>,
    kind: ModelKind,
    id: String,
) -> Result<(), ModelError> {
    store.set_active(kind, &id)?;
    svc.refresh();
    // The new model may or may not take a context (SPEC-038 AC-038-66).
    ctx.announce();
    Ok(())
}
