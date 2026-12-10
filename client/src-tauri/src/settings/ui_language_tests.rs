//! `appearance.ui_language` (SPEC-030 AC-030-02..08, AC-030-15).

use std::sync::{Arc, Mutex};

use super::*;
use crate::i18n::UiLang;
use crate::settings::{Settings, SourceLang};

#[derive(Default)]
struct Recorder(Mutex<Vec<Settings>>);
impl SettingsSink for Recorder {
    fn changed(&self, s: &Settings) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(s.clone());
    }
}
struct Keys;
impl ShortcutHost for Keys {
    fn register(&self, _a: ShortcutAction, _accel: &str) -> Result<(), String> {
        Ok(())
    }
    fn unregister(&self, _accel: &str) {}
}

fn open_in(dir: &Path, locale: Option<&str>) -> (SettingsStore, Arc<Recorder>) {
    let rec = Arc::new(Recorder::default());
    let store = SettingsStore::open_with_locale(
        dir.join("settings.json"),
        8,
        rec.clone(),
        Arc::new(Keys),
        locale,
    );
    (store, rec)
}

fn file(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("settings.json")).expect("file")).expect("json")
}

fn tmp() -> tempfile::TempDir {
    tempfile::TempDir::new().expect("tempdir")
}

#[test]
fn ac_030_02_new_install_takes_the_os_language_and_writes_it_at_once() {
    let d = tmp();
    let (s, _) = open_in(d.path(), Some("ja-JP"));
    assert_eq!(s.get().appearance.ui_language, UiLang::Ja);
    assert_eq!(file(d.path())["appearance"]["ui_language"], "ja");
}

#[test]
fn ac_030_03_a_stored_language_is_kept_when_the_os_language_changes() {
    let d = tmp();
    let (s, _) = open_in(d.path(), Some("ja-JP"));
    drop(s);
    let (s, _) = open_in(d.path(), Some("en-US"));
    assert_eq!(s.get().appearance.ui_language, UiLang::Ja);
}

#[test]
fn ac_030_04_an_old_file_without_the_key_stays_vietnamese() {
    let d = tmp();
    std::fs::write(
        d.path().join("settings.json"),
        br#"{"onboarding": {"completed": true}}"#,
    )
    .expect("write");
    let (s, _) = open_in(d.path(), Some("en-US"));
    assert_eq!(s.get().appearance.ui_language, UiLang::Vi);
    assert_eq!(file(d.path())["appearance"]["ui_language"], "vi");
    assert!(s.get().onboarding.completed, "the other keys are kept");
}

#[test]
fn ac_030_05_a_bad_value_is_chosen_again_without_a_backup() {
    for bad in ["\"fr\"", "3", "null", "[]"] {
        let d = tmp();
        let text = format!(
            r#"{{"appearance": {{"theme": "dark", "ui_language": {bad}}}, "realtime": {{"capture_fps": 5}}}}"#
        );
        std::fs::write(d.path().join("settings.json"), text).expect("write");
        let (s, _) = open_in(d.path(), Some("ja_JP.UTF-8"));
        let got = s.get();
        assert_eq!(got.appearance.ui_language, UiLang::Ja, "{bad}");
        assert_eq!(got.realtime.capture_fps, 5, "other keys are kept: {bad}");
        assert!(!d.path().join("settings.json.bak").exists(), "{bad}");
        assert_eq!(file(d.path())["appearance"]["ui_language"], "ja", "{bad}");
        assert_eq!(file(d.path())["appearance"]["theme"], "dark", "{bad}");
    }
}

#[test]
fn ac_030_06_update_rejects_an_unknown_language() {
    let d = tmp();
    let (s, rec) = open_in(d.path(), Some("en-US"));
    let err = s
        .update(&serde_json::json!({"appearance": {"ui_language": "de"}}))
        .expect_err("rejected");
    match err {
        SettingsError::InvalidSetting { key, .. } => assert_eq!(key, "appearance.ui_language"),
        e => panic!("{e:?}"),
    }
    assert_eq!(s.get().appearance.ui_language, UiLang::En);
    assert!(rec.0.lock().expect("lock").is_empty());
}

#[test]
fn ac_030_07_restoring_defaults_keeps_the_ui_language() {
    let d = tmp();
    let (s, _) = open_in(d.path(), Some("vi-VN"));
    s.update(&serde_json::json!({
        "appearance": {"ui_language": "en", "theme": "dark"},
        "realtime": {"capture_fps": 8}
    }))
    .expect("update");
    let out = s.reset().expect("reset");
    assert_eq!(out.appearance.ui_language, UiLang::En);
    assert_eq!(out.appearance.theme, Settings::default().appearance.theme);
    assert_eq!(out.realtime, Settings::default().realtime);
    assert_eq!(file(d.path())["appearance"]["ui_language"], "en");
}

#[test]
fn ac_030_08_a_language_change_is_announced_with_the_new_value() {
    let d = tmp();
    let (s, rec) = open_in(d.path(), Some("vi-VN"));
    s.update(&serde_json::json!({"appearance": {"ui_language": "ja"}}))
        .expect("update");
    let sent = rec.0.lock().expect("lock");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].appearance.ui_language, UiLang::Ja);
    let wire = serde_json::to_value(&sent[0]).expect("serialize");
    assert_eq!(wire["appearance"]["ui_language"], "ja");
}

#[test]
fn ac_030_15_changing_the_ui_language_does_not_touch_the_translation_languages() {
    let d = tmp();
    let (s, _) = open_in(d.path(), Some("vi-VN"));
    s.update(&serde_json::json!({"translate": {"source": "ja", "target": "vi"}}))
        .expect("update");
    for lang in ["en", "ja"] {
        s.update(&serde_json::json!({"appearance": {"ui_language": lang}}))
            .expect("update");
        let t = s.get().translate;
        assert_eq!(t.source, SourceLang::Ja);
        assert_eq!(t.target, crate::lang::Lang::Vi);
    }
}

#[test]
fn ac_030_05_a_file_that_is_recovered_still_keeps_its_valid_language() {
    let d = tmp();
    std::fs::write(
        d.path().join("settings.json"),
        br#"{"appearance": {"ui_language": "ja"}, "realtime": {"capture_fps": 999}}"#,
    )
    .expect("write");
    let (s, _) = open_in(d.path(), Some("en-US"));
    assert!(s.recovered());
    assert_eq!(s.get().appearance.ui_language, UiLang::Ja);
    assert_eq!(file(d.path())["appearance"]["ui_language"], "ja");
}
