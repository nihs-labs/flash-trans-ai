use serde::Serialize;
use thiserror::Error;

use super::catalog::ModelKind;
use super::hardware::BlockReason;

/// Errors of the model store. Serialized as `{ "code": "...", ...fields }` so the
/// frontend can show a localized message (SPEC-006 §6.2).
#[derive(Debug, Clone, Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ModelError {
    #[error("model not found: {id}")]
    NotFound { id: String },

    #[error("model is not installed: {id}")]
    NotInstalled { id: String },

    #[error("model {id} is not a {expected} model")]
    KindMismatch { id: String, expected: ModelKind },

    #[error("operation not allowed while model is {state}")]
    InvalidState { state: String },

    #[error("not enough disk space: need {needed} bytes, {available} available")]
    InsufficientDisk { needed: u64, available: u64 },

    #[error("checksum mismatch for {file}")]
    ChecksumMismatch { file: String },

    #[error("network error: {message}")]
    Network { message: String },

    #[error("host not allowed: {host}")]
    HostNotAllowed { host: String },

    /// The model was retired from the catalog: no new downloads (SPEC-017 AC-19).
    #[error("model {id} is no longer distributed")]
    Retired { id: String },

    /// An app update is required first (SPEC-013 AC-05).
    #[error("an app update is required before downloading models")]
    UpdateRequired {},

    /// The machine cannot run the model: RAM, CPU or architecture (SPEC-026 AC-026-36).
    #[error("this machine cannot run model {id}")]
    HardwareInsufficient {
        id: String,
        reasons: Vec<BlockReason>,
    },

    /// The model cannot explain (`capabilities` has no `explain`, SPEC-045).
    #[error("model {id} cannot explain")]
    NotExplainCapable { id: String },

    /// The model needs a newer app (`min_app_version`, SPEC-026 AC-026-08).
    #[error("model {id} needs a newer app version")]
    AppTooOld { id: String },

    #[error("I/O error: {message}")]
    Io { message: String },
}

impl From<std::io::Error> for ModelError {
    fn from(e: std::io::Error) -> Self {
        ModelError::Io {
            message: e.to_string(),
        }
    }
}

impl From<crate::net::NetError> for ModelError {
    fn from(e: crate::net::NetError) -> Self {
        if e.is_host_not_allowed() {
            ModelError::HostNotAllowed {
                host: e.host.unwrap_or_default(),
            }
        } else {
            ModelError::Network {
                message: e.to_string(),
            }
        }
    }
}

pub type ModelResult<T> = Result<T, ModelError>;
