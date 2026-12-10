//! AC-003-04: CER of each OCR engine on the fixtures in `tests/eval/ocr/`, checked against
//! `tests/eval/thresholds.json`. Real engines → ignored by default; run on a dev machine:
//!   cargo test -p flashtrans-ai --release --test ocr_eval -- --ignored --nocapture
//! Prints CER and median latency per fixture (numbers recorded in ADR-001).

mod ocr_support;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::ocr::OcrService;
use ocr_support::*;

const RUNS: usize = 5;

/// `ocr.<engine>.<lang>` = max allowed mean CER.
fn thresholds() -> BTreeMap<String, BTreeMap<String, f64>> {
    let path = fixtures_dir().join("../thresholds.json");
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    serde_json::from_value(json["ocr"].clone()).unwrap()
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

/// Runs `svc` on every fixture whose language is in `langs`; returns mean CER per lang.
fn evaluate(engine: &str, svc: &OcrService, langs: &[Lang]) -> BTreeMap<String, f64> {
    let mut per_lang: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    println!("\n== {engine} ==");
    println!("{:<12} {:>6} {:>9}  text", "fixture", "CER", "median");
    for f in fixtures().into_iter().filter(|f| langs.contains(&f.lang)) {
        let _ = svc.read(&f.frame, Some(f.lang)).unwrap(); // warm-up (model load)
        let mut times = Vec::new();
        let mut text = String::new();
        for _ in 0..RUNS {
            let t = Instant::now();
            text = svc.read(&f.frame, Some(f.lang)).unwrap().text;
            times.push(t.elapsed());
        }
        let c = cer(&f.truth, &text);
        println!(
            "{:<12} {:>5.1}% {:>7.1}ms  {:?} ({}x{})",
            f.name,
            c * 100.0,
            median(times).as_secs_f64() * 1000.0,
            text,
            f.frame.width,
            f.frame.height
        );
        per_lang
            .entry(f.lang.code().to_string())
            .or_default()
            .push(c);
    }
    per_lang
        .into_iter()
        .map(|(l, v)| {
            let mean = v.iter().sum::<f64>() / v.len() as f64;
            println!("{engine} {l}: mean CER {:.2}%", mean * 100.0);
            (l, mean)
        })
        .collect()
}

fn check(engine: &str, measured: &BTreeMap<String, f64>) {
    let limits = thresholds();
    let limits = limits
        .get(engine)
        .unwrap_or_else(|| panic!("no thresholds for {engine}"));
    for (lang, cer) in measured {
        let max = limits
            .get(lang)
            .unwrap_or_else(|| panic!("no threshold for {engine}.{lang}"));
        assert!(
            cer <= max,
            "{engine} {lang}: CER {:.2}% > {:.2}%",
            cer * 100.0,
            max * 100.0
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "eval: real macOS Vision"]
fn ac_003_04_vision_cer_within_thresholds() {
    let svc = OcrService::new(std::sync::Arc::new(FixedModel(None)), 0);
    let measured = evaluate("vision", &svc, &Lang::ALL);
    check("vision", &measured);
}

#[test]
#[ignore = "eval: real PaddleOCR model"]
fn ac_003_04_paddle_cer_within_thresholds() {
    let Some(dir) = paddle_model_dir() else {
        eprintln!("skipped: no PaddleOCR model installed");
        return;
    };
    let threads = std::env::var("FLASHTRANS_OCR_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    let svc = paddle_service(dir, threads);
    let measured = evaluate("paddleocr", &svc, &[Lang::Ja, Lang::En]);
    check("paddleocr", &measured);
}

#[test]
fn ac_003_04_cer_metric_and_thresholds_file_are_valid() {
    assert_eq!(cer("abc", "abc"), 0.0);
    assert!((cer("abcd", "abxd") - 0.25).abs() < 1e-9);
    assert_eq!(cer("今日は いい", "今日はいい"), 0.0);
    let t = thresholds();
    for (engine, langs) in [
        ("vision", vec!["ja", "en", "vi"]),
        ("paddleocr", vec!["ja", "en"]),
    ] {
        for l in langs {
            let v = t[engine][l];
            assert!(v > 0.0 && v <= 0.1, "{engine}.{l} = {v}");
        }
    }
}
