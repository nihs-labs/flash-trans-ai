//! Tauri glue for the translation history and pinned regions (SPEC-009).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::history::{HistoryError, HistoryPage, HistoryQuery, HistoryStore, NewEntry};
use crate::models::{ModelKind, ModelStore};
use crate::region::{
    PinnedError, PinnedRegion, PinnedRegions, PinnedSink, RegionController, RegionState,
};
use crate::settings::SettingsStore;
use crate::translate::engine::{Done, Job};

pub const EVENT_PINNED: &str = "pinned://changed";
/// A pinned-region shortcut failed (e.g. AC-009-09); payload: message.
pub const EVENT_PINNED_ERROR: &str = "pinned://error";

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Pipeline hook: remembers a finished translation when history is on
/// (AC-009-02). Returns at once; the write runs on the history thread.
pub fn record(app: &AppHandle, job: &Job, done: &Done) {
    let settings = app.state::<SettingsStore>().get().history;
    if !settings.enabled {
        return;
    }
    let Some(store) = app.try_state::<Arc<HistoryStore>>() else {
        return;
    };
    let model = app
        .try_state::<ModelStore>()
        .and_then(|m| m.active_installed(ModelKind::Translate))
        .map(|(e, _)| e.id)
        .unwrap_or_default();
    let region = app
        .try_state::<Arc<RegionController>>()
        .and_then(|r| r.state().region)
        .and_then(|r| {
            app.try_state::<Arc<PinnedRegions>>()
                .and_then(|p| p.name_for(&r))
        });
    store.record(
        NewEntry {
            at_ms: now_ms(),
            source_text: job.text.clone(),
            translation: done.text.clone(),
            source_lang: job.source,
            target_lang: job.target,
            model,
            region,
        },
        settings.retention_days,
    );
}

/// Applies the history settings: off → wipe everything (AC-009-06), on →
/// retention rule (AC-009-03). Runs at startup and on every settings change.
pub fn apply_settings(app: &AppHandle) {
    let s = app.state::<SettingsStore>().get().history;
    let Some(store) = app.try_state::<Arc<HistoryStore>>() else {
        return;
    };
    let r = store.set_enabled(s.enabled).and_then(|()| {
        if s.enabled {
            store.prune_now(now_ms(), s.retention_days)
        } else {
            Ok(())
        }
    });
    if let Err(e) = r {
        eprintln!("[history] {e}");
    }
}

#[tauri::command]
pub async fn history_search(
    store: State<'_, Arc<HistoryStore>>,
    query: HistoryQuery,
) -> Result<HistoryPage, HistoryError> {
    let store = store.inner().clone();
    blocking(move || store.search(&query)).await
}

#[tauri::command]
pub async fn history_delete(
    store: State<'_, Arc<HistoryStore>>,
    id: i64,
) -> Result<(), HistoryError> {
    let store = store.inner().clone();
    blocking(move || store.delete(id)).await
}

#[tauri::command]
pub async fn history_clear(store: State<'_, Arc<HistoryStore>>) -> Result<(), HistoryError> {
    let store = store.inner().clone();
    blocking(move || store.clear()).await
}

/// SQLite and file deletion off the async workers.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, HistoryError> + Send + 'static,
) -> Result<T, HistoryError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| HistoryError::Io {
            message: e.to_string(),
        })?
}

// ---------------------------------------------------------------- pinned

pub struct TauriPinnedSink(pub AppHandle);

impl PinnedSink for TauriPinnedSink {
    fn changed(&self, list: &[PinnedRegion]) {
        let _ = self.0.emit(EVENT_PINNED, list);
    }
}

type Pins<'a> = State<'a, Arc<PinnedRegions>>;

#[tauri::command]
pub async fn pinned_list(pins: Pins<'_>) -> Result<Vec<PinnedRegion>, PinnedError> {
    Ok(pins.list())
}

#[tauri::command]
pub async fn pinned_add(pins: Pins<'_>, name: String) -> Result<Vec<PinnedRegion>, PinnedError> {
    pins.add(&name)
}

#[tauri::command]
pub async fn pinned_remove(pins: Pins<'_>, id: u64) -> Result<Vec<PinnedRegion>, PinnedError> {
    pins.remove(id)
}

#[tauri::command]
pub async fn pinned_select(pins: Pins<'_>, id: u64) -> Result<RegionState, PinnedError> {
    pins.select(id)
}

/// Shortcut `CmdOrCtrl+Alt+<slot>` (AC-009-08); errors are shown by the UI.
pub fn switch_slot(app: &AppHandle, pins: &PinnedRegions, slot: u8) {
    if let Err(e) = pins.select_slot(slot) {
        let _ = app.emit(EVENT_PINNED_ERROR, e.to_string());
    }
}
