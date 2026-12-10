use thiserror::Error;

use crate::lang::Lang;

/// Errors shared by every core module.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("unsupported language code: {0:?}")]
    UnsupportedLanguage(String),

    #[error("source and target language are the same ({0})")]
    SameLanguage(Lang),

    #[error("OCR failed: {0}")]
    Ocr(String),

    #[error("translation failed: {0}")]
    Translate(String),

    /// The model process cannot be isolated on this machine; it is not started
    /// (SPEC-027 AC-027-14).
    #[error(
        "cannot run the translation model in isolation: {0}; translating is off to protect data"
    )]
    SandboxUnavailable(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
