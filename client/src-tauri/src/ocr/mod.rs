//! OCR (SPEC-003). Concrete engines implement [`OcrEngine`]:
//! - [`vision`] — macOS Vision (`VNRecognizeTextRequest`), macOS only;
//! - [`winrt`] — `Windows.Media.Ocr`, Windows only;
//! - [`paddle`] — PaddleOCR ONNX via ONNX Runtime (`ort`), every OS.
//!
//! [`OcrService`] picks the engine ([`select`]), merges lines into blocks ([`layout`]),
//! normalizes text ([`normalize`]) and detects the language ([`langdetect`]).
//! Tests use [`mock::MockOcr`].

pub mod langdetect;
pub mod layout;
pub mod mock;
pub mod normalize;
pub mod paddle;
pub mod select;
pub mod service;
#[cfg(target_os = "macos")]
pub mod vision;
#[cfg(windows)]
pub mod winrt;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::lang::Lang;

pub use langdetect::detect_lang;
pub use service::{OcrModelSource, OcrOutput, OcrService};

/// An RGBA8 image captured from the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA bytes, `width * height * 4` long.
    pub rgba: Vec<u8>,
}

/// Axis-aligned rectangle in physical pixels, relative to the captured frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// A recognized piece of text and where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBlock {
    pub text: String,
    pub bbox: Rect,
    /// 0.0..=1.0
    pub confidence: f32,
    /// Detected language of `text` (filled in by [`OcrService`]).
    #[serde(default)]
    pub lang: Option<Lang>,
}

pub trait OcrEngine: Send + Sync {
    fn name(&self) -> &str;

    /// Recognize text in `frame`. `hint` is the expected language, if known.
    fn recognize(&self, frame: &Frame, hint: Option<Lang>) -> Result<Vec<TextBlock>>;

    /// Whether this engine can read `lang` on this machine (e.g. the Windows OCR
    /// language pack is installed). Defaults to `true`.
    fn supports(&self, _lang: Lang) -> bool {
        true
    }
}
