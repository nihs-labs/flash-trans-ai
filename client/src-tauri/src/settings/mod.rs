//! User settings (SPEC-008): model, persistence, shortcuts.

pub mod model;
pub mod network;
pub mod shortcut;
pub mod store;

use serde::Serialize;
use thiserror::Error;

use crate::i18n::{AppError, ErrorCode};

pub use model::{
    BackgroundSettings, DisplayMode, HistorySettings, Sensitivity, Settings, SourceLang, Theme,
};
pub use shortcut::{
    Accelerator, PINNED_SLOTS, ShortcutAction, ShortcutHost, ShortcutIssue, pinned_accelerator,
};
pub use store::{SettingsSink, SettingsStore};

/// Settings errors reach the UI as `{ code, params, detail }` (SPEC-030 AC-030-21):
/// `params.key` is the setting, `detail` the technical English reason.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum SettingsError {
    #[error("invalid setting {key}: {reason}")]
    InvalidSetting {
        key: String,
        /// What the UI words (`error.<code>`).
        code: ErrorCode,
        params: serde_json::Map<String, serde_json::Value>,
        /// Technical English text, logs only.
        reason: String,
    },
    #[error("I/O error: {message}")]
    Io { message: String },
}

impl SettingsError {
    /// A rejected value with no specific wording.
    pub fn invalid(key: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::invalid_code(key, ErrorCode::InvalidSetting, reason)
    }

    pub fn invalid_code(
        key: impl Into<String>,
        code: ErrorCode,
        reason: impl Into<String>,
    ) -> Self {
        SettingsError::InvalidSetting {
            key: key.into(),
            code,
            params: serde_json::Map::new(),
            reason: reason.into(),
        }
    }

    /// Adds a parameter of the `error.<code>` text.
    pub fn with_param(mut self, name: &str, value: impl Into<serde_json::Value>) -> Self {
        if let SettingsError::InvalidSetting { params, .. } = &mut self {
            params.insert(name.to_string(), value.into());
        }
        self
    }
}

impl From<&SettingsError> for AppError {
    fn from(e: &SettingsError) -> Self {
        match e {
            SettingsError::InvalidSetting {
                key,
                code,
                params,
                reason,
            } => {
                let mut app = AppError::new(*code)
                    .param("key", key.as_str())
                    .detail(reason);
                app.params.extend(params.clone());
                app
            }
            SettingsError::Io { message } => AppError::new(ErrorCode::SettingsIo).detail(message),
        }
    }
}

impl Serialize for SettingsError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        AppError::from(self).serialize(s)
    }
}

impl From<std::io::Error> for SettingsError {
    fn from(e: std::io::Error) -> Self {
        SettingsError::Io {
            message: e.to_string(),
        }
    }
}
