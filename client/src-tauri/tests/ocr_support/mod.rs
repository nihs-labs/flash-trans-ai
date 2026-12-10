//! Shared helpers for the real-engine OCR tests (`ocr_engines.rs`, `ocr_eval.rs`).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::ocr::normalize::normalize_text;
use flashtrans_ai_lib::ocr::select::Platform;
use flashtrans_ai_lib::ocr::{Frame, OcrModelSource, OcrService, paddle};

/// `tests/eval/ocr/` at the repo root.
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/eval/ocr")
}

pub fn load_frame(path: &Path) -> Frame {
    let img = image::open(path)
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()))
        .to_rgba8();
    Frame {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

pub struct Fixture {
    pub name: String,
    pub lang: Lang,
    pub frame: Frame,
    pub truth: String,
}

/// Every `<lang>-<kind>.png` with its `<lang>-<kind>.txt` ground truth.
pub fn fixtures() -> Vec<Fixture> {
    let dir = fixtures_dir();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".png"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|png| {
            let stem = png.trim_end_matches(".png").to_string();
            let lang: Lang = stem.split('-').next().unwrap().parse().unwrap();
            let truth = std::fs::read_to_string(dir.join(format!("{stem}.txt"))).unwrap();
            Fixture {
                frame: load_frame(&dir.join(&png)),
                name: stem,
                lang,
                truth,
            }
        })
        .collect()
}

/// Installed PaddleOCR model dir: `$FLASHTRANS_OCR_MODEL_DIR`, else the app data dir of
/// the `paddleocr-ja-en` model on macOS.
pub fn paddle_model_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("FLASHTRANS_OCR_MODEL_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var("HOME").ok()?;
    let dir = PathBuf::from(home).join(
        "Library/Application Support/io.github.nihs-labs.flashtransai/models/paddleocr-ja-en",
    );
    dir.join("rec.onnx").exists().then_some(dir)
}

pub struct FixedModel(pub Option<PathBuf>);
impl OcrModelSource for FixedModel {
    fn active_ocr_dir(&self) -> Option<PathBuf> {
        self.0.clone()
    }
}

/// Service forced onto PaddleOCR (Linux policy) with the real loader.
pub fn paddle_service(dir: PathBuf, threads: u32) -> OcrService {
    OcrService::with_engines(
        Platform::Linux,
        None,
        Arc::new(FixedModel(Some(dir))),
        Box::new(paddle::load_engine),
        threads,
    )
}

/// Character error rate after normalization (whitespace runs, line breaks → one space;
/// no spaces between CJK characters).
pub fn cer(truth: &str, hyp: &str) -> f64 {
    let t: Vec<char> = normalize_text(truth).chars().collect();
    let h: Vec<char> = normalize_text(hyp).chars().collect();
    if t.is_empty() {
        return if h.is_empty() { 0.0 } else { 1.0 };
    }
    let mut prev: Vec<usize> = (0..=h.len()).collect();
    for (i, tc) in t.iter().enumerate() {
        let mut cur = vec![i + 1; h.len() + 1];
        for (j, hc) in h.iter().enumerate() {
            let sub = prev[j] + usize::from(tc != hc);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[h.len()] as f64 / t.len() as f64
}
