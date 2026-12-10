//! Translation abstraction. Concrete backends (llama.cpp sidecar, CTranslate2)
//! implement [`Translator`]; tests use [`mock::MockTranslator`].

pub mod cache;
pub mod context;
pub mod context_service;
pub mod disk_cache;
pub mod engine;
pub mod explainer;
pub mod glossary;
pub mod llama;
pub mod mock;
pub mod postprocess;
pub mod prompt;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::lang::Lang;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateRequest {
    pub text: String,
    pub source: Lang,
    pub target: Lang,
    /// Preceding sentences, oldest first, to keep translations coherent.
    pub context: Vec<String>,
}

impl TranslateRequest {
    /// Rejects requests every backend must refuse.
    pub fn validate(&self) -> Result<()> {
        if self.source == self.target {
            return Err(CoreError::SameLanguage(self.source));
        }
        Ok(())
    }
}

/// Blocking translation backend. Callers on async code use `spawn_blocking`.
pub trait Translator: Send + Sync {
    fn name(&self) -> &str;

    fn translate(&self, req: &TranslateRequest) -> Result<String>;
}
