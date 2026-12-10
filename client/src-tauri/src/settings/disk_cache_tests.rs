//! `translate.disk_cache` (SPEC-037 AC-037-50, AC-037-60).

use std::sync::Arc;

use super::*;
use crate::settings::SourceLang;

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
fn ac_037_50_the_memory_is_on_without_a_file_or_with_an_old_one() {
    let d = tempfile::TempDir::new().unwrap();
    assert!(open(d.path()).get().translate.disk_cache);
    // A file from before SPEC-037 has no such key.
    std::fs::write(
        d.path().join("settings.json"),
        br#"{"translate": {"source": "ja", "target": "vi", "display": "panel"}}"#,
    )
    .unwrap();
    let s = open(d.path()).get();
    assert!(s.translate.disk_cache);
    assert_eq!(s.translate.source, SourceLang::Ja);
}

#[test]
fn ac_037_50_the_switch_is_saved_and_survives_a_restart() {
    let d = tempfile::TempDir::new().unwrap();
    let st = open(d.path());
    st.update(&serde_json::json!({"translate": {"disk_cache": false}}))
        .unwrap();
    assert!(!open(d.path()).get().translate.disk_cache);
    let err = st
        .update(&serde_json::json!({"translate": {"disk_cache": "yes"}}))
        .unwrap_err();
    assert!(
        matches!(err, SettingsError::InvalidSetting { ref key, .. } if key == "translate.disk_cache"),
        "{err:?}"
    );
}

#[test]
fn ac_037_60_reset_turns_it_back_on_and_leaves_the_stored_translations() {
    let d = tempfile::TempDir::new().unwrap();
    let cache = d.path().join("translation-cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("cache.db"), b"data").unwrap();
    let st = open(d.path());
    st.update(&serde_json::json!({"translate": {"disk_cache": false}}))
        .unwrap();
    assert!(!st.get().translate.disk_cache);
    let after = st.reset().unwrap();
    assert!(after.translate.disk_cache);
    assert_eq!(std::fs::read(cache.join("cache.db")).unwrap(), b"data");
}
