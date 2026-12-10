//! Errors that reach the UI as a code + parameters (SPEC-030 AC-030-21 / 22).
//!
//! Rust never sends a sentence the user reads: the UI turns `code` + `params`
//! into text with the `error.<code>` key of its language. `detail` is
//! technical English meant for logs and is not shown.

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

/// Every error code the Rust side can send. Each one has an `error.<code>` key
/// in the three string sets (AC-030-22, checked by a test).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    // Translating cannot start / stopped (the `reason` of the pipeline state).
    UpdateRequired,
    PermissionDenied,
    MissingOcrModel,
    MissingTranslatorRuntime,
    MissingTranslateModel,
    NoRegion,
    CaptureFailed,
    TranslatorCrashed,
    OcrFailed,
    SandboxUnavailable,
    // Settings.
    InvalidSetting,
    SettingsIo,
    SettingInvalidObject,
    SettingUnknownKey,
    SettingColor,
    SettingRange,
    SettingStep,
    SettingKeepValues,
    SettingTargetSame,
    SettingShortcutConflict,
    SettingShortcutPinnedConflict,
    ShortcutOneKey,
    ShortcutBadKey,
    ShortcutNoKey,
    ShortcutNeedModifier,
    ShortcutTaken,
    // Warnings returned by commands.
    RamLow,
    OcrNoVietnamese,
    OcrNoModel,
    OcrWindowsPack,
    OcrWindowsPackFallback,
    OcrLanguagesMissing,
    ClipboardFailed,
}

impl ErrorCode {
    /// Stable wire name, also the suffix of the `error.<code>` key.
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::UpdateRequired => "update_required",
            ErrorCode::PermissionDenied => "permission_denied",
            ErrorCode::MissingOcrModel => "missing_ocr_model",
            ErrorCode::MissingTranslatorRuntime => "missing_translator_runtime",
            ErrorCode::MissingTranslateModel => "missing_translate_model",
            ErrorCode::NoRegion => "no_region",
            ErrorCode::CaptureFailed => "capture_failed",
            ErrorCode::TranslatorCrashed => "translator_crashed",
            ErrorCode::OcrFailed => "ocr_failed",
            ErrorCode::SandboxUnavailable => "sandbox_unavailable",
            ErrorCode::InvalidSetting => "invalid_setting",
            ErrorCode::SettingsIo => "settings_io",
            ErrorCode::SettingInvalidObject => "setting_invalid_object",
            ErrorCode::SettingUnknownKey => "setting_unknown_key",
            ErrorCode::SettingColor => "setting_color",
            ErrorCode::SettingRange => "setting_range",
            ErrorCode::SettingStep => "setting_step",
            ErrorCode::SettingKeepValues => "setting_keep_values",
            ErrorCode::SettingTargetSame => "setting_target_same",
            ErrorCode::SettingShortcutConflict => "setting_shortcut_conflict",
            ErrorCode::SettingShortcutPinnedConflict => "setting_shortcut_pinned_conflict",
            ErrorCode::ShortcutOneKey => "shortcut_one_key",
            ErrorCode::ShortcutBadKey => "shortcut_bad_key",
            ErrorCode::ShortcutNoKey => "shortcut_no_key",
            ErrorCode::ShortcutNeedModifier => "shortcut_need_modifier",
            ErrorCode::ShortcutTaken => "shortcut_taken",
            ErrorCode::RamLow => "ram_low",
            ErrorCode::OcrNoVietnamese => "ocr_no_vietnamese",
            ErrorCode::OcrNoModel => "ocr_no_model",
            ErrorCode::OcrWindowsPack => "ocr_windows_pack",
            ErrorCode::OcrWindowsPackFallback => "ocr_windows_pack_fallback",
            ErrorCode::OcrLanguagesMissing => "ocr_languages_missing",
            ErrorCode::ClipboardFailed => "clipboard_failed",
        }
    }

    /// Every variant (AC-030-22).
    pub const fn all() -> &'static [ErrorCode] {
        &[
            ErrorCode::UpdateRequired,
            ErrorCode::PermissionDenied,
            ErrorCode::MissingOcrModel,
            ErrorCode::MissingTranslatorRuntime,
            ErrorCode::MissingTranslateModel,
            ErrorCode::NoRegion,
            ErrorCode::CaptureFailed,
            ErrorCode::TranslatorCrashed,
            ErrorCode::OcrFailed,
            ErrorCode::SandboxUnavailable,
            ErrorCode::InvalidSetting,
            ErrorCode::SettingsIo,
            ErrorCode::SettingInvalidObject,
            ErrorCode::SettingUnknownKey,
            ErrorCode::SettingColor,
            ErrorCode::SettingRange,
            ErrorCode::SettingStep,
            ErrorCode::SettingKeepValues,
            ErrorCode::SettingTargetSame,
            ErrorCode::SettingShortcutConflict,
            ErrorCode::SettingShortcutPinnedConflict,
            ErrorCode::ShortcutOneKey,
            ErrorCode::ShortcutBadKey,
            ErrorCode::ShortcutNoKey,
            ErrorCode::ShortcutNeedModifier,
            ErrorCode::ShortcutTaken,
            ErrorCode::RamLow,
            ErrorCode::OcrNoVietnamese,
            ErrorCode::OcrNoModel,
            ErrorCode::OcrWindowsPack,
            ErrorCode::OcrWindowsPackFallback,
            ErrorCode::OcrLanguagesMissing,
            ErrorCode::ClipboardFailed,
        ]
    }

    /// Parameters the `error.<code>` text uses; a sample set for the key test.
    pub const fn param_names(self) -> &'static [&'static str] {
        match self {
            ErrorCode::SettingRange => &["min", "max"],
            ErrorCode::SettingStep => &["step"],
            ErrorCode::SettingShortcutConflict => &["other"],
            ErrorCode::ShortcutBadKey => &["token"],
            ErrorCode::ShortcutTaken => &["accelerator"],
            ErrorCode::RamLow => &["needed", "free"],
            ErrorCode::OcrWindowsPack | ErrorCode::OcrWindowsPackFallback => &["langs", "uri"],
            ErrorCode::OcrLanguagesMissing => &["langs"],
            _ => &[],
        }
    }
}

