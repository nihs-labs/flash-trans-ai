//! Where the current pack lives: `<root>/current.json` names the version
//! directory in use. Switching is one atomic file replace, so a crash at any
//! point leaves either the old or the new pack, never a mix (AC-015-18/20).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

const POINTER_FILE: &str = "current.json";
const STATE_FILE: &str = "state.json";
/// Downloads in progress (kept across restarts so they can resume).
pub const DOWNLOADS_DIR: &str = ".dl";
const WORK_PREFIX: &str = ".work-";

/// The pack the update was made from, so a pack reinstalled from the model
/// store afterwards is not shadowed by an older online copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseId {
    pub dir: String,
    pub stamp: u64,
}

impl BaseId {
    /// Identity of an installed pack folder: its path and the modification
    /// time of `dict.sqlite`.
    pub fn of(dir: &Path) -> Self {
        let stamp = fs::metadata(dir.join("dict.sqlite"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            dir: dir.to_string_lossy().into_owned(),
            stamp,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointer {
    pub version: String,
    /// Directory name below the root.
    pub dir: String,
    /// Unix seconds when this version was switched in.
    pub updated_at: u64,
    #[serde(default)]
    pub base: Option<BaseId>,
}

/// Small persistent facts of the sync (not part of the pack).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    /// ETag of the last manifest fully dealt with (applied, or already current).
    #[serde(default)]
    pub etag: Option<String>,
    /// Local pack version the ETag was stored for: a 304 only means "up to
    /// date" for that pack (a reinstalled older pack must not be hidden).
    #[serde(default)]
    pub etag_for: Option<String>,
    #[serde(default)]
    pub last_check: Option<u64>,
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

pub struct PackStore {
    root: PathBuf,
    current: RwLock<Option<Pointer>>,
}

impl PackStore {
    /// Opens `<app_data>/content/dictionary`. A pointer whose directory is
    /// gone or incomplete is ignored (the model store's pack is used).
    pub fn open(root: &Path) -> Self {
        let current = fs::read(root.join(POINTER_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Pointer>(&b).ok())
            .filter(|p| root.join(&p.dir).join("dict.sqlite").is_file());
        Self {
            root: root.to_path_buf(),
            current: RwLock::new(current),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn current(&self) -> Option<Pointer> {
        self.current
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn dir_of(&self, p: &Pointer) -> PathBuf {
        self.root.join(&p.dir)
    }

    pub fn version_dir(&self, version: &str) -> PathBuf {
        self.root.join(version)
    }

    pub fn work_dir(&self, version: &str) -> PathBuf {
        self.root.join(format!("{WORK_PREFIX}{version}"))
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.root.join(DOWNLOADS_DIR)
    }

    /// Switches to `pointer` (its directory must already be in place).
    pub fn commit(&self, pointer: Pointer) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let bytes = serde_json::to_vec_pretty(&pointer).map_err(io::Error::other)?;
        write_atomic(&self.root.join(POINTER_FILE), &bytes)?;
        *self.current.write().unwrap_or_else(|p| p.into_inner()) = Some(pointer);
        Ok(())
    }

    /// Start-up cleanup (AC-015-20/21): removes half-made copies and every
    /// version directory but the current one, so at most one online copy stays.
    pub fn cleanup(&self) {
        let keep = self.current().map(|p| p.dir);
        let Ok(rd) = fs::read_dir(&self.root) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !is_dir || name == DOWNLOADS_DIR || Some(&name) == keep.as_ref() {
                continue;
            }
            if let Err(err) = fs::remove_dir_all(e.path()) {
                eprintln!("[content] could not remove {name}: {err}");
            }
        }
    }

    pub fn load_state(&self) -> SyncState {
        fs::read(self.root.join(STATE_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save_state(&self, state: &SyncState) {
        let _ = fs::create_dir_all(&self.root);
        if let Ok(bytes) = serde_json::to_vec(state) {
            let _ = write_atomic(&self.root.join(STATE_FILE), &bytes);
        }
    }
}
