//! Quality eval (SPEC-023): pure logic + runner shared by `examples/quality_eval.rs`
//! (`pnpm eval`) and `tests/quality_eval.rs` (fake backends, part of `test:all`).
#![allow(dead_code)]

pub mod chrf;
pub mod data;
pub mod real;
pub mod report;
pub mod runner;
pub mod unclean;

use std::path::{Path, PathBuf};

/// Root of the client project (`src-tauri/..`).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
