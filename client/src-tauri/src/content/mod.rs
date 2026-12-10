//! Content packs: keeps the installed dictionary pack up to date from static
//! files on a CDN (SPEC-015). One `GET` of a signed manifest (usually `304`),
//! then a delta or the full pack, verified (signature, sha256, content hash),
//! applied to a **copy**, and switched in atomically. Any failure keeps the
//! old data. Nothing about the machine or the user is sent (ADR-004).

pub mod locator;
pub mod pointer;
pub mod sync;

pub use locator::ContentPackLocator;
pub use pointer::{PackStore, Pointer};
pub use sync::{
    ContentConfig, ContentDeps, ContentService, ContentSink, FailPoint, SyncOutcome, Trigger,
};

use serde::Serialize;

/// Channel of the dictionary pack.
pub const CHANNEL: &str = "dictionary";
/// Manifest name below the content base URL: a flat asset of the `manifests` release (SPEC-056 AC-056-32).
pub const MANIFEST_PATH: &str = "content-dictionary.manifest.signed.json";
/// Event with the current [`ContentView`].
pub const EVENT_STATE: &str = "content://state";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Checking,
    Downloading,
    Applying,
    Failed,
}

/// Why an update failed (the old data is kept). Serialized as `{ "code": … }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ContentError {
    /// Not enough free disk for the copy + download + margin (AC-015-22).
    NoSpace {
        needed: u64,
        available: u64,
    },
    Network {
        message: String,
    },
    /// Hash / checksum / archive did not verify.
    Verify {
        message: String,
    },
    Io {
        message: String,
    },
    Cancelled,
}

impl std::fmt::Display for ContentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSpace { needed, available } => {
                write!(f, "not enough disk space: need {needed}, have {available}")
            }
            Self::Network { message } => write!(f, "network: {message}"),
            Self::Verify { message } => write!(f, "verification failed: {message}"),
            Self::Io { message } => write!(f, "io: {message}"),
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl From<std::io::Error> for ContentError {
    fn from(e: std::io::Error) -> Self {
        Self::Io {
            message: e.to_string(),
        }
    }
}

/// What the UI shows in the model store's dictionary card (AC-015-24).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContentView {
    pub channel: &'static str,
    /// Online updates are configured in this build (content base URL + keys).
    pub enabled: bool,
    /// The setting "Tự động cập nhật dữ liệu".
    pub auto_update: bool,
    /// A pack is installed (updates only apply to an installed pack).
    pub installed: bool,
    pub version: Option<String>,
    /// Unix seconds of the last successful online update.
    pub updated_at: Option<u64>,
    pub phase: Phase,
    /// Version being fetched / applied.
    pub target_version: Option<String>,
    /// Bytes to download for it (3.2 MB for a delta).
    pub download_bytes: Option<u64>,
    pub done_bytes: u64,
    pub error: Option<ContentError>,
}
