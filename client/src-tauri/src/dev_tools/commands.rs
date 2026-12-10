//! Tauri glue of SPEC-043: `dev_settings_get` / `dev_settings_set`.

use std::sync::Arc;

use tauri::State;

use super::{DevError, DevSettings, DevSettingsStore};

#[tauri::command]
pub fn dev_settings_get(store: State<'_, Arc<DevSettingsStore>>) -> DevSettings {
    store.get()
}

/// The file write runs off the async runtime thread.
#[tauri::command]
pub async fn dev_settings_set(
    store: State<'_, Arc<DevSettingsStore>>,
    settings: DevSettings,
) -> Result<DevSettings, DevError> {
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || store.set(settings))
        .await
        .map_err(|_| DevError::DevSettingsIo {})?
}
