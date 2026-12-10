//! Settings data model, defaults and validation (SPEC-008 §3).

use serde::{Deserialize, Serialize};

use super::SettingsError;
use super::shortcut::Accelerator;
use crate::i18n::{ErrorCode, UiLang};
use crate::lang::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceLang {
    Auto,
    Vi,
    En,
    Ja,
}

impl SourceLang {
    pub fn lang(self) -> Option<Lang> {
        match self {
            SourceLang::Auto => None,
            SourceLang::Vi => Some(Lang::Vi),
            SourceLang::En => Some(Lang::En),
            SourceLang::Ja => Some(Lang::Ja),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    Panel,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TranslateSettings {
    pub source: SourceLang,
    pub target: Lang,
    pub display: DisplayMode,
    /// Keep finished translations, encrypted, on this machine (SPEC-037).
    pub disk_cache: bool,
    /// Read the text only, never translate (SPEC-040).
    pub ocr_only: bool,
}

impl Default for TranslateSettings {
    fn default() -> Self {
        Self {
            source: SourceLang::Auto,
            target: Lang::Vi,
            display: DisplayMode::Panel,
            disk_cache: true,
            ocr_only: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RealtimeSettings {
    pub debounce_ms: u32,
    pub capture_fps: u32,
    pub sensitivity: Sensitivity,
    pub keep_result_ms: u32,
    pub context_sentences: u32,
}

impl Default for RealtimeSettings {
    fn default() -> Self {
        Self {
            debounce_ms: 300,
            capture_fps: 3,
            sensitivity: Sensitivity::Medium,
            keep_result_ms: 1500,
            context_sentences: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OverlaySettings {
    pub font_scale: u32,
    pub background_opacity: u32,
    /// Floating result window while translating in panel mode (SPEC-005 AC-09).
    pub float_window: bool,
    /// Show the original text in the floating window (SPEC-005 AC-11).
    pub float_show_original: bool,
    /// Background of overlay blocks and the floating window: `""` = theme
    /// default (`--ink`) or `#rrggbb` (SPEC-036).
    pub bg_color: String,
    /// Text color of overlay blocks and the floating window (SPEC-036).
    pub text_color: String,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            font_scale: 100,
            background_opacity: 85,
            float_window: true,
            float_show_original: false,
            bg_color: String::new(),
            text_color: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShortcutSettings {
    pub select_region: String,
    pub toggle_translate: String,
    /// Hide / show the region frame (SPEC-008 AC-008-14). `""` = unassigned.
    pub toggle_frame: String,
    /// Clear the translation region (AC-008-14). `""` = unassigned (default).
    pub clear_region: String,
    /// Copy the original text (SPEC-008 AC-008-21). `""` = unassigned.
    pub copy_source: String,
    /// Copy the translation (AC-008-21). `""` = unassigned.
    pub copy_translation: String,
    /// Open the translation-context popup on the frame (SPEC-038 AC-038-90). `""` = unassigned.
    pub edit_context: String,
    /// Freeze / resume the translation (SPEC-039 AC-039-57). `""` = unassigned.
    pub hold_translation: String,
    /// Turn "read text only" on / off (SPEC-040 AC-040-01). `""` = unassigned.
    pub toggle_ocr_only: String,
    /// `CmdOrCtrl+Alt+1…9` switch pinned regions (SPEC-009 AC-009-10).
    /// Default per OS: off on Windows (AC-009-11).
    pub pinned_regions: bool,
}

/// Default of `shortcuts.pinned_regions` (SPEC-009 AC-009-11): off on Windows,
/// where `Ctrl+Alt` is AltGr and AltGr+1…9 types `@ # { [` on many layouts;
/// on by default elsewhere. The user can still change it in Settings.
pub const fn pinned_regions_default(windows: bool) -> bool {
    !windows
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            select_region: "CmdOrCtrl+Shift+E".into(),
            toggle_translate: "CmdOrCtrl+Shift+T".into(),
            toggle_frame: "CmdOrCtrl+Shift+H".into(),
            clear_region: String::new(),
            copy_source: "CmdOrCtrl+Alt+Shift+O".into(),
            copy_translation: "CmdOrCtrl+Alt+Shift+T".into(),
            edit_context: String::new(),
            hold_translation: String::new(),
            toggle_ocr_only: String::new(),
            pinned_regions: pinned_regions_default(cfg!(target_os = "windows")),
        }
    }
}

/// Translation history kept on this machine (SPEC-009 AC-009-01/03).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HistorySettings {
    pub enabled: bool,
    pub retention_days: u32,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            retention_days: 90,
        }
    }
}

/// Online updates of data packs (SPEC-015 AC-015-23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DataSettings {
    /// "Tự động cập nhật dữ liệu": check at start-up and every 24 hours.
    pub auto_update: bool,
}

impl Default for DataSettings {
    fn default() -> Self {
        Self { auto_update: true }
    }
}

/// Language of the meanings on the Dictionary page (SPEC-042 AC-042-03).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeaningPref {
    /// From the UI language, or the translation target (AC-042-04; resolved in the UI).
    #[default]
    Auto,
    Vi,
    En,
}

/// Dictionary page preferences (SPEC-042 §6.3). Only edited on that page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DictionarySettings {
    pub meaning_lang: MeaningPref,
}

/// Battery saver mode (SPEC-021 AC-021-33).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BatterySaver {
    /// On while running on battery.
    #[default]
    Auto,
    On,
    Off,
}

/// Allowed `performance.unload_after_min` values, 0 = never (AC-021-42).
pub const UNLOAD_AFTER_MIN_CHOICES: [u32; 6] = [0, 3, 5, 10, 30, 60];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceSettings {
    /// 0 = automatic.
    pub cpu_threads: u32,
    pub battery_saver: BatterySaver,
    /// Free the translation model after this many idle minutes; 0 = never.
    pub unload_after_min: u32,
    /// Which device runs the translation model (SPEC-044 AC-044-11/12).
    pub compute_device: crate::compute::ComputeDevice,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            cpu_threads: 0,
            battery_saver: BatterySaver::Auto,
            unload_after_min: 10,
            compute_device: crate::compute::ComputeDevice::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppearanceSettings {
    pub theme: Theme,
    /// Language of the app's own text (SPEC-030). Chosen from the OS locale the
    /// first time; see `SettingsStore::open`.
    pub ui_language: UiLang,
    /// Color of the region frame, its busy indicator and the control bar: `""` =
    /// theme default (`--amber`) or `#rrggbb` (SPEC-036).
    pub frame_color: String,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            ui_language: UiLang::Vi,
            frame_color: String::new(),
        }
    }
}

