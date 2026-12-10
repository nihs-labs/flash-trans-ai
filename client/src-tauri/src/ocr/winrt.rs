//! Windows OCR (`Windows.Media.Ocr`). Needs the Windows OCR language pack for each
//! language (Settings → Time & Language → Language & region).
//!
//! WinRT does not report a per-line confidence, so recognized lines get confidence 1.0.

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine as WinOcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::core::HSTRING;

use super::{Frame, OcrEngine, Rect, TextBlock};
use crate::error::{CoreError, Result};
use crate::lang::Lang;

/// BCP-47 tag used to look up the OCR language pack.
pub fn language_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::Vi => "vi",
        Lang::En => "en",
        Lang::Ja => "ja",
    }
}

fn win_err(e: windows::core::Error) -> CoreError {
    CoreError::Ocr(format!("Windows OCR: {e}"))
}

fn language(lang: Lang) -> windows::core::Result<Language> {
    Language::CreateLanguage(&HSTRING::from(language_tag(lang)))
}

#[derive(Debug, Default)]
pub struct WinRtOcr;

impl WinRtOcr {
    pub fn new() -> Self {
        Self
    }
}

impl OcrEngine for WinRtOcr {
    fn name(&self) -> &str {
        "windows-ocr"
    }

    fn supports(&self, lang: Lang) -> bool {
        language(lang)
            .and_then(|l| WinOcrEngine::IsLanguageSupported(&l))
            .unwrap_or(false)
    }

    fn recognize(&self, frame: &Frame, hint: Option<Lang>) -> Result<Vec<TextBlock>> {
        if frame.rgba.len() != frame.width as usize * frame.height as usize * 4 {
            return Err(CoreError::Ocr("frame size mismatch".into()));
        }
        if frame.width == 0 || frame.height == 0 {
            return Ok(Vec::new());
        }
        let max = WinOcrEngine::MaxImageDimension().map_err(win_err)?;
        if frame.width > max || frame.height > max {
            return Err(CoreError::Ocr(format!(
                "Windows OCR: region {}x{} exceeds {max}px",
                frame.width, frame.height
            )));
        }
        let engine = match hint {
            Some(l) => WinOcrEngine::TryCreateFromLanguage(&language(l).map_err(win_err)?),
            None => WinOcrEngine::TryCreateFromUserProfileLanguages(),
        }
        .map_err(win_err)?;

        // RGBA → BGRA, the pixel format SoftwareBitmap / OCR expects.
        let mut bgra = frame.rgba.clone();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        let writer = DataWriter::new().map_err(win_err)?;
        writer.WriteBytes(&bgra).map_err(win_err)?;
        let buffer = writer.DetachBuffer().map_err(win_err)?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            frame.width as i32,
            frame.height as i32,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(win_err)?;

        let result = engine
            .RecognizeAsync(&bitmap)
            .map_err(win_err)?
            .join()
            .map_err(win_err)?;
        let lines = result.Lines().map_err(win_err)?;
        let mut blocks = Vec::new();
        for i in 0..lines.Size().map_err(win_err)? {
            let line = lines.GetAt(i).map_err(win_err)?;
            let text = line.Text().map_err(win_err)?.to_string();
            let words = line.Words().map_err(win_err)?;
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for j in 0..words.Size().map_err(win_err)? {
                let r = words
                    .GetAt(j)
                    .and_then(|w| w.BoundingRect())
                    .map_err(win_err)?;
                x0 = x0.min(r.X);
                y0 = y0.min(r.Y);
                x1 = x1.max(r.X + r.Width);
                y1 = y1.max(r.Y + r.Height);
            }
            if x1 < x0 {
                continue;
            }
            blocks.push(TextBlock {
                text,
                bbox: Rect {
                    x: x0.round() as i32,
                    y: y0.round() as i32,
                    width: (x1 - x0).round().max(0.0) as u32,
                    height: (y1 - y0).round().max(0.0) as u32,
                },
                confidence: 1.0,
                lang: None,
            });
        }
        Ok(blocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_003_03_windows_language_tags() {
        assert_eq!(language_tag(Lang::Vi), "vi");
        assert_eq!(language_tag(Lang::En), "en");
        assert_eq!(language_tag(Lang::Ja), "ja");
    }
}
