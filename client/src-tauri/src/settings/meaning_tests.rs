//! `dictionary.meaning_lang` (SPEC-042 AC-042-03, 05, 08).

use std::sync::Arc;

use super::*;
use crate::settings::model::MeaningPref;

struct Quiet;
impl SettingsSink for Quiet {
    fn changed(&self, _s: &Settings) {}
}
impl ShortcutHost for Quiet {
    fn register(&self, _a: ShortcutAction, _accel: &str) -> Result<(), String> {
        Ok(())
    }
    fn unregister(&self, _accel: &str) {}
}

fn open(dir: &Path) -> SettingsStore {
    SettingsStore::open(
        dir.join("settings.json"),
        8,
        Arc::new(Quiet),
        Arc::new(Quiet),
    )
}

#[test]
fn ac_042_03_default_is_auto_for_a_new_or_an_old_file() {
    let d = tempfile::TempDir::new().unwrap();
    assert_eq!(
        open(d.path()).get().dictionary.meaning_lang,
        MeaningPref::Auto
    );
    std::fs::write(
        d.path().join("settings.json"),
        br#"{"translate": {"source": "ja", "target": "vi", "display": "panel"}}"#,
    )
    .unwrap();
    let s = open(d.path());
    assert!(!s.recovered());
    assert_eq!(s.get().dictionary.meaning_lang, MeaningPref::Auto);
}

#[test]
fn ac_042_03_only_auto_vi_en_are_accepted_and_bad_values_are_not_saved() {
    let d = tempfile::TempDir::new().unwrap();
    let st = open(d.path());
    for v in ["auto", "vi", "en"] {
        st.update(&serde_json::json!({"dictionary": {"meaning_lang": v}}))
            .unwrap();
    }
    for bad in [
        serde_json::json!("ja"),
        serde_json::json!("fr"),
        serde_json::json!(""),
        serde_json::json!(1),
    ] {
        let err = st
            .update(&serde_json::json!({"dictionary": {"meaning_lang": bad}}))
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "dictionary.meaning_lang"),
            "{bad}: {err:?}"
        );
    }
    // The last good value is still the stored one.
    assert_eq!(st.get().dictionary.meaning_lang, MeaningPref::En);
    assert_eq!(
        open(d.path()).get().dictionary.meaning_lang,
        MeaningPref::En
    );
}

#[test]
fn ac_042_05_the_choice_survives_a_restart() {
    let d = tempfile::TempDir::new().unwrap();
    open(d.path())
        .update(&serde_json::json!({"dictionary": {"meaning_lang": "en"}}))
        .unwrap();
    let again = open(d.path());
    assert_eq!(again.get().dictionary.meaning_lang, MeaningPref::En);
    let text = std::fs::read_to_string(d.path().join("settings.json")).unwrap();
    assert!(text.contains("\"meaning_lang\": \"en\""), "{text}");
}

#[test]
fn ac_042_08_reset_returns_to_auto() {
    let d = tempfile::TempDir::new().unwrap();
    let st = open(d.path());
    st.update(&serde_json::json!({"dictionary": {"meaning_lang": "en"}}))
        .unwrap();
    assert_eq!(
        st.reset().unwrap().dictionary.meaning_lang,
        MeaningPref::Auto
    );
}
