//! Makes the dictionary read the online copy when one is current (AC-015-19):
//! the pointer is read from memory, so a lookup never waits for an update; the
//! next lookup after the switch simply opens the new folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::pointer::{BaseId, PackStore};
use crate::dictionary::PackLocator;

pub struct ContentPackLocator {
    pub inner: Arc<dyn PackLocator>,
    pub store: Arc<PackStore>,
}

/// The folder to read given the model store's pack: the online copy when it
/// was made from that pack, else the pack itself.
pub fn effective_dir(store: &PackStore, installed: &Path) -> PathBuf {
    match store.current() {
        Some(p) if p.base.as_ref().is_none_or(|b| *b == BaseId::of(installed)) => store.dir_of(&p),
        _ => installed.to_path_buf(),
    }
}

impl PackLocator for ContentPackLocator {
    fn pack_dir(&self) -> Option<PathBuf> {
        // No installed pack (deleted in the model store) → none, even if an
        // old online copy is still on disk.
        let installed = self.inner.pack_dir()?;
        Some(effective_dir(&self.store, &installed))
    }

    fn catalog_pack(&self) -> Option<(String, u64)> {
        self.inner.catalog_pack()
    }
}
