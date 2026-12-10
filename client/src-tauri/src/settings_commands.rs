//! Tauri glue for settings (SPEC-008).

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::settings::{Settings, SettingsError, SettingsSink, SettingsStore, ShortcutIssue};

pub const EVENT_CHANGED: &str = "settings://changed";

pub struct TauriSettingsSink(pub AppHandle);

impl SettingsSink for TauriSettingsSink {
    fn changed(&self, settings: &Settings) {
        // Reset / any save: the live proxy follows the file (SPEC-027 AC-027-68).
        crate::network_commands::apply_saved(
            &crate::net::NetContext::global(),
            settings,
            &crate::net::KeyringPasswordStore,
        );
        let _ = self.0.emit(EVENT_CHANGED, settings);
    }
}

#[derive(Serialize)]
pub struct SettingsDiagnostics {
    /// The settings file was corrupt and defaults were restored (AC-008-04).
    pub recovered: bool,
    /// Shortcuts that could not be registered at startup (AC-001-13).
    pub shortcut_issues: Vec<ShortcutIssue>,
}

#[tauri::command]
pub fn settings_get(store: State<'_, SettingsStore>) -> Settings {
    store.get()
}

#[tauri::command]
pub fn settings_update(
    store: State<'_, SettingsStore>,
    patch: serde_json::Value,
) -> Result<Settings, SettingsError> {
    store.update(&patch)
}

#[tauri::command]
pub fn settings_reset(store: State<'_, SettingsStore>) -> Result<Settings, SettingsError> {
    store.reset()
}

/// Releases global shortcuts while the user records a new one (review fix).
#[tauri::command]
pub fn settings_suspend_shortcuts(store: State<'_, SettingsStore>, suspend: bool) {
    store.suspend_shortcuts(suspend);
}

#[tauri::command]
pub fn settings_diagnostics(store: State<'_, SettingsStore>) -> SettingsDiagnostics {
    SettingsDiagnostics {
        recovered: store.recovered(),
        shortcut_issues: store.shortcut_issues(),
    }
}