/// First-run guide state (SPEC-010).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OnboardingSettings {
    /// Finished or skipped the guide (AC-010-07).
    pub completed: bool,
}

/// Background run + tray icon (SPEC-020 AC-020-14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundSettings {
    /// Closing the window hides it and the app keeps running (AC-020-06).
    pub run_in_background: bool,
    /// Mirrors the OS autostart entry, which stays the source of truth (AC-020-09).
    pub launch_at_login: bool,
    /// macOS: no Dock icon while the window is hidden (AC-020-08).
    pub hide_dock_icon: bool,
}

impl Default for BackgroundSettings {
    fn default() -> Self {
        Self {
            run_in_background: true,
            launch_at_login: false,
            hide_dock_icon: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub translate: TranslateSettings,
    pub realtime: RealtimeSettings,
    pub overlay: OverlaySettings,
    pub shortcuts: ShortcutSettings,
    pub performance: PerformanceSettings,
    pub appearance: AppearanceSettings,
    pub onboarding: OnboardingSettings,
    pub history: HistorySettings,
    pub background: BackgroundSettings,
    pub data: DataSettings,
    pub dictionary: DictionarySettings,
    /// Proxy (SPEC-027 §6.8.3).
    pub network: super::network::NetworkSettings,
}

fn invalid(key: &str, reason: impl Into<String>) -> SettingsError {
    SettingsError::invalid(key, reason)
}

/// `""` or `#rrggbb` (lower case; `Settings::normalize` lowers it first).
fn color(key: &str, v: &str) -> Result<(), SettingsError> {
    let ok = v.is_empty()
        || (v.len() == 7
            && v.starts_with('#')
            && v[1..]
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    if ok {
        Ok(())
    } else {
        Err(SettingsError::invalid_code(
            key,
            ErrorCode::SettingColor,
            "must be #rrggbb or empty",
        ))
    }
}

fn range(key: &str, v: u32, min: u32, max: u32, step: u32) -> Result<(), SettingsError> {
    if v < min || v > max {
        return Err(SettingsError::invalid_code(
            key,
            ErrorCode::SettingRange,
            format!("must be between {min} and {max}"),
        )
        .with_param("min", min)
        .with_param("max", max));
    }
    if step > 1 && !(v - min).is_multiple_of(step) {
        return Err(SettingsError::invalid_code(
            key,
            ErrorCode::SettingStep,
            format!("must be a multiple of {step}"),
        )
        .with_param("step", step));
    }
    Ok(())
}

impl Settings {
    /// The display mode in effect: "read text only" never draws an overlay over
    /// the original text, it uses the result panel; the saved `translate.display`
    /// stays as the user set it (SPEC-040 AC-040-22).
    pub fn effective_display(&self) -> DisplayMode {
        if self.translate.ocr_only {
            DisplayMode::Panel
        } else {
            self.translate.display
        }
    }

    /// Canonical spelling before validation: color codes in lower case (AC-036-51).
    pub fn normalize(&mut self) {
        for c in [
            &mut self.appearance.frame_color,
            &mut self.overlay.bg_color,
            &mut self.overlay.text_color,
        ] {
            *c = c.to_ascii_lowercase();
        }
    }

    /// Checks every value against SPEC-008 §3. `cpu_cores` bounds `cpu_threads`.
    pub fn validate(&self, cpu_cores: u32) -> Result<(), SettingsError> {
        if let Err(e) = self.network.proxy.validate() {
            return Err(invalid(&format!("network.proxy.{}", e.field), e.code));
        }
        let r = &self.realtime;
        range("realtime.debounce_ms", r.debounce_ms, 100, 2000, 50)?;
        range("realtime.capture_fps", r.capture_fps, 1, 10, 1)?;
        range("realtime.keep_result_ms", r.keep_result_ms, 0, 5000, 250)?;
        range("realtime.context_sentences", r.context_sentences, 0, 3, 1)?;
        range("overlay.font_scale", self.overlay.font_scale, 80, 150, 1)?;
        range(
            "overlay.background_opacity",
            self.overlay.background_opacity,
            0,
            100,
            1,
        )?;
        color("appearance.frame_color", &self.appearance.frame_color)?;
        color("overlay.bg_color", &self.overlay.bg_color)?;
        color("overlay.text_color", &self.overlay.text_color)?;
        range(
            "performance.cpu_threads",
            self.performance.cpu_threads,
            0,
            cpu_cores.max(1),
            1,
        )?;
        if !UNLOAD_AFTER_MIN_CHOICES.contains(&self.performance.unload_after_min) {
            return Err(SettingsError::invalid_code(
                "performance.unload_after_min",
                ErrorCode::SettingKeepValues,
                "must be 0, 3, 5, 10, 30 or 60",
            ));
        }
        if self.translate.source.lang() == Some(self.translate.target) {
            return Err(SettingsError::invalid_code(
                "translate.target",
                ErrorCode::SettingTargetSame,
                "the target language must differ from the source language",
            ));
        }
        let mac = cfg!(target_os = "macos");
        // (key, label, accelerator) of every assigned shortcut. The two new
        // ones may be empty = unassigned (AC-008-14); the first two may not.
        let mut assigned: Vec<(&'static str, &'static str, Accelerator)> = Vec::new();
        for (key, label, value, optional) in [
            (
                "shortcuts.select_region",
                "select_region",
                &self.shortcuts.select_region,
                false,
            ),
            (
                "shortcuts.toggle_translate",
                "toggle_translate",
                &self.shortcuts.toggle_translate,
                false,
            ),
            (
                "shortcuts.toggle_frame",
                "toggle_frame",
                &self.shortcuts.toggle_frame,
                true,
            ),
            (
                "shortcuts.clear_region",
                "clear_region",
                &self.shortcuts.clear_region,
                true,
            ),
            (
                "shortcuts.copy_source",
                "copy_source",
                &self.shortcuts.copy_source,
                true,
            ),
            (
                "shortcuts.copy_translation",
                "copy_translation",
                &self.shortcuts.copy_translation,
                true,
            ),
            (
                "shortcuts.edit_context",
                "edit_context",
                &self.shortcuts.edit_context,
                true,
            ),
            (
                "shortcuts.hold_translation",
                "hold_translation",
                &self.shortcuts.hold_translation,
                true,
            ),
            (
                "shortcuts.toggle_ocr_only",
                "toggle_ocr_only",
                &self.shortcuts.toggle_ocr_only,
                true,
            ),
        ] {
            if optional && value.is_empty() {
                continue;
            }
            let a: Accelerator =
                value
                    .parse()
                    .map_err(|e: super::shortcut::ShortcutParseError| {
                        let err = SettingsError::invalid_code(key, e.code(), e.to_string());
                        match e {
                            super::shortcut::ShortcutParseError::BadKey(t) => {
                                err.with_param("token", t)
                            }
                            _ => err,
                        }
                    })?;
            if let Some((_, other, _)) = assigned
                .iter()
                .find(|(_, _, b)| b.resolved(mac) == a.resolved(mac))
            {
                return Err(SettingsError::invalid_code(
                    key,
                    ErrorCode::SettingShortcutConflict,
                    format!("clashes with the {other} shortcut"),
                )
                .with_param("other", *other));
            }
            assigned.push((key, label, a));
        }
        range(
            "history.retention_days",
            self.history.retention_days,
            1,
            3650,
            1,
        )?;
        if self.shortcuts.pinned_regions {
            for n in 1..=super::shortcut::PINNED_SLOTS {
                let pinned = super::shortcut::pinned_accelerator(n)
                    .parse::<Accelerator>()
                    .expect("valid accelerator")
                    .resolved(mac);
                for (key, _, a) in &assigned {
                    if a.resolved(mac) == pinned {
                        return Err(SettingsError::invalid_code(
                            *key,
                            ErrorCode::SettingShortcutPinnedConflict,
                            "clashes with the pinned-region switch keys",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_008_01_defaults_match_spec_table() {
        let s = Settings::default();
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "translate": { "source": "auto", "target": "vi", "display": "panel", "disk_cache": true, "ocr_only": false },
                "realtime": {
                    "debounce_ms": 300, "capture_fps": 3, "sensitivity": "medium",
                    "keep_result_ms": 1500, "context_sentences": 1
                },
                "overlay": {
                    "font_scale": 100, "background_opacity": 85,
                    "float_window": true, "float_show_original": false,
                    "bg_color": "", "text_color": ""
                },
                "shortcuts": {
                    "select_region": "CmdOrCtrl+Shift+E",
                    "toggle_translate": "CmdOrCtrl+Shift+T",
                    "toggle_frame": "CmdOrCtrl+Shift+H",
                    "clear_region": "",
                    "copy_source": "CmdOrCtrl+Alt+Shift+O",
                    "copy_translation": "CmdOrCtrl+Alt+Shift+T",
                    "edit_context": "",
                    "hold_translation": "",
                    "toggle_ocr_only": "",
                    "pinned_regions": !cfg!(target_os = "windows")
                },
                "performance": { "cpu_threads": 0, "battery_saver": "auto", "unload_after_min": 10, "compute_device": "auto" },
                "appearance": { "theme": "system", "ui_language": "vi", "frame_color": "" },
                "onboarding": { "completed": false },
                "history": { "enabled": false, "retention_days": 90 },
                "background": { "run_in_background": true, "launch_at_login": false, "hide_dock_icon": true },
                "data": { "auto_update": true },
                "dictionary": { "meaning_lang": "auto" },
                "network": { "proxy": { "mode": "system", "kind": "http", "host": "", "port": 0, "username": "", "bypass": crate::net::proxy::DEFAULT_BYPASS } }
            })
        );
        assert_eq!(s.validate(8), Ok(()));
    }

    #[test]
    fn ac_009_11_pinned_region_keys_default_off_on_windows_only() {
        assert!(!pinned_regions_default(true));
        assert!(pinned_regions_default(false));
        assert_eq!(
            Settings::default().shortcuts.pinned_regions,
            !cfg!(target_os = "windows")
        );
        // An old file without the key gets this OS default; the user can still turn it on.
        let s: Settings = serde_json::from_value(serde_json::json!({"shortcuts": {}})).unwrap();
        assert_eq!(s.shortcuts.pinned_regions, !cfg!(target_os = "windows"));
        let s: Settings =
            serde_json::from_value(serde_json::json!({"shortcuts": {"pinned_regions": true}}))
                .unwrap();
        assert!(s.shortcuts.pinned_regions);
    }

    #[test]
    fn ac_008_02_out_of_range_values_are_rejected() {
        type Mutate = Box<dyn Fn(&mut Settings)>;
        let cases: Vec<(&str, Mutate)> = vec![
            (
                "realtime.debounce_ms",
                Box::new(|s| s.realtime.debounce_ms = 50),
            ),
            (
                "realtime.debounce_ms",
                Box::new(|s| s.realtime.debounce_ms = 325),
            ),
            (
                "realtime.capture_fps",
                Box::new(|s| s.realtime.capture_fps = 0),
            ),
            (
                "realtime.capture_fps",
                Box::new(|s| s.realtime.capture_fps = 11),
            ),
            (
                "realtime.keep_result_ms",
                Box::new(|s| s.realtime.keep_result_ms = 5250),
            ),
            (
                "realtime.context_sentences",
                Box::new(|s| s.realtime.context_sentences = 4),
            ),
            (
                "overlay.font_scale",
                Box::new(|s| s.overlay.font_scale = 79),
            ),
            (
                "overlay.background_opacity",
                Box::new(|s| s.overlay.background_opacity = 101),
            ),
            (
                "performance.cpu_threads",
                Box::new(|s| s.performance.cpu_threads = 9),
            ),
            (
                "performance.unload_after_min",
                Box::new(|s| s.performance.unload_after_min = 7),
            ),
            (
                "shortcuts.select_region",
                Box::new(|s| s.shortcuts.select_region = "E".into()),
            ),
        ];
        for (key, mutate) in cases {
            let mut s = Settings::default();
            mutate(&mut s);
            match s.validate(8) {
                Err(SettingsError::InvalidSetting { key: k, .. }) => assert_eq!(k, key),
                other => panic!("{key}: expected invalid, got {other:?}"),
            }
        }
    }

    #[test]
    fn ac_008_07_target_must_differ_from_explicit_source() {
        let mut s = Settings::default();
        s.translate.source = SourceLang::Vi;
        s.translate.target = Lang::Vi;
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "translate.target"
        ));
        s.translate.source = SourceLang::Auto;
        assert_eq!(s.validate(8), Ok(()), "auto source allows any target");
    }

    #[test]
    fn ac_009_01_history_is_off_by_default_and_retention_is_bounded() {
        let s = Settings::default();
        assert!(!s.history.enabled);
        assert_eq!(s.history.retention_days, 90);
        for (days, ok) in [(0, false), (1, true), (3650, true), (3651, false)] {
            let mut s = Settings::default();
            s.history.retention_days = days;
            assert_eq!(s.validate(8).is_ok(), ok, "{days}");
        }
    }

    #[test]
    fn ac_009_10_shortcuts_may_not_take_a_pinned_region_key_while_enabled() {
        let mut s = Settings::default();
        s.shortcuts.pinned_regions = true; // default is off on Windows (AC-009-11)
        s.shortcuts.toggle_translate = "Alt+CmdOrCtrl+3".into();
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.toggle_translate"
        ));
        s.shortcuts.pinned_regions = false;
        assert_eq!(s.validate(8), Ok(()), "group off: the key is free");
        // The platform spelling of the same key is caught too.
        s.shortcuts.pinned_regions = true;
        s.shortcuts.toggle_translate = if cfg!(target_os = "macos") {
            "Super+Alt+5".into()
        } else {
            "Ctrl+Alt+5".into()
        };
        assert!(s.validate(8).is_err());
    }

    #[test]
    fn ac_008_14_new_shortcut_defaults_and_old_files_load() {
        let d = Settings::default();
        assert_eq!(d.shortcuts.toggle_frame, "CmdOrCtrl+Shift+H");
        assert_eq!(d.shortcuts.clear_region, "");
        let s: Settings = serde_json::from_value(
            serde_json::json!({"shortcuts": {"select_region": "Alt+Shift+R"}}),
        )
        .unwrap();
        assert_eq!(s.shortcuts.toggle_frame, "CmdOrCtrl+Shift+H");
        assert_eq!(s.shortcuts.clear_region, "");
        assert_eq!(s.validate(8), Ok(()));
        let names: Vec<_> = super::super::ShortcutAction::all()
            .map(|a| a.name())
            .collect();
        assert!(names.contains(&"toggle_frame".to_string()));
        assert!(names.contains(&"clear_region".to_string()));
    }

    #[test]
    fn ac_008_19_new_shortcuts_may_not_collide_with_each_other_or_pinned_keys() {
        let mut s = Settings::default();
        s.shortcuts.clear_region = "shift+cmdorctrl+h".into();
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.clear_region"
        ));
        s.shortcuts.clear_region = String::new();
        assert_eq!(s.validate(8), Ok(()));
        s.shortcuts.pinned_regions = true;
        s.shortcuts.clear_region = "CmdOrCtrl+Alt+4".into();
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.clear_region"
        ));
        s.shortcuts.pinned_regions = false;
        assert_eq!(s.validate(8), Ok(()));
        // select_region / toggle_translate cannot be empty.
        let mut s = Settings::default();
        s.shortcuts.select_region = String::new();
        assert!(s.validate(8).is_err());
    }

    #[test]
    fn ac_008_21_copy_shortcuts_have_defaults_and_old_files_load() {
        let d = Settings::default();
        assert_eq!(d.shortcuts.copy_source, "CmdOrCtrl+Alt+Shift+O");
        assert_eq!(d.shortcuts.copy_translation, "CmdOrCtrl+Alt+Shift+T");
        let old: Settings = serde_json::from_value(
            serde_json::json!({"shortcuts": {"select_region": "Alt+Shift+R"}}),
        )
        .unwrap();
        assert_eq!(old.shortcuts.copy_source, "CmdOrCtrl+Alt+Shift+O");
        assert_eq!(old.shortcuts.copy_translation, "CmdOrCtrl+Alt+Shift+T");
        assert_eq!(old.validate(8), Ok(()));
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(
            json["shortcuts"]["copy_source"],
            serde_json::json!("CmdOrCtrl+Alt+Shift+O")
        );
        let names: Vec<_> = super::super::ShortcutAction::all()
            .map(|a| a.name())
            .collect();
        assert!(names.contains(&"copy_source".to_string()));
        assert!(names.contains(&"copy_translation".to_string()));
    }

    /// AC-038-90: `edit_context` is unassigned by default, old files load, the
    /// action exists and an empty value never collides.
    #[test]
    fn ac_038_90_edit_context_is_unassigned_by_default_and_old_files_load() {
        assert_eq!(Settings::default().shortcuts.edit_context, "");
        let old: Settings = serde_json::from_value(
            serde_json::json!({"shortcuts": {"select_region": "Alt+Shift+R"}}),
        )
        .unwrap();
        assert_eq!(old.shortcuts.edit_context, "");
        assert_eq!(old.validate(8), Ok(()));
        assert!(
            super::super::ShortcutAction::all()
                .any(|a| a.name() == "edit_context"
                    && a == super::super::ShortcutAction::EditContext)
        );
        // Taken by another action: duplicate error on the new key.
        let mut s = Settings::default();
        s.shortcuts.edit_context = "shift+cmdorctrl+h".into();
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.edit_context"
        ));
        // And it may not take a pinned-region key while that group is on.
        let mut s = Settings::default();
        s.shortcuts.pinned_regions = true;
        s.shortcuts.edit_context = "CmdOrCtrl+Alt+4".into();
        assert!(s.validate(8).is_err());
    }

    /// AC-039-57: `hold_translation` is unassigned by default, old files load, the
    /// action exists, and a taken key is refused.
    #[test]
    fn ac_039_57_hold_translation_is_unassigned_by_default_and_old_files_load() {
        assert_eq!(Settings::default().shortcuts.hold_translation, "");
        let old: Settings = serde_json::from_value(
            serde_json::json!({"shortcuts": {"select_region": "Alt+Shift+R"}}),
        )
        .unwrap();
        assert_eq!(old.shortcuts.hold_translation, "");
        assert_eq!(old.validate(8), Ok(()));
        assert!(
            super::super::ShortcutAction::all().any(|a| a.name() == "hold_translation"
                && a == super::super::ShortcutAction::HoldTranslation)
        );
        let mut s = Settings::default();
        s.shortcuts.hold_translation = "shift+cmdorctrl+h".into();
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.hold_translation"
        ));
    }

    /// AC-040-01: `translate.ocr_only` is off and `toggle_ocr_only` unassigned by
    /// default, old files load, the action exists and a taken key is refused.
    #[test]
    fn ac_040_01_ocr_only_defaults_old_files_and_shortcut_action() {
        assert!(!Settings::default().translate.ocr_only);
        assert_eq!(Settings::default().shortcuts.toggle_ocr_only, "");
        let old: Settings = serde_json::from_value(
            serde_json::json!({"translate": {"target": "ja"}, "shortcuts": {"select_region": "Alt+Shift+R"}}),
        )
        .unwrap();
        assert!(!old.translate.ocr_only);
        assert_eq!(old.shortcuts.toggle_ocr_only, "");
        assert_eq!(old.validate(8), Ok(()));
        assert!(
            super::super::ShortcutAction::all().any(|a| a.name() == "toggle_ocr_only"
                && a == super::super::ShortcutAction::ToggleOcrOnly)
        );
        let mut s = Settings::default();
        s.shortcuts.toggle_ocr_only = "shift+cmdorctrl+h".into();
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.toggle_ocr_only"
        ));
    }

    fn shortcut_field(s: &mut Settings, i: usize) -> &mut String {
        match i {
            0 => &mut s.shortcuts.select_region,
            1 => &mut s.shortcuts.toggle_translate,
            2 => &mut s.shortcuts.toggle_frame,
            3 => &mut s.shortcuts.clear_region,
            4 => &mut s.shortcuts.copy_source,
            5 => &mut s.shortcuts.copy_translation,
            _ => &mut s.shortcuts.edit_context,
        }
    }

    /// AC-008-23: every ordered pair of the 7 actions (SPEC-038 added
    /// `edit_context`), compared after normalisation (different case / modifier order).
    #[test]
    fn ac_008_23_no_two_of_the_seven_actions_may_share_a_key() {
        let keys = [
            "CmdOrCtrl+Shift+E",
            "CmdOrCtrl+Shift+T",
            "CmdOrCtrl+Shift+H",
            "CmdOrCtrl+Alt+X",
            "CmdOrCtrl+Alt+Shift+O",
            "CmdOrCtrl+Alt+Shift+T",
            "CmdOrCtrl+Alt+Y",
        ];
        for a in 0..7 {
            for b in 0..7 {
                let mut s = Settings::default();
                for (i, k) in keys.iter().enumerate() {
                    *shortcut_field(&mut s, i) = (*k).to_string();
                }
                assert_eq!(s.validate(8), Ok(()), "baseline");
                if a == b {
                    continue;
                }
                // Same key, spelled differently.
                *shortcut_field(&mut s, a) =
                    keys[b].to_lowercase().replace("cmdorctrl", "CMDORCTRL");
                match s.validate(8) {
                    Err(SettingsError::InvalidSetting { code, .. }) => {
                        assert_eq!(code, ErrorCode::SettingShortcutConflict, "{a}/{b}")
                    }
                    other => panic!("{a}/{b}: expected a duplicate error, got {other:?}"),
                }
            }
        }
    }

    #[test]
    fn ac_008_23_copy_shortcut_may_not_take_a_pinned_region_key_while_enabled() {
        let mut s = Settings::default();
        s.shortcuts.copy_source = "Alt+CmdOrCtrl+5".into();
        s.shortcuts.pinned_regions = true;
        assert!(matches!(
            s.validate(8),
            Err(SettingsError::InvalidSetting { ref key, .. }) if key == "shortcuts.copy_source"
        ));
        s.shortcuts.pinned_regions = false;
        assert_eq!(s.validate(8), Ok(()));
        // Unassigned copy shortcuts never collide.
        s.shortcuts.copy_source = String::new();
        s.shortcuts.copy_translation = String::new();
        s.shortcuts.pinned_regions = true;
        assert_eq!(s.validate(8), Ok(()));
    }

    #[test]
    fn ac_008_13_cpu_threads_bounded_by_cores() {
        let mut s = Settings::default();
        s.performance.cpu_threads = 4;
        assert_eq!(s.validate(4), Ok(()));
        assert!(s.validate(2).is_err());
    }

    #[test]
    fn ac_021_43_invalid_performance_values_name_their_key() {
        let mut s = Settings::default();
        s.performance.unload_after_min = 7;
        match s.validate(8) {
            Err(SettingsError::InvalidSetting { key, .. }) => {
                assert_eq!(key, "performance.unload_after_min")
            }
            other => panic!("expected invalid, got {other:?}"),
        }
        for ok in UNLOAD_AFTER_MIN_CHOICES {
            let mut s = Settings::default();
            s.performance.unload_after_min = ok;
            assert_eq!(s.validate(8), Ok(()));
        }
        // "eco" is not a mode: serde rejects it (the store maps that to the key path).
        let bad: Result<Settings, _> =
            serde_json::from_value(serde_json::json!({"performance": {"battery_saver": "eco"}}));
        assert!(bad.is_err());
    }
}
