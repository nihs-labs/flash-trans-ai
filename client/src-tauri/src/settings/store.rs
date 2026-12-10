//! Persistence, validation and change notification for settings (SPEC-008).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

use super::SettingsError;
use super::model::Settings;
use super::shortcut::{ShortcutAction, ShortcutHost, ShortcutIssue};
use crate::i18n::ErrorCode;

/// Receives the full settings after every successful change (`settings://changed`).
pub trait SettingsSink: Send + Sync {
    fn changed(&self, settings: &Settings);
}

struct Inner {
    settings: Settings,
    /// Accelerators currently registered with the OS, per action.
    registered: BTreeMap<ShortcutAction, String>,
    issues: Vec<ShortcutIssue>,
    suspended: bool,
}

pub struct SettingsStore {
    path: PathBuf,
    cpu_cores: u32,
    sink: Arc<dyn SettingsSink>,
    shortcuts: Arc<dyn ShortcutHost>,
    /// True when the file on disk was unreadable and defaults were used (AC-008-04).
    recovered: bool,
    /// The file had no `onboarding` key (older version or no file): AC-010-09.
    onboarding_missing: bool,
    inner: Mutex<Inner>,
}

/// Normalized accelerator `action` should own, or None when its group is off
/// (pinned-region keys, SPEC-009 AC-009-10).
fn accel_of(s: &Settings, action: ShortcutAction) -> Option<String> {
    match action {
        ShortcutAction::SelectRegion => Some(normalized(&s.shortcuts.select_region)),
        ShortcutAction::ToggleTranslate => Some(normalized(&s.shortcuts.toggle_translate)),
        ShortcutAction::ToggleFrame => optional_accel(&s.shortcuts.toggle_frame),
        ShortcutAction::ClearRegion => optional_accel(&s.shortcuts.clear_region),
        ShortcutAction::CopySource => optional_accel(&s.shortcuts.copy_source),
        ShortcutAction::CopyTranslation => optional_accel(&s.shortcuts.copy_translation),
        ShortcutAction::EditContext => optional_accel(&s.shortcuts.edit_context),
        ShortcutAction::HoldTranslation => optional_accel(&s.shortcuts.hold_translation),
        ShortcutAction::ToggleOcrOnly => optional_accel(&s.shortcuts.toggle_ocr_only),
        ShortcutAction::SwitchRegion(n) => s
            .shortcuts
            .pinned_regions
            .then(|| normalized(&super::shortcut::pinned_accelerator(n))),
    }
}

/// `""` means unassigned (AC-008-14) and owns no key.
fn optional_accel(v: &str) -> Option<String> {
    (!v.is_empty()).then(|| normalized(v))
}

/// Canonical spelling so "cmdorctrl+shift+e" and "CmdOrCtrl+Shift+E" compare equal.
fn normalized(accel: &str) -> String {
    accel
        .parse::<super::shortcut::Accelerator>()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| accel.to_string())
}

fn shortcut_key(action: ShortcutAction) -> &'static str {
    match action {
        ShortcutAction::SelectRegion => "shortcuts.select_region",
        ShortcutAction::ToggleTranslate => "shortcuts.toggle_translate",
        ShortcutAction::ToggleFrame => "shortcuts.toggle_frame",
        ShortcutAction::ClearRegion => "shortcuts.clear_region",
        ShortcutAction::CopySource => "shortcuts.copy_source",
        ShortcutAction::CopyTranslation => "shortcuts.copy_translation",
        ShortcutAction::EditContext => "shortcuts.edit_context",
        ShortcutAction::HoldTranslation => "shortcuts.hold_translation",
        ShortcutAction::ToggleOcrOnly => "shortcuts.toggle_ocr_only",
        ShortcutAction::SwitchRegion(_) => "shortcuts.pinned_regions",
    }
}

fn io(e: impl std::fmt::Display) -> SettingsError {
    SettingsError::Io {
        message: e.to_string(),
    }
}

/// True when the file does not exist or has no top-level `onboarding` key.
fn onboarding_missing(path: &Path) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .is_none_or(|v| v.get("onboarding").is_none())
}

/// What the file says about `appearance.ui_language` (SPEC-030 AC-030-02..05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiLangState {
    /// No file, or one that cannot be read at all: ask the OS.
    NoFile,
    /// A file from before SPEC-030: keep the Vietnamese UI the user knows (Q2).
    Missing,
    /// Not `vi` / `en` / `ja` (or the wrong type): ask the OS again, keep the rest.
    Invalid,
    Valid,
}

fn ui_language_state(path: &Path) -> UiLangState {
    let Some(v) = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return UiLangState::NoFile;
    };
    match v.pointer("/appearance/ui_language") {
        None => UiLangState::Missing,
        Some(Value::String(s)) if matches!(s.as_str(), "vi" | "en" | "ja") => UiLangState::Valid,
        Some(_) => UiLangState::Invalid,
    }
}

/// The valid `appearance.ui_language` in the raw file, if it has one.
fn stored_ui_language(path: &Path) -> Option<crate::i18n::UiLang> {
    let v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    serde_json::from_value(v.pointer("/appearance/ui_language")?.clone()).ok()
}

/// Removes a bad `appearance.ui_language` so the other keys survive (AC-030-05).
fn drop_invalid_ui_language(v: &mut Value) {
    let Some(app) = v.get_mut("appearance").and_then(Value::as_object_mut) else {
        return;
    };
    let valid = matches!(
        app.get("ui_language"),
        Some(Value::String(s)) if matches!(s.as_str(), "vi" | "en" | "ja")
    );
    if !valid {
        app.remove("ui_language");
    }
}

