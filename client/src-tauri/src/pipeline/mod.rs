//! Realtime capture → OCR → translate pipeline (SPEC-002).

pub mod capture;
pub mod debounce;
pub mod diff;
pub mod frame_memory;
pub mod permission;
pub mod plan;
pub mod runner;
