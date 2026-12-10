#![cfg(debug_assertions)]
//! Developer menu (SPEC-043): only exists in `debug_assertions` builds.
//!
//! This whole module is removed from release builds at compile time
//! (`#[cfg(debug_assertions)] mod dev_tools;` in `lib.rs`): there is no
//! runtime flag, environment variable or setting that brings it back.

pub mod commands;
pub mod settings;

pub use settings::{DevError, DevSettings, DevSettingsStore, MARKER};