/// Reads settings; a corrupt / invalid file is moved to `settings.json.bak`.
fn load(path: &Path, cpu_cores: u32) -> (Settings, bool) {
    let Ok(bytes) = std::fs::read(path) else {
        return (Settings::default(), false);
    };
    let parsed: Result<Settings, String> = serde_json::from_slice::<Value>(&bytes)
        .map_err(|e| e.to_string())
        .and_then(|mut v| {
            drop_invalid_ui_language(&mut v);
            serde_json::from_value::<Settings>(v).map_err(|e| e.to_string())
        })
        .and_then(|mut s: Settings| {
            s.normalize(); // a hand-edited upper case colour code is still fine
            s.validate(cpu_cores).map(|()| s).map_err(|e| e.to_string())
        });
    match parsed {
        Ok(s) => (s, false),
        Err(why) => {
            eprintln!(
                "[settings] {} is invalid ({why}); using defaults",
                path.display()
            );
            let mut bak = path.as_os_str().to_owned();
            bak.push(".bak");
            let _ = std::fs::rename(path, PathBuf::from(bak));
            (Settings::default(), true)
        }
    }
}

/// Recursively merges `patch` into `base`, rejecting keys that do not exist.
fn merge(base: &mut Value, patch: &Value, prefix: &str) -> Result<(), SettingsError> {
    let (Value::Object(base), Value::Object(patch)) = (base, patch) else {
        return Err(SettingsError::invalid_code(
            prefix.trim_end_matches('.'),
            ErrorCode::SettingInvalidObject,
            "must be an object",
        ));
    };
    for (k, v) in patch {
        let key = format!("{prefix}{k}");
        let Some(slot) = base.get_mut(k) else {
            return Err(SettingsError::invalid_code(
                key,
                ErrorCode::SettingUnknownKey,
                "no such setting",
            ));
        };
        if slot.is_object() {
            merge(slot, v, &format!("{key}."))?;
        } else {
            *slot = v.clone();
        }
    }
    Ok(())
}

impl SettingsStore {
    /// Loads settings from `path` and registers the shortcuts. Registration
    /// failures do not fail startup; they are reported by [`Self::shortcut_issues`].
    pub fn open(
        path: impl Into<PathBuf>,
        cpu_cores: u32,
        sink: Arc<dyn SettingsSink>,
        shortcuts: Arc<dyn ShortcutHost>,
    ) -> Self {
        Self::open_with_locale(
            path,
            cpu_cores,
            sink,
            shortcuts,
            sys_locale::get_locale().as_deref(),
        )
    }

    /// [`Self::open`] with the OS locale given, so tests can fake it. The UI
    /// language is chosen from it only when the file has no valid value; the
    /// choice is written to the file right away (AC-030-02..05).
    pub fn open_with_locale(
        path: impl Into<PathBuf>,
        cpu_cores: u32,
        sink: Arc<dyn SettingsSink>,
        shortcuts: Arc<dyn ShortcutHost>,
        os_locale: Option<&str>,
    ) -> Self {
        let path = path.into();
        let onboarding_missing = onboarding_missing(&path);
        let ui_state = ui_language_state(&path);
        let stored = stored_ui_language(&path);
        let (mut settings, recovered) = load(&path, cpu_cores);
        if let (true, Some(kept)) = (recovered, stored) {
            // A file that could not be read as a whole still told us the user's language.
            settings.appearance.ui_language = kept;
        } else if matches!(ui_state, UiLangState::NoFile | UiLangState::Invalid) || recovered {
            settings.appearance.ui_language = crate::i18n::ui_language_from_os_locale(os_locale);
        }
        let mut registered = BTreeMap::new();
        let mut issues = Vec::new();
        for action in ShortcutAction::all() {
            let Some(accel) = accel_of(&settings, action) else {
                continue;
            };
            match shortcuts.register(action, &accel) {
                Ok(()) => {
                    registered.insert(action, accel);
                }
                Err(error) => issues.push(ShortcutIssue {
                    action,
                    accelerator: accel,
                    error,
                }),
            }
        }
        let store = Self {
            path,
            cpu_cores,
            sink,
            shortcuts,
            recovered,
            onboarding_missing,
            inner: Mutex::new(Inner {
                settings: settings.clone(),
                registered,
                issues,
                suspended: false,
            }),
        };
        if (ui_state != UiLangState::Valid || recovered)
            && let Err(e) = store.persist(&settings)
        {
            eprintln!("[settings] could not save the UI language: {e}");
        }
        store
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self) -> Settings {
        self.lock().settings.clone()
    }

    pub fn recovered(&self) -> bool {
        self.recovered
    }

    pub fn shortcut_issues(&self) -> Vec<ShortcutIssue> {
        self.lock().issues.clone()
    }

    /// Accelerator actually registered for `action` (None if registration failed).
    pub fn registered(&self, action: ShortcutAction) -> Option<String> {
        self.lock().registered.get(&action).cloned()
    }

    /// Applies a partial update such as `{"realtime": {"debounce_ms": 500}}`.
    pub fn update(&self, patch: &Value) -> Result<Settings, SettingsError> {
        let mut g = self.lock();
        let mut merged = serde_json::to_value(&g.settings).map_err(io)?;
        merge(&mut merged, patch, "")?;
        let mut next: Settings = serde_path_to_error::deserialize(merged)
            .map_err(|e| SettingsError::invalid(e.path().to_string(), e.inner().to_string()))?;
        next.normalize();
        let out = self.commit(&mut g, next)?;
        drop(g);
        self.notify(&out);
        Ok(out)
    }

    /// Flips `translate.ocr_only` and saves it: the `toggle_ocr_only` shortcut and
    /// the tray item (SPEC-040 AC-040-04, 05). One change event. Returns the new value.
    pub fn toggle_ocr_only(&self) -> Result<bool, SettingsError> {
        let mut g = self.lock();
        let mut next = g.settings.clone();
        next.translate.ocr_only = !next.translate.ocr_only;
        let on = next.translate.ocr_only;
        let out = self.commit(&mut g, next)?;
        drop(g);
        self.notify(&out);
        Ok(on)
    }

    /// Restores every default, shortcuts included (AC-008-11). The onboarding
    /// state is app state, not a preference, and is kept (AC-010-09).
    pub fn reset(&self) -> Result<Settings, SettingsError> {
        let mut g = self.lock();
        // The UI language is a choice about the app, like the onboarding state: it stays (AC-030-07).
        let mut next = Settings {
            onboarding: g.settings.onboarding.clone(),
            ..Settings::default()
        };
        next.appearance.ui_language = g.settings.appearance.ui_language;
        let out = self.commit(&mut g, next)?;
        drop(g);
        self.notify(&out);
        Ok(out)
    }

