//! macOS Vision OCR (`VNRecognizeTextRequest`, accurate level, language correction on).

use objc2::AllocAnyThread;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::CFData;
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use super::{Frame, OcrEngine, Rect, TextBlock};
use crate::error::{CoreError, Result};
use crate::lang::Lang;

/// Vision language identifier for `lang`.
pub fn vision_language(lang: Lang) -> &'static str {
    match lang {
        Lang::Vi => "vi-VT",
        Lang::En => "en-US",
        Lang::Ja => "ja-JP",
    }
}

/// Recognition languages for a source (`None` = auto: every supported language, Vision
/// picks per text with `automaticallyDetectsLanguage`).
pub fn recognition_languages(source: Option<Lang>) -> Vec<&'static str> {
    match source {
        Some(Lang::Ja) => vec!["ja-JP", "en-US"],
        Some(l) => vec![vision_language(l)],
        None => vec!["ja-JP", "vi-VT", "en-US"],
    }
}

pub struct VisionOcr {
    /// Languages Vision reports as supported for the accurate level.
    supported: Vec<String>,
}

impl Default for VisionOcr {
    fn default() -> Self {
        Self::new()
    }
}

impl VisionOcr {
    pub fn new() -> Self {
        let supported = autoreleasepool(|_| {
            let request = VNRecognizeTextRequest::new();
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
            // SAFETY: plain getter on a freshly created request.
            match unsafe { request.supportedRecognitionLanguagesAndReturnError() } {
                Ok(list) => list.iter().map(|s| s.to_string()).collect(),
                Err(_) => Vec::new(),
            }
        });
        Self { supported }
    }

    pub fn supported_languages(&self) -> &[String] {
        &self.supported
    }
}

/// Copies the RGBA frame into a `CGImage` (alpha ignored).
fn to_cg_image(frame: &Frame) -> Result<objc2_core_foundation::CFRetained<CGImage>> {
    let err = |what: &str| CoreError::Ocr(format!("Vision: cannot create {what}"));
    let data = CFData::from_bytes(&frame.rgba);
    let provider = CGDataProvider::with_cf_data(Some(&data)).ok_or_else(|| err("data provider"))?;
    let space = CGColorSpace::new_device_rgb().ok_or_else(|| err("color space"))?;
    let width = frame.width as usize;
    // SAFETY: `provider` holds width*height*4 bytes (checked by the caller); `decode` may be
    // null per the CGImageCreate docs.
    unsafe {
        CGImage::new(
            width,
            frame.height as usize,
            8,
            32,
            width * 4,
            Some(&space),
            CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0),
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .ok_or_else(|| err("image"))
}

impl OcrEngine for VisionOcr {
    fn name(&self) -> &str {
        "vision"
    }

    fn supports(&self, lang: Lang) -> bool {
        let code = vision_language(lang);
        self.supported
            .iter()
            .any(|s| s == code || s.split(['-', '_']).next() == Some(lang.code()))
    }

    fn recognize(&self, frame: &Frame, hint: Option<Lang>) -> Result<Vec<TextBlock>> {
        if frame.rgba.len() != frame.width as usize * frame.height as usize * 4 {
            return Err(CoreError::Ocr("frame size mismatch".into()));
        }
        if frame.width == 0 || frame.height == 0 {
            return Ok(Vec::new());
        }
        let image = to_cg_image(frame)?;
        let (w, h) = (frame.width as f64, frame.height as f64);
        let langs: Vec<&str> = recognition_languages(hint)
            .into_iter()
            .filter(|code| self.supported.is_empty() || self.supported.iter().any(|s| s == code))
            .collect();
        autoreleasepool(|_| {
            let request = VNRecognizeTextRequest::new();
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
            request.setUsesLanguageCorrection(true);
            let ns_langs: Vec<_> = langs.iter().map(|l| NSString::from_str(l)).collect();
            request.setRecognitionLanguages(&NSArray::from_retained_slice(&ns_langs));
            request.setAutomaticallyDetectsLanguage(hint.is_none());

            // SAFETY: empty options dictionary of the declared type.
            let handler = unsafe {
                VNImageRequestHandler::initWithCGImage_options(
                    VNImageRequestHandler::alloc(),
                    &image,
                    &NSDictionary::new(),
                )
            };
            let as_request: &VNRequest = &request;
            handler
                .performRequests_error(&NSArray::from_slice(&[as_request]))
                .map_err(|e| CoreError::Ocr(format!("Vision: {}", e.localizedDescription())))?;

            let mut blocks = Vec::new();
            let Some(results) = request.results() else {
                return Ok(blocks);
            };
            for obs in results.iter() {
                let Some(best) = obs.topCandidates(1).firstObject() else {
                    continue;
                };
                // SAFETY: plain getter; normalized rect with origin at the bottom-left.
                let bb = unsafe { obs.boundingBox() };
                let x = (bb.origin.x * w).round();
                let y = ((1.0 - bb.origin.y - bb.size.height) * h).round();
                blocks.push(TextBlock {
                    text: best.string().to_string(),
                    bbox: Rect {
                        x: x as i32,
                        y: y as i32,
                        width: (bb.size.width * w).round().max(0.0) as u32,
                        height: (bb.size.height * h).round().max(0.0) as u32,
                    },
                    confidence: best.confidence(),
                    lang: None,
                });
            }
            Ok(blocks)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_003_01_vision_languages_follow_source() {
        assert_eq!(recognition_languages(Some(Lang::Vi)), vec!["vi-VT"]);
        assert_eq!(recognition_languages(Some(Lang::En)), vec!["en-US"]);
        assert_eq!(recognition_languages(Some(Lang::Ja))[0], "ja-JP");
        assert_eq!(recognition_languages(None).len(), 3);
    }

    #[test]
    fn ac_003_08_vision_blank_frame_has_no_text() {
        let engine = VisionOcr::new();
        let frame = Frame {
            width: 64,
            height: 32,
            rgba: vec![255; 64 * 32 * 4],
        };
        assert_eq!(engine.recognize(&frame, Some(Lang::En)), Ok(Vec::new()));
    }
}
