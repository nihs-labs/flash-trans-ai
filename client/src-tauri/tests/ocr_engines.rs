//! Real OCR engines on the fixtures in `tests/eval/ocr/` (SPEC-003). Ignored by default:
//!   cargo test -p flashtrans-ai --test ocr_engines -- --ignored --nocapture
//! PaddleOCR tests need an installed model (`FLASHTRANS_OCR_MODEL_DIR` or the app data dir).

mod ocr_support;

use std::time::Instant;

use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::ocr::paddle::PaddleOcr;
use flashtrans_ai_lib::ocr::{Frame, OcrEngine};
use ocr_support::*;

#[cfg(target_os = "macos")]
#[test]
#[ignore = "real engine: macOS Vision"]
fn ac_003_01_vision_reads_ja_en_vi_fixtures_with_os_engine() {
    use flashtrans_ai_lib::ocr::OcrService;
    let svc = OcrService::new(std::sync::Arc::new(FixedModel(None)), 0);
    for f in fixtures() {
        let out = svc.read(&f.frame, Some(f.lang)).unwrap();
        let c = cer(&f.truth, &out.text);
        println!("{:<12} {:>6} cer={c:.3} {:?}", f.name, out.engine, out.text);
        assert_eq!(out.engine, "vision");
        assert!(c < 0.2, "{}: {:?}", f.name, out.text);
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "real engine: macOS Vision"]
fn ac_003_07_vision_auto_source_detects_language() {
    use flashtrans_ai_lib::ocr::OcrService;
    let svc = OcrService::new(std::sync::Arc::new(FixedModel(None)), 0);
    for f in fixtures() {
        let out = svc.read(&f.frame, None).unwrap();
        println!("{:<12} auto → {:?} {:?}", f.name, out.lang, out.text);
        assert_eq!(out.lang, Some(f.lang), "{}: {:?}", f.name, out.text);
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "real engine: macOS Vision"]
fn ac_003_08_vision_empty_region_returns_empty_text() {
    use flashtrans_ai_lib::ocr::OcrService;
    let svc = OcrService::new(std::sync::Arc::new(FixedModel(None)), 0);
    let blank = Frame {
        width: 400,
        height: 100,
        rgba: [30u8, 30, 30, 255].repeat(400 * 100),
    };
    let out = svc.read(&blank, Some(Lang::Ja)).unwrap();
    assert_eq!(out.text, "");
}

#[test]
#[ignore = "real engine: PaddleOCR model + ONNX Runtime"]
fn ac_003_09_paddle_real_model_reads_ja_en_and_is_loaded_once() {
    let Some(dir) = paddle_model_dir() else {
        eprintln!("skipped: no PaddleOCR model installed");
        return;
    };
    let t0 = Instant::now();
    let svc = paddle_service(dir.clone(), 4);
    let first = fixtures()
        .into_iter()
        .find(|f| f.name == "ja-subtitle")
        .unwrap();
    let out = svc.read(&first.frame, Some(Lang::Ja)).unwrap();
    let cold = t0.elapsed();
    let t1 = Instant::now();
    let again = svc.read(&first.frame, Some(Lang::Ja)).unwrap();
    let warm = t1.elapsed();
    println!("cold (load + OCR) {cold:?}, warm {warm:?}: {:?}", out.text);
    assert_eq!(out.text, again.text);
    assert!(warm < cold, "second read must reuse the loaded model");
    for f in fixtures().into_iter().filter(|f| f.lang != Lang::Vi) {
        let out = svc.read(&f.frame, Some(f.lang)).unwrap();
        let c = cer(&f.truth, &out.text);
        println!("{:<12} cer={c:.3} {:?}", f.name, out.text);
        assert!(c < 0.2, "{}: {:?}", f.name, out.text);
    }
    let engine = PaddleOcr::load(&dir, 2).unwrap();
    assert!(engine.supports(Lang::Ja) && engine.supports(Lang::En));
    assert!(!engine.supports(Lang::Vi));
}

#[test]
#[ignore = "real engine: PaddleOCR model + ONNX Runtime"]
fn ac_003_08_paddle_empty_region_returns_empty_text() {
    let Some(dir) = paddle_model_dir() else {
        eprintln!("skipped: no PaddleOCR model installed");
        return;
    };
    let svc = paddle_service(dir, 0);
    let blank = Frame {
        width: 400,
        height: 100,
        rgba: [255u8, 255, 255, 255].repeat(400 * 100),
    };
    assert_eq!(svc.read(&blank, Some(Lang::En)).unwrap().text, "");
}