    /// Decides `onboarding.completed` for a settings file written before
    /// SPEC-010 (or no file yet): users who already have an active translation
    /// model skip the guide. The decision is saved so it is made only once
    /// (AC-010-09). Returns the resulting value.
    pub fn migrate_onboarding(&self, has_active_translate: bool) -> bool {
        let mut g = self.lock();
        if !self.onboarding_missing {
            return g.settings.onboarding.completed;
        }
        let mut next = g.settings.clone();
        next.onboarding.completed = has_active_translate;
        match self.persist(&next) {
            Ok(()) => g.settings = next,
            Err(e) => {
                eprintln!("[settings] could not save onboarding migration: {e}");
                g.settings = next; // still applies for this run
            }
        }
        g.settings.onboarding.completed
    }

    /// `settings://changed` is emitted after the lock is released: Tauri runs
    /// Rust listeners synchronously and they read the settings (review fix).
    fn notify(&self, s: &Settings) {
        self.sink.changed(s);
    }

    fn commit(&self, g: &mut Inner, next: Settings) -> Result<Settings, SettingsError> {
        next.validate(self.cpu_cores)?;

        // Only shortcuts whose (normalized) accelerator actually changed are
        // touched. An unchanged shortcut that failed at startup stays reported in
        // `issues` and does not block unrelated saves (review fix).
        let changed: Vec<(ShortcutAction, Option<String>)> = ShortcutAction::all()
            .filter(|&a| accel_of(&next, a) != accel_of(&g.settings, a))
            .map(|a| (a, accel_of(&next, a)))
            .collect();

        // Release the old keys first so two actions can swap shortcuts.
        let released: Vec<(ShortcutAction, String)> = changed
            .iter()
            .filter_map(|(a, _)| g.registered.get(a).map(|old| (*a, old.clone())))
            .collect();
        if !g.suspended {
            for (_, old) in &released {
                self.shortcuts.unregister(old);
            }
        }
        let rollback = |newly: &[(ShortcutAction, String)]| {
            if g.suspended {
                return;
            }
            for (_, accel) in newly {
                self.shortcuts.unregister(accel);
            }
            for (a, old) in &released {
                let _ = self.shortcuts.register(*a, old);
            }
        };

        let mut newly: Vec<(ShortcutAction, String)> = Vec::new();
        if !g.suspended {
            for (action, want) in &changed {
                let Some(want) = want else { continue };
                if let Err(error) = self.shortcuts.register(*action, want) {
                    rollback(&newly);
                    return Err(SettingsError::invalid_code(
                        shortcut_key(*action),
                        ErrorCode::ShortcutTaken,
                        format!("could not register {want} ({error}); another app may be using it"),
                    )
                    .with_param("accelerator", want.as_str()));
                }
                newly.push((*action, want.clone()));
            }
        }

        if let Err(e) = self.persist(&next) {
            rollback(&newly);
            return Err(e);
        }

        for (action, accel) in changed {
            match accel {
                Some(accel) => g.registered.insert(action, accel),
                None => g.registered.remove(&action),
            };
            g.issues.retain(|i| i.action != action);
        }
        g.settings = next.clone();
        Ok(next)
    }

    /// Temporarily releases every global shortcut, e.g. while the user records a
    /// new one, so pressing the old combination does not trigger it.
    pub fn suspend_shortcuts(&self, suspend: bool) {
        let mut g = self.lock();
        if g.suspended == suspend {
            return;
        }
        g.suspended = suspend;
        for accel in g.registered.values() {
            if suspend {
                self.shortcuts.unregister(accel);
            }
        }
        if !suspend {
            let entries: Vec<_> = g.registered.iter().map(|(a, k)| (*a, k.clone())).collect();
            for (a, k) in entries {
                if let Err(error) = self.shortcuts.register(a, &k) {
                    g.issues.push(ShortcutIssue {
                        action: a,
                        accelerator: k,
                        error,
                    });
                }
            }
        }
    }

    fn persist(&self, s: &Settings) -> Result<(), SettingsError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_vec_pretty(s).map_err(io)?;
        let mut tmp = self.path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The tests compare with `Settings::default()` (Vietnamese UI), whatever the machine's locale is.
    fn open_vi(
        path: impl Into<PathBuf>,
        cpu_cores: u32,
        sink: Arc<dyn SettingsSink>,
        shortcuts: Arc<dyn ShortcutHost>,
    ) -> SettingsStore {
        SettingsStore::open_with_locale(path, cpu_cores, sink, shortcuts, Some("vi-VN"))
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Settings>>);
    impl SettingsSink for Recorder {
        fn changed(&self, s: &Settings) {
            self.0.lock().unwrap().push(s.clone());
        }
    }

    /// Fake OS: accelerators in `taken` belong to "another app".
    #[derive(Default)]
    struct FakeShortcuts {
        taken: Mutex<HashSet<String>>,
        active: Mutex<HashSet<String>>,
    }
    impl ShortcutHost for FakeShortcuts {
        fn register(&self, _a: ShortcutAction, accel: &str) -> Result<(), String> {
            if self.taken.lock().unwrap().contains(accel) {
                return Err("already registered".into());
            }
            self.active.lock().unwrap().insert(accel.to_string());
            Ok(())
        }
        fn unregister(&self, accel: &str) {
            self.active.lock().unwrap().remove(accel);
        }
    }

    fn open(dir: &Path) -> (SettingsStore, Arc<Recorder>, Arc<FakeShortcuts>) {
        let rec = Arc::new(Recorder::default());
        let keys = Arc::new(FakeShortcuts::default());
        let store = open_vi(dir.join("settings.json"), 8, rec.clone(), keys.clone());
        (store, rec, keys)
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::TempDir::new().unwrap()
    }

