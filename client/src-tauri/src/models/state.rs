//! Model lifecycle states and the on-disk layout (SPEC-006 §6.2).
//!
//! ```text
//! <root>/                      root = <app_data>/models
//!   active.json                { "ocr": id|null, "translate": id|null }
//!   <id>/
//!     <file>.part              while downloading / paused
//!     <file>                   after its SHA-256 was verified
//!     manifest.json            written last; its presence means "installed"
//! ```

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::catalog::ModelEntry;
use super::error::ModelResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ModelState {
    NotInstalled,
    Queued,
    Downloading {
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    Paused {
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    Verifying,
    Installed,
    Failed {
        error: super::error::ModelError,
    },
    Broken,
}

impl ModelState {
    pub fn name(&self) -> &'static str {
        match self {
            ModelState::NotInstalled => "not_installed",
            ModelState::Queued => "queued",
            ModelState::Downloading { .. } => "downloading",
            ModelState::Paused { .. } => "paused",
            ModelState::Verifying => "verifying",
            ModelState::Installed => "installed",
            ModelState::Failed { .. } => "failed",
            ModelState::Broken => "broken",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn model_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// Final location of a catalog file. `rel` was validated by the catalog.
    pub fn file(&self, id: &str, rel: &str) -> PathBuf {
        rel.split('/')
            .fold(self.model_dir(id), |p, seg| p.join(seg))
    }

    pub fn part(&self, id: &str, rel: &str) -> PathBuf {
        let mut p = self.file(id, rel).into_os_string();
        p.push(".part");
        PathBuf::from(p)
    }

    pub fn manifest(&self, id: &str) -> PathBuf {
        self.model_dir(id).join("manifest.json")
    }

    /// Catalog entry saved when a download starts (SPEC-017), so partial
    /// data stays cancellable after the model leaves the catalog.
    pub fn entry(&self, id: &str) -> PathBuf {
        self.model_dir(id).join("entry.json")
    }

    pub fn active(&self) -> PathBuf {
        self.root.join("active.json")
    }
}

fn file_len(p: &Path) -> Option<u64> {
    std::fs::metadata(p)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
}

/// Bytes already on disk for `entry` (verified files + partial files).
pub fn downloaded_bytes(layout: &Layout, entry: &ModelEntry) -> u64 {
    entry
        .files
        .iter()
        .map(|f| match file_len(&layout.file(&entry.id, &f.path)) {
            Some(len) if len == f.size => f.size,
            _ => file_len(&layout.part(&entry.id, &f.path))
                .unwrap_or(0)
                .min(f.size),
        })
        .sum()
}

/// Derives a model's state from disk at startup. Only sizes are checked, never
/// hashes, so startup stays fast (NFR-006-04).
pub fn scan(layout: &Layout, entry: &ModelEntry) -> ModelState {
    let dir = layout.model_dir(&entry.id);
    if !dir.is_dir() {
        return ModelState::NotInstalled;
    }
    if layout.manifest(&entry.id).is_file() {
        let intact = entry
            .files
            .iter()
            .all(|f| file_len(&layout.file(&entry.id, &f.path)) == Some(f.size));
        return if intact {
            ModelState::Installed
        } else {
            ModelState::Broken
        };
    }
    let has_data = entry.files.iter().any(|f| {
        file_len(&layout.part(&entry.id, &f.path)).is_some()
            || file_len(&layout.file(&entry.id, &f.path)).is_some()
    });
    if has_data {
        ModelState::Paused {
            downloaded_bytes: downloaded_bytes(layout, entry),
            total_bytes: entry.size_bytes(),
        }
    } else {
        ModelState::NotInstalled
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct ManifestFile {
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    id: String,
    version: String,
    installed_at: u64,
    files: Vec<ManifestFile>,
    /// The catalog entry at install time, so the model stays usable after it
    /// leaves the catalog (SPEC-017 AC-20). Absent in older manifests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entry: Option<ModelEntry>,
}

fn read_manifest(layout: &Layout, id: &str) -> Option<Manifest> {
    let bytes = std::fs::read(layout.manifest(id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The catalog entry stored in an installed model's manifest, if any.
pub fn read_manifest_entry(layout: &Layout, id: &str) -> Option<ModelEntry> {
    read_manifest(layout, id)?.entry.filter(|e| e.id == id)
}

/// `(path, size, sha256)` of every file, sorted: what identifies a model's bytes.
pub type Fingerprint = Vec<(String, u64, String)>;

pub fn fingerprint(entry: &ModelEntry) -> Fingerprint {
    let mut f: Fingerprint = entry
        .files
        .iter()
        .map(|f| (f.path.clone(), f.size, f.sha256.clone()))
        .collect();
    f.sort();
    f
}

/// Fingerprint of the files an installed model actually has (from its manifest).
pub fn installed_fingerprint(layout: &Layout, id: &str) -> Option<Fingerprint> {
    let manifest = read_manifest(layout, id)?;
    let mut f: Fingerprint = manifest
        .files
        .into_iter()
        .map(|f| (f.path, f.size, f.sha256))
        .collect();
    f.sort();
    Some(f)
}

/// Saves `entry` next to a download in progress (SPEC-017).
pub fn write_entry(layout: &Layout, entry: &ModelEntry) -> ModelResult<()> {
    let json = serde_json::to_vec(entry).map_err(|e| std::io::Error::other(e.to_string()))?;
    write_atomic(&layout.entry(&entry.id), &json)
}

pub fn read_entry(layout: &Layout, id: &str) -> Option<ModelEntry> {
    let bytes = std::fs::read(layout.entry(id)).ok()?;
    serde_json::from_slice::<ModelEntry>(&bytes)
        .ok()
        .filter(|e| e.id == id)
}

/// Writes `path` atomically (temp file + rename).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> ModelResult<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn write_manifest(layout: &Layout, entry: &ModelEntry) -> ModelResult<()> {
    let manifest = Manifest {
        id: entry.id.clone(),
        version: entry.version.clone(),
        installed_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        files: entry
            .files
            .iter()
            .map(|f| ManifestFile {
                path: f.path.clone(),
                size: f.size,
                sha256: f.sha256.clone(),
            })
            .collect(),
        entry: Some(entry.clone()),
    };
    let json =
        serde_json::to_vec_pretty(&manifest).map_err(|e| std::io::Error::other(e.to_string()))?;
    write_atomic(&layout.manifest(&entry.id), &json)
}
