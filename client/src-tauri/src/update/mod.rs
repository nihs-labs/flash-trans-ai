//! Version display, version check, release notes and forced update (SPEC-013).

pub mod checker;
pub mod signed;

pub use checker::{Gate, Status, UpdateChecker, UpdateConfig, UpdateError, UpdateSink, UpdateView};
