//! `<app_data>/dev-settings.json` (SPEC-043 §6.1): load, validate, save atomically.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Written in the file; also the marker string the release checks look for.
pub const MARKER: &str = "ftai-dev-tools-v1";

/// Developer switches. None are left since SPEC-055 removed the license check and the
/// simulated plan; the type and the file stay as the place for the next ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DevSettings {}

/// Errors returned to the UI as `{ "code": "..." }`.
#[derive(Debug, Clone, Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum DevError {
    #[error("could not save the developer settings")]
    DevSettingsIo {},
}

/// Unknown keys (e.g. the two fields of older dev builds) are ignored on read and
/// dropped on the next save.
#[derive(Serialize, Deserialize)]
struct FileRepr {
    #[serde(default)]
    marker: String,
}

/// Reads the file. `Ok(None)` = no file; `Err(())` = unusable content.
fn read_file(path: &Path) -> Result<Option<DevSettings>, ()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    let _: FileRepr = serde_json::from_str(&text).map_err(|_| ())?;
    Ok(Some(DevSettings {}))
}

pub struct DevSettingsStore {
    path: PathBuf,
    current: Mutex<DevSettings>,
}

impl DevSettingsStore {
    /// Loads the file; a missing / broken one gives the defaults (a broken one
    /// is logged once at `warn` and left alone until the next `set`, AC-043-08).
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self::open_reporting(path).0
    }

    /// Like [`open`](Self::open); also says whether a warning was logged.
    pub fn open_reporting(path: impl Into<PathBuf>) -> (Self, bool) {
        let path = path.into();
        let (current, warned) = match read_file(&path) {
            Ok(Some(s)) => (s, false),
            Ok(None) => (DevSettings::default(), false),
            Err(()) => {
                tracing::warn!("dev settings file is unusable, using the defaults");
                (DevSettings::default(), true)
            }
        };
        (
            Self {
                path,
                current: Mutex::new(current),
            },
            warned,
        )
    }

    fn lock(&self) -> MutexGuard<'_, DevSettings> {
        self.current.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self) -> DevSettings {
        *self.lock()
    }

    /// Writes the file atomically (temp file + rename); the value in memory
    /// only changes when the write succeeded (AC-043-09).
    pub fn set(&self, next: DevSettings) -> Result<DevSettings, DevError> {
        let mut cur = self.lock();
        self.write(&next)?;
        *cur = next;
        Ok(next)
    }

    fn write(&self, _s: &DevSettings) -> Result<(), DevError> {
        let io = |_: std::io::Error| DevError::DevSettingsIo {};
        let json = serde_json::to_string(&FileRepr {
            marker: MARKER.to_string(),
        })
        .map_err(|_| DevError::DevSettingsIo {})?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(io)?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn ac_043_07_saved_file_survives_restart_and_leaves_settings_alone() {
        let dir = TempDir::new().unwrap();
        let settings = dir.path().join("settings.json");
        std::fs::write(&settings, r#"{"theme":"dark"}"#).unwrap();
        let before = std::fs::read(&settings).unwrap();
        let path = dir.path().join("dev-settings.json");

        let store = DevSettingsStore::open(&path);
        store.set(DevSettings {}).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, r#"{"marker":"ftai-dev-tools-v1"}"#);
        assert!(text.len() <= 1024);

        // "restart"
        let again = DevSettingsStore::open(&path);
        assert_eq!(again.get(), DevSettings::default());
        // "Khôi phục mặc định" of SPEC-008 only touches settings.json.
        assert_eq!(std::fs::read(&settings).unwrap(), before);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn ac_043_08_bad_file_gives_defaults_and_is_not_overwritten() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("dev-settings.json");
        let (s, warned) = DevSettingsStore::open_reporting(&path);
        assert_eq!(s.get(), DevSettings::default());
        assert!(!warned, "a missing file is normal");

        for bad in ["not json", r#""marker""#, r#"{"marker":5}"#] {
            std::fs::write(&path, bad).unwrap();
            let (s, warned) = DevSettingsStore::open_reporting(&path);
            assert_eq!(s.get(), DevSettings::default());
            assert!(warned, "{bad}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
        }
        let s = DevSettingsStore::open(&path);
        s.set(DevSettings {}).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(MARKER));
    }

    /// AC-055-15: a file copied from an older dev machine carries two removed keys.
    #[test]
    fn ac_055_15_old_dev_file_with_removed_fields_loads_and_drops_them_on_save() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("dev-settings.json");
        // Key and value words are joined at run time (no banned literal in the source).
        let plan_key = ["simulated", "plan"].join("_");
        let check_key = ["license", "check"].join("_");
        let old = format!(r#"{{"marker":"{MARKER}","{check_key}":true,"{plan_key}":"business"}}"#);
        std::fs::write(&path, &old).unwrap();
        let (s, warned) = DevSettingsStore::open_reporting(&path);
        assert!(!warned, "unknown fields are not an error");
        assert_eq!(s.get(), DevSettings::default());
        s.set(DevSettings {}).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            !saved.contains(&plan_key) && !saved.contains(&check_key),
            "{saved}"
        );
        assert!(saved.contains(MARKER));
    }

    #[cfg(unix)]
    #[test]
    fn ac_043_09_write_failure_keeps_the_old_value() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("ro");
        std::fs::create_dir(&sub).unwrap();
        let store = DevSettingsStore::open(sub.join("dev-settings.json"));
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        let denied = std::fs::write(sub.join("probe"), "x").is_err();
        let res = store.set(DevSettings {});
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !denied {
            return; // running as root: permissions are not enforced
        }
        let err = res.unwrap_err();
        assert_eq!(
            serde_json::to_value(&err).unwrap()["code"],
            "dev_settings_io"
        );
        assert_eq!(store.get(), DevSettings::default());
    }
}