    #[test]
    fn ac_008_01_first_launch_uses_defaults_without_file() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        assert_eq!(s.get(), Settings::default());
        assert!(!s.recovered());
    }

    #[test]
    fn ac_036_50_color_keys_default_to_empty_and_old_files_get_them() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        let g = s.get();
        assert_eq!(g.appearance.frame_color, "");
        assert_eq!(g.overlay.bg_color, "");
        assert_eq!(g.overlay.text_color, "");
        // A file written before SPEC-036 lacks the keys: they take the default.
        let d2 = tmp();
        std::fs::write(
            d2.path().join("settings.json"),
            r#"{"appearance":{"theme":"dark"},"overlay":{"font_scale":120}}"#,
        )
        .unwrap();
        let (s2, _, _) = open(d2.path());
        assert!(!s2.recovered());
        assert_eq!(s2.get().appearance.frame_color, "");
        assert_eq!(s2.get().overlay.font_scale, 120);
    }

    #[test]
    fn ac_036_51_upper_case_colour_in_a_hand_edited_file_is_loaded_not_discarded() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            r##"{"appearance":{"frame_color":"#FF8800"},"overlay":{"font_scale":120}}"##,
        )
        .unwrap();
        let (s, _, _) = open(d.path());
        assert!(!s.recovered());
        assert_eq!(s.get().appearance.frame_color, "#ff8800");
        assert_eq!(s.get().overlay.font_scale, 120);
    }

    #[test]
    fn ac_036_51_color_values_are_validated_and_lowercased() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        for (value, stored) in [("#ff8800", "#ff8800"), ("#FF8800", "#ff8800"), ("", "")] {
            let out = s
                .update(&serde_json::json!({"appearance": {"frame_color": value}}))
                .unwrap();
            assert_eq!(out.appearance.frame_color, stored);
        }
        s.update(&serde_json::json!({"overlay": {"bg_color": "#112233"}}))
            .unwrap();
        let before = s.get();
        for bad in [
            "red",
            "#fff",
            "#ff880080",
            "rgb(1,2,3)",
            " #ff8800",
            "#gg0000",
        ] {
            for patch in [
                serde_json::json!({"appearance": {"frame_color": bad}}),
                serde_json::json!({"overlay": {"bg_color": bad}}),
                serde_json::json!({"overlay": {"text_color": bad}}),
            ] {
                let err = s.update(&patch).unwrap_err();
                assert!(
                    matches!(err, SettingsError::InvalidSetting { .. }),
                    "{patch}: {err:?}"
                );
            }
        }
        assert_eq!(s.get(), before, "nothing saved by a rejected update");
    }

    #[test]
    fn ac_008_02_invalid_update_is_rejected_and_nothing_saved() {
        let d = tmp();
        let (s, rec, _) = open(d.path());
        for patch in [
            serde_json::json!({"realtime": {"debounce_ms": 50}}),
            serde_json::json!({"realtime": {"capture_fps": 0}}),
            serde_json::json!({"appearance": {"theme": "blue"}}),
            serde_json::json!({"realtime": {"nope": 1}}),
        ] {
            let err = s.update(&patch).unwrap_err();
            assert!(
                matches!(err, SettingsError::InvalidSetting { .. }),
                "{patch}: {err:?}"
            );
        }
        assert_eq!(s.get(), Settings::default());
        assert_eq!(
            read_file(d.path()),
            serde_json::to_value(Settings::default()).unwrap()
        );
        assert!(rec.0.lock().unwrap().is_empty());
    }

    #[test]
    fn ac_021_43_update_rejects_bad_battery_saver_and_unload_with_the_key() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        for (patch, want) in [
            (
                serde_json::json!({"performance": {"battery_saver": "eco"}}),
                "performance.battery_saver",
            ),
            (
                serde_json::json!({"performance": {"unload_after_min": 7}}),
                "performance.unload_after_min",
            ),
        ] {
            let err = s.update(&patch).unwrap_err();
            assert!(
                matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == want),
                "{patch}: {err:?}"
            );
        }
        assert_eq!(s.get(), Settings::default());
        assert_eq!(
            read_file(d.path()),
            serde_json::to_value(Settings::default()).unwrap()
        );
    }

    #[test]
    fn ac_021_44_old_file_without_new_keys_uses_defaults() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            r#"{"performance":{"cpu_threads":2},"realtime":{"capture_fps":5}}"#,
        )
        .unwrap();
        let (s, _, _) = open(d.path());
        let g = s.get();
        assert_eq!(g.performance.cpu_threads, 2);
        assert_eq!(
            g.performance.battery_saver,
            crate::settings::model::BatterySaver::Auto
        );
        assert_eq!(g.performance.unload_after_min, 10);
        assert_eq!(g.realtime.capture_fps, 5);
        assert!(!s.recovered());
    }

    #[test]
    fn ac_044_11_old_file_without_compute_device_is_auto_and_keeps_the_rest() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            r#"{"performance":{"cpu_threads":3,"unload_after_min":30}}"#,
        )
        .unwrap();
        let (s, _, _) = open(d.path());
        let g = s.get();
        assert_eq!(
            g.performance.compute_device,
            crate::compute::ComputeDevice::Auto
        );
        assert_eq!(g.performance.cpu_threads, 3);
        assert_eq!(g.performance.unload_after_min, 30);
        assert!(!s.recovered());
    }

    #[test]
    fn ac_044_12_a_wrong_compute_device_is_refused_with_its_key_and_not_saved() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        let err = s
            .update(&serde_json::json!({"performance": {"compute_device": "tpu"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "performance.compute_device"),
            "{err:?}"
        );
        assert_eq!(s.get(), Settings::default());
        for v in ["auto", "cpu", "gpu", "hybrid"] {
            let out = s
                .update(&serde_json::json!({"performance": {"compute_device": v}}))
                .unwrap();
            assert_eq!(
                serde_json::to_value(out.performance.compute_device).unwrap(),
                serde_json::json!(v)
            );
        }
    }

    #[test]
    fn ac_008_11_reset_brings_compute_device_back_to_auto() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        s.update(&serde_json::json!({"performance": {"compute_device": "gpu"}}))
            .unwrap();
        let out = s.reset().unwrap();
        assert_eq!(
            out.performance.compute_device,
            crate::compute::ComputeDevice::Auto
        );
    }

    #[test]
    fn ac_008_02_type_error_reports_key_path() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        let err = s
            .update(&serde_json::json!({"realtime": {"capture_fps": "fast"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "realtime.capture_fps"),
            "{err:?}"
        );
    }

    #[test]
    fn ac_008_03_settings_survive_restart_and_write_atomically() {
        let d = tmp();
        {
            let (s, _, _) = open(d.path());
            s.update(&serde_json::json!({"realtime": {"debounce_ms": 500}, "appearance": {"theme": "dark"}}))
                .unwrap();
        }
        assert!(!d.path().join("settings.json.tmp").exists());
        let (s, _, _) = open(d.path());
        assert_eq!(s.get().realtime.debounce_ms, 500);
        assert_eq!(s.get().appearance.theme, super::super::Theme::Dark);
    }

    #[test]
    fn ac_008_04_corrupt_file_is_backed_up_and_defaults_used() {
        let d = tmp();
        std::fs::write(d.path().join("settings.json"), b"{ not json").unwrap();
        let (s, _, _) = open(d.path());
        assert!(s.recovered());
        assert_eq!(s.get(), Settings::default());
        assert!(d.path().join("settings.json.bak").exists());
    }

    #[test]
    fn ac_008_04_missing_keys_take_defaults() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            br#"{"realtime": {"debounce_ms": 700}}"#,
        )
        .unwrap();
        let (s, _, _) = open(d.path());
        assert!(!s.recovered());
        assert_eq!(s.get().realtime.debounce_ms, 700);
        assert_eq!(s.get().realtime.capture_fps, 3);
        assert_eq!(s.get().translate, Settings::default().translate);
    }

    #[test]
    fn ac_008_05_successful_update_emits_full_settings() {
        let d = tmp();
        let (s, rec, _) = open(d.path());
        let out = s
            .update(&serde_json::json!({"overlay": {"font_scale": 120}}))
            .unwrap();
        let events = rec.0.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0], out);
        assert_eq!(events[0].overlay.font_scale, 120);
    }

    #[test]
    fn ac_008_07_backend_rejects_target_equal_to_source() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        let err = s
            .update(&serde_json::json!({"translate": {"source": "en", "target": "en"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "translate.target")
        );
    }

    #[test]
    fn ac_008_08_shortcut_change_registers_new_and_releases_old() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {"select_region": "Alt+Shift+R"}}))
            .unwrap();
        let active = keys.active.lock().unwrap();
        assert!(active.contains("Alt+Shift+R"));
        assert!(!active.contains("CmdOrCtrl+Shift+E"));
        drop(active);
        assert_eq!(
            s.registered(ShortcutAction::SelectRegion).as_deref(),
            Some("Alt+Shift+R")
        );
    }

    #[test]
    fn ac_008_08_taken_shortcut_keeps_old_one() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        keys.taken.lock().unwrap().insert("Alt+Shift+R".into());
        let err = s
            .update(&serde_json::json!({"shortcuts": {"select_region": "Alt+Shift+R"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "shortcuts.select_region")
        );
        assert_eq!(s.get().shortcuts.select_region, "CmdOrCtrl+Shift+E");
        assert!(keys.active.lock().unwrap().contains("CmdOrCtrl+Shift+E"));
    }

    #[test]
    fn ac_008_08_shortcut_without_modifier_is_rejected() {
        let d = tmp();
        let (s, _, _) = open(d.path());
        assert!(
            s.update(&serde_json::json!({"shortcuts": {"select_region": "E"}}))
                .is_err()
        );
    }

    #[test]
    fn ac_001_13_failed_startup_shortcut_does_not_block_other_saves() {
        let d = tmp();
        let rec = Arc::new(Recorder::default());
        let keys = Arc::new(FakeShortcuts::default());
        keys.taken
            .lock()
            .unwrap()
            .insert("CmdOrCtrl+Shift+E".into());
        let s = open_vi(d.path().join("settings.json"), 8, rec, keys.clone());
        s.update(&serde_json::json!({"realtime": {"debounce_ms": 500}}))
            .expect("unrelated save works");
        s.reset().expect("reset works too");
        assert_eq!(s.shortcut_issues().len(), 1, "issue still reported");
    }

    #[test]
    fn ac_008_08_two_shortcuts_can_be_swapped_and_spelling_is_normalized() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {
            "select_region": "CmdOrCtrl+Shift+T", "toggle_translate": "CmdOrCtrl+Shift+E"
        }}))
        .expect("swap");
        let total = keys.active.lock().unwrap().len();
        assert_eq!(total, 5 + pinned_keys(&keys));
        s.update(&serde_json::json!({"shortcuts": {"select_region": "shift+cmdorctrl+t"}}))
            .expect("same key, other spelling: no re-registration");
        assert_eq!(
            s.registered(ShortcutAction::SelectRegion).as_deref(),
            Some("CmdOrCtrl+Shift+T")
        );
    }

    #[test]
    fn ac_008_08_shortcuts_are_suspended_while_recording() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.suspend_shortcuts(true);
        assert!(keys.active.lock().unwrap().is_empty());
        s.suspend_shortcuts(false);
        let total = keys.active.lock().unwrap().len();
        assert_eq!(total, 5 + pinned_keys(&keys));
    }

    #[test]
    fn ac_008_11_reset_restores_defaults_including_shortcuts() {
        let d = tmp();
        let (s, rec, keys) = open(d.path());
        s.update(&serde_json::json!({
            "realtime": {"capture_fps": 8},
            "shortcuts": {"select_region": "Alt+Shift+R"}
        }))
        .unwrap();
        let out = s.reset().unwrap();
        assert_eq!(out, Settings::default());
        assert!(keys.active.lock().unwrap().contains("CmdOrCtrl+Shift+E"));
        assert!(!keys.active.lock().unwrap().contains("Alt+Shift+R"));
        assert_eq!(rec.0.lock().unwrap().len(), 2);
    }

    fn read_file(dir: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(dir.join("settings.json")).unwrap()).unwrap()
    }

    #[test]
    fn ac_010_09_old_file_with_active_translate_model_counts_as_completed() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            br#"{"realtime": {"debounce_ms": 700}}"#,
        )
        .unwrap();
        let (s, _, _) = open(d.path());
        assert!(s.migrate_onboarding(true));
        assert!(s.get().onboarding.completed);
        assert_eq!(s.get().realtime.debounce_ms, 700, "other values kept");
        assert_eq!(read_file(d.path())["onboarding"]["completed"], true);
    }

    #[test]
    fn ac_010_09_no_model_means_guide_is_shown_and_decision_saved() {
        let d = tmp();
        let (s, _, _) = open(d.path()); // fresh install: no file
        assert!(!s.migrate_onboarding(false));
        assert_eq!(read_file(d.path())["onboarding"]["completed"], false);
        // A model installed later does not skip the guide on the next start.
        let (s, _, _) = open(d.path());
        assert!(!s.migrate_onboarding(true));
        assert!(!s.get().onboarding.completed);
    }

    #[test]
    fn ac_010_09_existing_key_is_kept_and_reset_keeps_it() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            br#"{"onboarding": {"completed": true}}"#,
        )
        .unwrap();
        let (s, _, _) = open(d.path());
        assert!(s.migrate_onboarding(false));
        s.update(&serde_json::json!({"realtime": {"capture_fps": 8}}))
            .unwrap();
        let out = s.reset().unwrap();
        assert!(out.onboarding.completed, "reset keeps onboarding state");
        assert_eq!(out.realtime, Settings::default().realtime);
    }

    #[test]
    fn ac_010_07_completing_onboarding_is_saved_and_survives_restart() {
        let d = tmp();
        {
            let (s, _, _) = open(d.path());
            s.migrate_onboarding(false);
            s.update(&serde_json::json!({"onboarding": {"completed": true}}))
                .unwrap();
        }
        let (s, _, _) = open(d.path());
        assert!(s.migrate_onboarding(false), "not asked again");
        assert!(s.get().onboarding.completed);
        let err = s
            .update(&serde_json::json!({"onboarding": {"completed": "yes"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "onboarding.completed"),
            "{err:?}"
        );
    }

    #[test]
    fn ac_001_13_failed_startup_registration_is_reported_not_fatal() {
        let d = tmp();
        let rec = Arc::new(Recorder::default());
        let keys = Arc::new(FakeShortcuts::default());
        keys.taken
            .lock()
            .unwrap()
            .insert("CmdOrCtrl+Shift+E".into());
        let s = open_vi(d.path().join("settings.json"), 8, rec, keys);
        let issues = s.shortcut_issues();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].action, ShortcutAction::SelectRegion);
        assert_eq!(s.registered(ShortcutAction::SelectRegion), None);
        assert_eq!(
            s.registered(ShortcutAction::ToggleTranslate).as_deref(),
            Some("CmdOrCtrl+Shift+T")
        );
    }

    #[test]
    fn ac_008_14_old_settings_file_gets_the_new_shortcut_defaults() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            br#"{"shortcuts": {"select_region": "Alt+Shift+R", "toggle_translate": "CmdOrCtrl+Shift+T"}}"#,
        )
        .unwrap();
        let (s, _, keys) = open(d.path());
        assert!(!s.recovered());
        assert_eq!(s.get().shortcuts.toggle_frame, "CmdOrCtrl+Shift+H");
        assert_eq!(s.get().shortcuts.clear_region, "");
        assert!(keys.active.lock().unwrap().contains("CmdOrCtrl+Shift+H"));
        assert_eq!(
            s.registered(ShortcutAction::ToggleFrame).as_deref(),
            Some("CmdOrCtrl+Shift+H")
        );
        assert_eq!(
            s.registered(ShortcutAction::ClearRegion),
            None,
            "unassigned"
        );
        assert!(s.shortcut_issues().is_empty());
    }

    /// AC-038-90: "Khôi phục mặc định" sets `edit_context = ""` and frees its key.
    #[test]
    fn ac_038_90_reset_unassigns_edit_context() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {"edit_context": "Alt+Shift+K"}}))
            .unwrap();
        assert!(keys.active.lock().unwrap().contains("Alt+Shift+K"));
        assert_eq!(
            s.registered(ShortcutAction::EditContext).as_deref(),
            Some("Alt+Shift+K")
        );
        s.reset().unwrap();
        assert_eq!(s.get().shortcuts.edit_context, "");
        assert!(!keys.active.lock().unwrap().contains("Alt+Shift+K"));
        assert_eq!(s.registered(ShortcutAction::EditContext), None);
    }

    /// AC-039-57: "Khôi phục mặc định" sets `hold_translation = ""` and frees its key.
    #[test]
    fn ac_039_57_reset_unassigns_hold_translation() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {"hold_translation": "Alt+Shift+G"}}))
            .unwrap();
        assert!(keys.active.lock().unwrap().contains("Alt+Shift+G"));
        s.reset().unwrap();
        assert_eq!(s.get().shortcuts.hold_translation, "");
        assert!(!keys.active.lock().unwrap().contains("Alt+Shift+G"));
        assert_eq!(s.registered(ShortcutAction::HoldTranslation), None);
    }

    /// AC-040-01: "Khôi phục mặc định" turns `ocr_only` off, unassigns its key.
    #[test]
    fn ac_040_01_reset_restores_ocr_only_defaults() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({
            "translate": {"ocr_only": true},
            "shortcuts": {"toggle_ocr_only": "Alt+Shift+J"}
        }))
        .unwrap();
        assert!(s.get().translate.ocr_only);
        assert!(keys.active.lock().unwrap().contains("Alt+Shift+J"));
        s.reset().unwrap();
        assert!(!s.get().translate.ocr_only);
        assert_eq!(s.get().shortcuts.toggle_ocr_only, "");
        assert!(!keys.active.lock().unwrap().contains("Alt+Shift+J"));
        assert_eq!(s.registered(ShortcutAction::ToggleOcrOnly), None);
    }

    /// AC-040-05: the shortcut flips `ocr_only` once and announces one change.
    #[test]
    fn ac_040_05_toggle_ocr_only_flips_once_and_announces_one_change() {
        let d = tmp();
        let (s, rec, _) = open(d.path());
        let before = rec.0.lock().unwrap().len();
        assert_eq!(s.toggle_ocr_only(), Ok(true));
        assert!(s.get().translate.ocr_only);
        assert_eq!(rec.0.lock().unwrap().len(), before + 1);
        assert_eq!(s.toggle_ocr_only(), Ok(false));
        assert!(!s.get().translate.ocr_only);
        assert_eq!(rec.0.lock().unwrap().len(), before + 2);
        // The choice survives a restart.
        s.toggle_ocr_only().unwrap();
        let (again, _, _) = open(d.path());
        assert!(again.get().translate.ocr_only);
    }

    #[test]
    fn ac_008_18_unassign_releases_the_key_once_and_saves_empty() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {"clear_region": "Alt+Shift+X"}}))
            .unwrap();
        assert!(keys.active.lock().unwrap().contains("Alt+Shift+X"));
        let before = keys.active.lock().unwrap().len();
        s.update(&serde_json::json!({"shortcuts": {"clear_region": ""}}))
            .unwrap();
        assert!(!keys.active.lock().unwrap().contains("Alt+Shift+X"));
        assert_eq!(keys.active.lock().unwrap().len(), before - 1);
        assert_eq!(s.get().shortcuts.clear_region, "");
        assert_eq!(s.registered(ShortcutAction::ClearRegion), None);
        // Saved: a restart keeps it unassigned.
        drop(s);
        let (s2, _, _) = open(d.path());
        assert_eq!(s2.get().shortcuts.clear_region, "");
        // toggle_frame too; the two old actions cannot be unassigned.
        s2.update(&serde_json::json!({"shortcuts": {"toggle_frame": ""}}))
            .unwrap();
        assert_eq!(s2.registered(ShortcutAction::ToggleFrame), None);
        for key in ["select_region", "toggle_translate"] {
            assert!(
                s2.update(&serde_json::json!({"shortcuts": {key: ""}}))
                    .is_err(),
                "{key} may not be empty"
            );
        }
    }

    #[test]
    fn ac_008_19_duplicate_keys_are_rejected_naming_the_other_action() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        let before = keys.active.lock().unwrap().clone();
        for (patch, key, other) in [
            (
                serde_json::json!({"shortcuts": {"toggle_frame": "CmdOrCtrl+Shift+E"}}),
                "shortcuts.toggle_frame",
                "select_region",
            ),
            (
                serde_json::json!({"shortcuts": {"clear_region": "shift+cmdorctrl+h"}}),
                "shortcuts.clear_region",
                "toggle_frame",
            ),
            (
                serde_json::json!({"shortcuts": {"select_region": "CmdOrCtrl+Shift+H"}}),
                // Reported on the later of the two actions, naming the other.
                "shortcuts.toggle_frame",
                "select_region",
            ),
        ] {
            match s.update(&patch).unwrap_err() {
                SettingsError::InvalidSetting {
                    key: k,
                    code,
                    params,
                    ..
                } => {
                    assert_eq!(k, key);
                    assert_eq!(code, ErrorCode::SettingShortcutConflict);
                    assert_eq!(params["other"], other);
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(*keys.active.lock().unwrap(), before, "keys untouched");
        assert_eq!(s.get(), Settings::default());
        // Two empty (unassigned) values never collide.
        s.update(&serde_json::json!({"shortcuts": {"toggle_frame": ""}}))
            .unwrap();
    }

    #[test]
    fn ac_008_20_taken_new_shortcut_is_a_startup_issue_not_a_failure() {
        let d = tmp();
        let rec = Arc::new(Recorder::default());
        let keys = Arc::new(FakeShortcuts::default());
        keys.taken
            .lock()
            .unwrap()
            .insert("CmdOrCtrl+Shift+H".into());
        let s = open_vi(d.path().join("settings.json"), 8, rec, keys);
        let issues = s.shortcut_issues();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].action, ShortcutAction::ToggleFrame);
        assert_eq!(issues[0].accelerator, "CmdOrCtrl+Shift+H");
        assert_eq!(
            s.registered(ShortcutAction::ToggleFrame),
            None,
            "no tray key"
        );
        s.update(&serde_json::json!({"realtime": {"debounce_ms": 500}}))
            .expect("app keeps working");
    }

    #[test]
    fn ac_008_20_taken_new_shortcut_on_change_keeps_the_old_one() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        keys.taken.lock().unwrap().insert("Alt+Shift+X".into());
        let err = s
            .update(&serde_json::json!({"shortcuts": {"toggle_frame": "Alt+Shift+X"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "shortcuts.toggle_frame")
        );
        assert_eq!(s.get().shortcuts.toggle_frame, "CmdOrCtrl+Shift+H");
        assert!(keys.active.lock().unwrap().contains("CmdOrCtrl+Shift+H"));
        assert_eq!(
            s.registered(ShortcutAction::ToggleFrame).as_deref(),
            Some("CmdOrCtrl+Shift+H")
        );
    }

    #[test]
    fn ac_008_21_reset_restores_the_copy_shortcut_defaults() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        assert_eq!(
            s.registered(ShortcutAction::CopySource).as_deref(),
            Some("CmdOrCtrl+Alt+Shift+O")
        );
        s.update(&serde_json::json!({"shortcuts": {"copy_source": "Alt+Shift+Y"}}))
            .unwrap();
        assert!(keys.active.lock().unwrap().contains("Alt+Shift+Y"));
        let out = s.reset().unwrap();
        assert_eq!(out.shortcuts.copy_source, "CmdOrCtrl+Alt+Shift+O");
        assert_eq!(out.shortcuts.copy_translation, "CmdOrCtrl+Alt+Shift+T");
        assert!(!keys.active.lock().unwrap().contains("Alt+Shift+Y"));
    }

    #[test]
    fn ac_008_23_duplicate_copy_key_is_rejected_naming_the_other_action() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        let before = keys.active.lock().unwrap().clone();
        let err = s
            .update(&serde_json::json!({"shortcuts": {"copy_translation": "cmdorctrl+shift+t"}}))
            .unwrap_err();
        match err {
            SettingsError::InvalidSetting {
                key, code, params, ..
            } => {
                assert_eq!(key, "shortcuts.copy_translation");
                assert_eq!(code, ErrorCode::SettingShortcutConflict);
                assert_eq!(params["other"], "toggle_translate");
            }
            e => panic!("{e:?}"),
        }
        assert_eq!(*keys.active.lock().unwrap(), before);
        assert_eq!(s.get(), Settings::default());
    }

    #[test]
    fn ac_008_25_taken_copy_shortcut_is_an_issue_not_a_failure() {
        let d = tmp();
        let rec = Arc::new(Recorder::default());
        let keys = Arc::new(FakeShortcuts::default());
        keys.taken
            .lock()
            .unwrap()
            .insert("CmdOrCtrl+Alt+Shift+O".into());
        let s = open_vi(d.path().join("settings.json"), 8, rec, keys.clone());
        let issues = s.shortcut_issues();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].action, ShortcutAction::CopySource);
        assert_eq!(issues[0].accelerator, "CmdOrCtrl+Alt+Shift+O");
        assert_eq!(
            s.registered(ShortcutAction::CopySource),
            None,
            "no key next to the tray item"
        );
        assert_eq!(
            s.registered(ShortcutAction::CopyTranslation).as_deref(),
            Some("CmdOrCtrl+Alt+Shift+T")
        );
        // Changing to a key someone else owns keeps the old one.
        keys.taken.lock().unwrap().insert("Alt+Shift+Z".into());
        let err = s
            .update(&serde_json::json!({"shortcuts": {"copy_translation": "Alt+Shift+Z"}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "shortcuts.copy_translation")
        );
        assert_eq!(s.get().shortcuts.copy_translation, "CmdOrCtrl+Alt+Shift+T");
    }

    fn pinned_keys(keys: &FakeShortcuts) -> usize {
        keys.active
            .lock()
            .unwrap()
            .iter()
            .filter(|k| {
                k.strip_prefix("CmdOrCtrl+Alt+")
                    .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
            })
            .count()
    }

    #[test]
    fn ac_009_10_pinned_region_keys_registered_by_default() {
        // AC-009-11: on by default except on Windows (AltGr).
        let on = !cfg!(target_os = "windows");
        let d = tmp();
        let (s, _, keys) = open(d.path());
        assert_eq!(pinned_keys(&keys), if on { 9 } else { 0 });
        assert_eq!(
            s.registered(ShortcutAction::SwitchRegion(1)).as_deref(),
            on.then_some("CmdOrCtrl+Alt+1")
        );
    }

    #[test]
    fn ac_009_10_switch_off_releases_all_nine_keys_and_back_on_registers_again() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {"pinned_regions": true}}))
            .unwrap();
        assert_eq!(pinned_keys(&keys), 9);
        s.update(&serde_json::json!({"shortcuts": {"pinned_regions": false}}))
            .unwrap();
        assert_eq!(pinned_keys(&keys), 0, "keys free for other apps");
        assert_eq!(s.registered(ShortcutAction::SwitchRegion(5)), None);
        assert_eq!(keys.active.lock().unwrap().len(), 5, "others untouched");
        // Restart with the group off: nothing registered.
        drop(s);
        let keys2 = Arc::new(FakeShortcuts::default());
        let s = open_vi(
            d.path().join("settings.json"),
            8,
            Arc::new(Recorder::default()),
            keys2.clone(),
        );
        assert_eq!(pinned_keys(&keys2), 0);
        s.update(&serde_json::json!({"shortcuts": {"pinned_regions": true}}))
            .unwrap();
        assert_eq!(pinned_keys(&keys2), 9);
    }

    #[test]
    fn ac_009_10_taken_pinned_key_refuses_switch_on_and_rolls_back() {
        let d = tmp();
        let (s, _, keys) = open(d.path());
        s.update(&serde_json::json!({"shortcuts": {"pinned_regions": false}}))
            .unwrap();
        keys.taken.lock().unwrap().insert("CmdOrCtrl+Alt+4".into());
        let err = s
            .update(&serde_json::json!({"shortcuts": {"pinned_regions": true}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "shortcuts.pinned_regions"),
            "{err:?}"
        );
        assert_eq!(pinned_keys(&keys), 0, "partial registration rolled back");
        assert!(!s.get().shortcuts.pinned_regions);
    }

    #[test]
    fn ac_009_10_old_settings_file_without_new_keys_uses_defaults() {
        let d = tmp();
        std::fs::write(
            d.path().join("settings.json"),
            br#"{"shortcuts": {"select_region": "Alt+Shift+R", "toggle_translate": "CmdOrCtrl+Shift+T"}}"#,
        )
        .unwrap();
        let (s, _, keys) = open(d.path());
        assert!(!s.recovered());
        let on = !cfg!(target_os = "windows"); // AC-009-11
        assert_eq!(s.get().shortcuts.pinned_regions, on);
        assert_eq!(s.get().history, super::super::HistorySettings::default());
        assert_eq!(pinned_keys(&keys), if on { 9 } else { 0 });
    }

    #[test]
    fn ac_009_06_change_listener_can_read_settings_without_deadlock() {
        struct Reader(std::sync::OnceLock<Arc<SettingsStore>>, Mutex<Vec<bool>>);
        impl SettingsSink for Reader {
            fn changed(&self, _s: &Settings) {
                let store = self.0.get().unwrap();
                self.1.lock().unwrap().push(store.get().history.enabled);
            }
        }
        let d = tmp();
        let sink = Arc::new(Reader(std::sync::OnceLock::new(), Mutex::new(vec![])));
        let store = Arc::new(open_vi(
            d.path().join("settings.json"),
            8,
            sink.clone(),
            Arc::new(FakeShortcuts::default()),
        ));
        let _ = sink.0.set(store.clone());
        store
            .update(&serde_json::json!({"history": {"enabled": true}}))
            .unwrap();
        store.reset().unwrap();
        assert_eq!(*sink.1.lock().unwrap(), [true, false]);
    }
}

#[cfg(test)]
#[path = "disk_cache_tests.rs"]
mod disk_cache_tests;

#[cfg(test)]
#[path = "ui_language_tests.rs"]
mod ui_language_tests;

#[cfg(test)]
#[path = "meaning_tests.rs"]
mod meaning_tests;