impl Serialize for ErrorCode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

/// `{ code, params, detail? }` (AC-030-21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppError {
    pub code: ErrorCode,
    pub params: Map<String, Value>,
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            params: Map::new(),
            detail: None,
        }
    }

    pub fn param(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.params.insert(name.to_string(), value.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(2 + usize::from(self.detail.is_some())))?;
        m.serialize_entry("code", &self.code)?;
        m.serialize_entry("params", &self.params)?;
        if let Some(d) = &self.detail {
            m.serialize_entry("detail", d)?;
        }
        m.end()
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.code.as_str())?;
        if let Some(d) = &self.detail {
            write!(f, ": {d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for AppError {}

#[cfg(test)]
mod tests {
    use super::super::{UiLang, raw};
    use super::*;

    #[test]
    fn ac_030_21_payload_has_code_params_and_optional_detail() {
        let e = AppError::new(ErrorCode::SettingRange)
            .param("min", 1)
            .param("max", 9)
            .detail("out of range");
        let v = serde_json::to_value(&e).expect("serialize");
        assert_eq!(
            v,
            serde_json::json!({
                "code": "setting_range",
                "params": {"min": 1, "max": 9},
                "detail": "out of range"
            })
        );
        let bare = serde_json::to_value(AppError::new(ErrorCode::NoRegion)).expect("serialize");
        assert_eq!(bare, serde_json::json!({"code": "no_region", "params": {}}));
    }

    #[test]
    fn ac_030_22_every_error_code_has_a_key_in_all_three_sets() {
        for code in ErrorCode::all() {
            let key = format!("error.{}", code.as_str());
            for lang in UiLang::ALL {
                let text =
                    raw(lang, &key).unwrap_or_else(|| panic!("missing {key} for {}", lang.code()));
                for p in code.param_names() {
                    assert!(
                        text.contains(&format!("{{{p}}}")),
                        "{key} ({}) lacks {{{p}}}",
                        lang.code()
                    );
                }
                // Every placeholder in the text is a known parameter.
                let mut rest = text;
                while let Some(i) = rest.find('{') {
                    let end = rest[i..].find('}').map(|e| i + e).unwrap_or(rest.len());
                    let name = &rest[i + 1..end];
                    assert!(
                        code.param_names().contains(&name),
                        "{key} ({}) uses unknown {{{name}}}",
                        lang.code()
                    );
                    rest = &rest[(end + 1).min(rest.len())..];
                }
            }
        }
    }

    #[test]
    fn ac_030_22_all_lists_each_variant_once() {
        let mut names: Vec<_> = ErrorCode::all().iter().map(|c| c.as_str()).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n);
    }
}
