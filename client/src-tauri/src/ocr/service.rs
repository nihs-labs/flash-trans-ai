//! Public OCR entry point used by the pipeline (SPEC-003).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use super::langdetect::detect_lang;
use super::layout::merge_blocks;
use super::normalize::normalize_text;
use super::select::{EngineChoice, Platform, Selection, select_engine};
use super::{Frame, OcrEngine, TextBlock};
use crate::error::{CoreError, Result};
use crate::lang::Lang;

/// Results whose mean confidence is below this are treated as "no text" (AC-003-08).
pub const MIN_MEAN_CONFIDENCE: f32 = 0.4;

/// Result of one OCR pass.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrOutput {
    /// Normalized text, blocks joined by `'\n'` in reading order. Empty = nothing to translate.
    pub text: String,
    /// Same text with one `'\n'` per OCR line (AC-040-30, AC-005-18): what "Chép gốc"
    /// copies. `text` stays joined: it is the translator input.
    pub original: String,
    pub blocks: Vec<TextBlock>,
    /// `source` if given, otherwise the detected language.
    pub lang: Option<Lang>,
    /// Name of the engine that produced the result.
    pub engine: String,
    /// Mean confidence of the raw engine output (0.0 when nothing was read).
    pub confidence: f32,
}

/// Where the active OCR model lives (implemented by the model store, SPEC-006).
pub trait OcrModelSource: Send + Sync {
    /// Dir of the active installed OCR model (contains det.onnx, rec.onnx, dict.txt), if any.
    fn active_ocr_dir(&self) -> Option<PathBuf>;
}

/// Loads a PaddleOCR engine from a model dir with `cpu_threads` (0 = automatic).
pub type PaddleLoader = dyn Fn(&Path, u32) -> Result<Arc<dyn OcrEngine>> + Send + Sync;

struct LoadedPaddle {
    dir: PathBuf,
    threads: u32,
    engine: Arc<dyn OcrEngine>,
}

pub struct OcrService {
    platform: Platform,
    native: Option<Arc<dyn OcrEngine>>,
    models: Arc<dyn OcrModelSource>,
    loader: Box<PaddleLoader>,
    cpu_threads: AtomicU32,
    paddle: Mutex<Option<LoadedPaddle>>,
    /// Last PaddleOCR use, for [`Self::unload_if_idle`] (SPEC-021 AC-021-22).
    last_used: Mutex<tokio::time::Instant>,
}

/// The OS OCR engine of this build target, if any.
fn default_native() -> Option<Arc<dyn OcrEngine>> {
    #[cfg(target_os = "macos")]
    {
        Some(Arc::new(super::vision::VisionOcr::new()))
    }
    #[cfg(windows)]
    {
        Some(Arc::new(super::winrt::WinRtOcr::new()))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

impl OcrService {
    /// Service with this OS's engines and PaddleOCR via ONNX Runtime.
    pub fn new(models: Arc<dyn OcrModelSource>, cpu_threads: u32) -> Self {
        Self::with_engines(
            Platform::current(),
            default_native(),
            models,
            Box::new(super::paddle::load_engine),
            cpu_threads,
        )
    }

    /// Service with explicit engines (tests, or forcing a platform policy).
    pub fn with_engines(
        platform: Platform,
        native: Option<Arc<dyn OcrEngine>>,
        models: Arc<dyn OcrModelSource>,
        loader: Box<PaddleLoader>,
        cpu_threads: u32,
    ) -> Self {
        Self {
            platform,
            native,
            models,
            loader,
            cpu_threads: AtomicU32::new(cpu_threads),
            paddle: Mutex::new(None),
            last_used: Mutex::new(tokio::time::Instant::now()),
        }
    }

    /// Frees the PaddleOCR ONNX sessions after `limit` without a read; the next
    /// read loads them again. `0` = never (AC-021-22).
    pub fn unload_if_idle(&self, limit: std::time::Duration) -> bool {
        if limit.is_zero() {
            return false;
        }
        let idle = tokio::time::Instant::now().duration_since(
            *self
                .last_used
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if idle < limit {
            return false;
        }
        self.paddle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .is_some()
    }

    /// `performance.cpu_threads` (0 = automatic). Applied on the next PaddleOCR run.
    pub fn set_cpu_threads(&self, n: u32) {
        self.cpu_threads.store(n, Ordering::Relaxed);
    }

    fn selection(&self, source: Option<Lang>, model_dir: Option<&Path>) -> Selection {
        select_engine(
            self.platform,
            self.native.as_deref(),
            model_dir.is_some(),
            source,
        )
    }

    /// Warning (codes + parameters) if the chosen engine cannot read `source` here.
    pub fn capability_warning(&self, source: Option<Lang>) -> Option<Vec<crate::i18n::AppError>> {
        let dir = self.models.active_ocr_dir();
        self.selection(source, dir.as_deref()).warning
    }

    /// Fixed source language that no engine can read here (Windows only, AC-003-12).
    /// Evaluated on every call, nothing is cached (AC-003-17).
    pub fn unreadable_source(&self, source: Option<Lang>) -> Option<Lang> {
        let dir = self.models.active_ocr_dir();
        let sel = self.selection(source, dir.as_deref());
        super::select::unreadable_source(self.platform, &sel, source)
    }

    /// The PaddleOCR engine for `dir`, loading it only when the model dir or thread count
    /// changed since the last call (AC-003-09 / AC-003-10).
    fn paddle_engine(&self, dir: &Path) -> Result<Arc<dyn OcrEngine>> {
        let threads = self.cpu_threads.load(Ordering::Relaxed);
        *self
            .last_used
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = tokio::time::Instant::now();
        let mut slot = self
            .paddle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(loaded) = slot.as_ref()
            && loaded.dir == dir
            && loaded.threads == threads
        {
            return Ok(Arc::clone(&loaded.engine));
        }
        // Drop the old model before loading the new one to keep peak RAM low.
        *slot = None;
        let engine = (self.loader)(dir, threads)?;
        *slot = Some(LoadedPaddle {
            dir: dir.to_path_buf(),
            threads,
            engine: Arc::clone(&engine),
        });
        Ok(engine)
    }

    /// Runs OCR on `frame`. Blocking — call from `spawn_blocking`.
    /// `source` = `translate.source` (`None` = auto).
    ///
    /// Engine errors are returned as [`CoreError::Ocr`]; the service stays usable for the
    /// next frame (AC-003-11).
    pub fn read(&self, frame: &Frame, source: Option<Lang>) -> Result<OcrOutput> {
        let expected = u64::from(frame.width) * u64::from(frame.height) * 4;
        if frame.rgba.len() as u64 != expected {
            return Err(CoreError::Ocr(format!(
                "frame {}x{} has {} bytes, expected {expected}",
                frame.width,
                frame.height,
                frame.rgba.len()
            )));
        }
        let dir = self.models.active_ocr_dir();
        let engine: Arc<dyn OcrEngine> = match self.selection(source, dir.as_deref()).engine {
            EngineChoice::Native => self
                .native
                .clone()
                .ok_or_else(|| CoreError::Ocr("no OS OCR engine".into()))?,
            EngineChoice::Paddle => match dir.as_deref() {
                Some(d) => self.paddle_engine(d)?,
                None => return Err(CoreError::Ocr("no active OCR model".into())),
            },
            EngineChoice::None => {
                return Err(CoreError::Ocr("no OCR engine available".into()));
            }
        };
        if frame.width == 0 || frame.height == 0 {
            return Ok(build_output(Vec::new(), source, engine.name()));
        }
        let raw = engine.recognize(frame, source)?;
        Ok(build_output(raw, source, engine.name()))
    }
}

/// Turns raw engine boxes into the pipeline result: confidence gate (AC-003-08), block
/// merge (AC-003-05), normalization (AC-003-06) and language detection (AC-003-07).
pub fn build_output(raw: Vec<TextBlock>, source: Option<Lang>, engine: &str) -> OcrOutput {
    let raw: Vec<TextBlock> = raw
        .into_iter()
        .filter(|b| !b.text.trim().is_empty())
        .collect();
    let confidence = if raw.is_empty() {
        0.0
    } else {
        raw.iter().map(|b| b.confidence).sum::<f32>() / raw.len() as f32
    };
    let empty = OcrOutput {
        text: String::new(),
        original: String::new(),
        blocks: Vec::new(),
        lang: source,
        engine: engine.to_string(),
        confidence,
    };
    if raw.is_empty() || confidence < MIN_MEAN_CONFIDENCE {
        return empty;
    }
    let mut originals: Vec<String> = Vec::new();
    let blocks: Vec<TextBlock> = merge_blocks(raw)
        .into_iter()
        .filter_map(|mut b| {
            let lines: Vec<String> = b
                .text
                .lines()
                .map(normalize_text)
                .filter(|l| !l.is_empty())
                .collect();
            b.text = normalize_text(&b.text);
            if b.text.is_empty() {
                return None;
            }
            b.lang = source.or_else(|| detect_lang(&b.text));
            originals.push(lines.join("\n"));
            Some(b)
        })
        .collect();
    if blocks.is_empty() {
        return empty;
    }
    let text = blocks
        .iter()
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    OcrOutput {
        lang: source.or_else(|| detect_lang(&text)),
        text,
        original: originals.join("\n"),
        blocks,
        engine: engine.to_string(),
        confidence,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::i18n::ErrorCode;
    use crate::ocr::Rect;
    use crate::ocr::mock::MockOcr;

    fn tb(text: &str, y: i32, conf: f32) -> TextBlock {
        TextBlock {
            text: text.into(),
            bbox: Rect {
                x: 10,
                y,
                width: 300,
                height: 20,
            },
            confidence: conf,
            lang: None,
        }
    }

    fn frame() -> Frame {
        Frame {
            width: 4,
            height: 2,
            rgba: vec![0; 32],
        }
    }

    /// Model store fake whose active dir can be switched at runtime.
    #[derive(Default)]
    struct Models(Mutex<Option<PathBuf>>);
    impl Models {
        fn set(&self, dir: Option<&str>) {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = dir.map(PathBuf::from);
        }
    }
    impl OcrModelSource for Models {
        fn active_ocr_dir(&self) -> Option<PathBuf> {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }
    }

    /// Engine named after the model dir it was "loaded" from.
    struct Named(String);
    impl OcrEngine for Named {
        fn name(&self) -> &str {
            &self.0
        }
        fn recognize(&self, _f: &Frame, _h: Option<Lang>) -> Result<Vec<TextBlock>> {
            Ok(vec![tb("hello", 0, 0.9)])
        }
    }

    /// Paddle loader fake recording (dir, threads) of every load.
    fn counting_loader(log: Arc<Mutex<Vec<(PathBuf, u32)>>>) -> Box<PaddleLoader> {
        Box::new(move |dir: &Path, threads: u32| {
            log.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((dir.to_path_buf(), threads));
            Ok(Arc::new(Named(format!("paddle:{}", dir.display()))) as Arc<dyn OcrEngine>)
        })
    }

    fn linux_service(models: Arc<Models>, log: Arc<Mutex<Vec<(PathBuf, u32)>>>) -> OcrService {
        OcrService::with_engines(Platform::Linux, None, models, counting_loader(log), 4)
    }

    #[test]
    fn ac_003_01_service_uses_os_engine_on_macos_and_windows() {
        for platform in [Platform::MacOs, Platform::Windows] {
            let models = Arc::new(Models::default());
            models.set(Some("/m/paddle"));
            let log = Arc::new(Mutex::new(Vec::new()));
            let native: Arc<dyn OcrEngine> = Arc::new(MockOcr::new(vec![tb("Hello", 0, 0.9)]));
            let svc = OcrService::with_engines(
                platform,
                Some(native),
                models,
                counting_loader(Arc::clone(&log)),
                0,
            );
            let out = svc.read(&frame(), Some(Lang::En));
            assert_eq!(out.map(|o| o.engine), Ok("mock".to_string()));
            assert!(log.lock().map(|l| l.is_empty()).unwrap_or(false));
        }
    }

    #[test]
    fn ac_003_01_service_uses_active_paddle_model_on_linux() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let svc = linux_service(models, Arc::new(Mutex::new(Vec::new())));
        let out = svc.read(&frame(), Some(Lang::Ja));
        assert_eq!(out.map(|o| o.engine), Ok("paddle:/m/ocr-a".to_string()));
    }

    #[test]
    fn ac_003_02_capability_warning_for_vietnamese_on_linux_only() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let svc = linux_service(models, Arc::new(Mutex::new(Vec::new())));
        for source in [Some(Lang::Vi), None] {
            let w = svc.capability_warning(source).unwrap_or_default();
            assert_eq!(
                w.iter().map(|e| e.code).collect::<Vec<_>>(),
                [ErrorCode::OcrNoVietnamese]
            );
        }
        assert_eq!(svc.capability_warning(Some(Lang::Ja)), None);
        assert_eq!(svc.capability_warning(Some(Lang::En)), None);
        // Warning does not block reading.
        assert!(svc.read(&frame(), Some(Lang::Vi)).is_ok());
    }

    #[test]
    fn ac_003_03_windows_without_language_pack_falls_back_to_paddle() {
        struct NoJa;
        impl OcrEngine for NoJa {
            fn name(&self) -> &str {
                "winrt"
            }
            fn recognize(&self, _f: &Frame, _h: Option<Lang>) -> Result<Vec<TextBlock>> {
                Err(CoreError::Ocr("language pack missing".into()))
            }
            fn supports(&self, lang: Lang) -> bool {
                lang != Lang::Ja
            }
        }
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let svc = OcrService::with_engines(
            Platform::Windows,
            Some(Arc::new(NoJa)),
            models,
            counting_loader(Arc::new(Mutex::new(Vec::new()))),
            0,
        );
        let warning = svc.capability_warning(Some(Lang::Ja)).unwrap_or_default();
        assert_eq!(warning[0].params["uri"], "ms-settings:regionlanguage");
        let out = svc.read(&frame(), Some(Lang::Ja));
        assert_eq!(out.map(|o| o.engine), Ok("paddle:/m/ocr-a".to_string()));
        // English is installed → stays on the OS engine, no warning.
        assert_eq!(svc.capability_warning(Some(Lang::En)), None);
    }

    #[test]
    fn ac_003_08_empty_region_returns_empty_text() {
        let out = build_output(vec![], Some(Lang::Ja), "mock");
        assert_eq!(out.text, "");
        assert!(out.blocks.is_empty());
    }

    #[test]
    fn ac_003_08_low_mean_confidence_returns_empty_text() {
        let raw = vec![tb("noise", 0, 0.5), tb("garbage", 30, 0.2)]; // mean 0.35
        let out = build_output(raw, None, "mock");
        assert_eq!(out.text, "");
        assert!(out.blocks.is_empty());
        assert!((out.confidence - 0.35).abs() < 1e-6);

        let raw = vec![tb("Hello", 0, 0.4), tb("there", 22, 0.4)]; // mean exactly 0.4 → kept
        assert_eq!(build_output(raw, None, "mock").text, "Hello there");
    }

    #[test]
    fn ac_003_08_service_returns_empty_for_whitespace_only_result() {
        let models = Arc::new(Models::default());
        let native: Arc<dyn OcrEngine> = Arc::new(MockOcr::new(vec![tb("   ", 0, 0.9)]));
        let svc = OcrService::with_engines(
            Platform::MacOs,
            Some(native),
            models,
            counting_loader(Arc::new(Mutex::new(Vec::new()))),
            0,
        );
        assert_eq!(svc.read(&frame(), None).map(|o| o.text), Ok(String::new()));
    }

    #[test]
    fn ac_003_05_output_text_joins_blocks_in_reading_order() {
        let raw = vec![
            tb("third block", 200, 0.9),
            tb("first line", 0, 0.9),
            tb("second line", 25, 0.9),
        ];
        let out = build_output(raw, Some(Lang::En), "mock");
        assert_eq!(out.text, "first line second line\nthird block");
        assert_eq!(out.blocks.len(), 2);
    }

    #[test]
    fn ac_040_30_original_keeps_one_newline_per_ocr_line() {
        let raw = vec![
            tb("今日はとても暑いですね", 0, 0.9),
            tb("明日は雨が降るでしょう", 25, 0.9),
        ];
        let out = build_output(raw, Some(Lang::Ja), "mock");
        assert_eq!(
            out.original,
            "今日はとても暑いですね\n明日は雨が降るでしょう"
        );
        // Translator input stays joined.
        assert_eq!(out.text, "今日はとても暑いですね明日は雨が降るでしょう");
        assert_eq!(out.blocks.len(), 1);
    }

    #[test]
    fn ac_003_06_output_text_is_normalized() {
        let raw = vec![tb("  今日 は  いい 天気 ", 0, 0.9)];
        assert_eq!(build_output(raw, None, "mock").text, "今日はいい天気");
    }

    #[test]
    fn ac_003_07_auto_source_sets_detected_language_on_output_and_blocks() {
        let raw = vec![tb("Xin chào các bạn", 0, 0.9), tb("こんにちは", 200, 0.9)];
        let out = build_output(raw, None, "mock");
        assert_eq!(out.blocks[0].lang, Some(Lang::Vi));
        assert_eq!(out.blocks[1].lang, Some(Lang::Ja));
        assert_eq!(out.lang, Some(Lang::Ja)); // kana anywhere → ja
        // Explicit source wins over detection.
        let raw = vec![tb("Hello", 0, 0.9)];
        assert_eq!(
            build_output(raw, Some(Lang::Vi), "mock").lang,
            Some(Lang::Vi)
        );
    }

    #[test]
    fn ac_003_09_paddle_model_loaded_once_with_configured_threads() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let log = Arc::new(Mutex::new(Vec::new()));
        let svc = linux_service(models, Arc::clone(&log));
        for _ in 0..5 {
            assert!(svc.read(&frame(), Some(Lang::En)).is_ok());
        }
        let loads = log.lock().map(|l| l.clone()).unwrap_or_default();
        assert_eq!(loads, vec![(PathBuf::from("/m/ocr-a"), 4)]);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_22_paddle_is_freed_after_idle_and_reloads_on_next_read() {
        use std::time::Duration;
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let log = Arc::new(Mutex::new(Vec::new()));
        let svc = linux_service(models, Arc::clone(&log));
        let before = svc.read(&frame(), Some(Lang::En)).unwrap();
        let ten = Duration::from_secs(600);
        tokio::time::advance(ten - Duration::from_secs(1)).await;
        assert!(!svc.unload_if_idle(ten), "not idle long enough");
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(!svc.unload_if_idle(Duration::ZERO), "0 = never");
        assert!(svc.unload_if_idle(ten), "idle for 10 min → freed");
        assert!(!svc.unload_if_idle(ten), "already freed");
        let after = svc.read(&frame(), Some(Lang::En)).unwrap();
        assert_eq!(before, after, "same result after reloading");
        assert_eq!(log.lock().map(|l| l.len()).unwrap_or(0), 2, "loaded twice");
    }

    #[test]
    fn ac_003_09_cpu_threads_change_applies_on_next_run() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let log = Arc::new(Mutex::new(Vec::new()));
        let svc = linux_service(models, Arc::clone(&log));
        assert!(svc.read(&frame(), Some(Lang::En)).is_ok());
        svc.set_cpu_threads(0); // 0 = automatic
        assert!(svc.read(&frame(), Some(Lang::En)).is_ok());
        assert!(svc.read(&frame(), Some(Lang::En)).is_ok());
        let loads = log.lock().map(|l| l.clone()).unwrap_or_default();
        assert_eq!(
            loads,
            vec![
                (PathBuf::from("/m/ocr-a"), 4),
                (PathBuf::from("/m/ocr-a"), 0)
            ]
        );
    }

    #[test]
    fn ac_003_10_switching_active_model_uses_new_model_on_next_read() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let log = Arc::new(Mutex::new(Vec::new()));
        let svc = linux_service(Arc::clone(&models), Arc::clone(&log));
        assert_eq!(
            svc.read(&frame(), Some(Lang::Ja)).map(|o| o.engine),
            Ok("paddle:/m/ocr-a".to_string())
        );
        models.set(Some("/m/ocr-b"));
        assert_eq!(
            svc.read(&frame(), Some(Lang::Ja)).map(|o| o.engine),
            Ok("paddle:/m/ocr-b".to_string())
        );
        assert_eq!(log.lock().map(|l| l.len()).unwrap_or(0), 2);
    }

    #[test]
    fn ac_003_11_engine_error_skips_frame_and_next_frame_works() {
        /// Fails on the first call only.
        struct FlakyOnce(AtomicUsize);
        impl OcrEngine for FlakyOnce {
            fn name(&self) -> &str {
                "flaky"
            }
            fn recognize(&self, _f: &Frame, _h: Option<Lang>) -> Result<Vec<TextBlock>> {
                if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err(CoreError::Ocr("Vision request failed".into()))
                } else {
                    Ok(vec![tb("Hello", 0, 0.9)])
                }
            }
        }
        let svc = OcrService::with_engines(
            Platform::MacOs,
            Some(Arc::new(FlakyOnce(AtomicUsize::new(0)))),
            Arc::new(Models::default()),
            counting_loader(Arc::new(Mutex::new(Vec::new()))),
            0,
        );
        assert_eq!(
            svc.read(&frame(), Some(Lang::En)),
            Err(CoreError::Ocr("Vision request failed".into()))
        );
        assert_eq!(
            svc.read(&frame(), Some(Lang::En)).map(|o| o.text),
            Ok("Hello".to_string())
        );
    }

    #[test]
    fn ac_003_11_paddle_load_error_is_not_cached() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/broken"));
        let attempts = Arc::new(AtomicUsize::new(0));
        let a = Arc::clone(&attempts);
        let loader: Box<PaddleLoader> = Box::new(move |dir: &Path, _t: u32| {
            if a.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(CoreError::Ocr("ONNX load failed".into()))
            } else {
                Ok(Arc::new(Named(format!("paddle:{}", dir.display()))) as Arc<dyn OcrEngine>)
            }
        });
        let svc = OcrService::with_engines(Platform::Linux, None, models, loader, 0);
        assert!(svc.read(&frame(), Some(Lang::En)).is_err());
        assert!(svc.read(&frame(), Some(Lang::En)).is_ok());
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn ac_003_11_malformed_frame_is_an_error_not_a_panic() {
        let svc = OcrService::with_engines(
            Platform::MacOs,
            Some(Arc::new(MockOcr::default())),
            Arc::new(Models::default()),
            counting_loader(Arc::new(Mutex::new(Vec::new()))),
            0,
        );
        let bad = Frame {
            width: 10,
            height: 10,
            rgba: vec![0; 3],
        };
        assert!(matches!(svc.read(&bad, None), Err(CoreError::Ocr(_))));
    }

    /// OS engine fake whose installed languages can change at runtime and which
    /// counts `recognize` calls.
    struct PackNative {
        langs: Mutex<Vec<Lang>>,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl PackNative {
        fn new(langs: &[Lang]) -> Arc<Self> {
            Arc::new(Self {
                langs: Mutex::new(langs.to_vec()),
                calls: std::sync::atomic::AtomicUsize::new(0),
            })
        }
    }
    impl OcrEngine for Arc<PackNative> {
        fn name(&self) -> &str {
            "winrt"
        }
        fn recognize(&self, _f: &Frame, _h: Option<Lang>) -> Result<Vec<TextBlock>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(vec![])
        }
        fn supports(&self, lang: Lang) -> bool {
            self.langs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&lang)
        }
    }

    fn pack_service(
        platform: Platform,
        native: &Arc<PackNative>,
        model: Option<&str>,
    ) -> (OcrService, Arc<Models>) {
        let models = Arc::new(Models::default());
        models.set(model);
        let svc = OcrService::with_engines(
            platform,
            Some(Arc::new(Arc::clone(native))),
            models.clone(),
            counting_loader(Arc::new(Mutex::new(Vec::new()))),
            0,
        );
        (svc, models)
    }

    #[test]
    fn ac_003_12_windows_without_pack_or_model_cannot_read_ja_and_en() {
        let native = PackNative::new(&[Lang::Vi]);
        let (svc, _) = pack_service(Platform::Windows, &native, None);
        assert_eq!(svc.unreadable_source(Some(Lang::Ja)), Some(Lang::Ja));
        assert_eq!(svc.unreadable_source(Some(Lang::En)), Some(Lang::En));
        assert_eq!(svc.unreadable_source(Some(Lang::Vi)), None);
        assert_eq!(native.calls.load(Ordering::SeqCst), 0, "no OCR call");
    }

    #[test]
    fn ac_003_13_windows_vi_is_unreadable_with_or_without_a_paddle_model() {
        let native = PackNative::new(&[Lang::Ja, Lang::En]);
        for model in [None, Some("/m/ocr-a")] {
            let (svc, _) = pack_service(Platform::Windows, &native, model);
            assert_eq!(svc.unreadable_source(Some(Lang::Vi)), Some(Lang::Vi));
        }
    }

    #[test]
    fn ac_003_14_windows_with_paddle_model_reads_ja_and_en() {
        let native = PackNative::new(&[Lang::Vi]);
        let (svc, _) = pack_service(Platform::Windows, &native, Some("/m/ocr-a"));
        assert_eq!(svc.unreadable_source(Some(Lang::Ja)), None);
        assert_eq!(svc.unreadable_source(Some(Lang::En)), None);
    }

    #[test]
    fn ac_003_15_linux_vi_is_never_unreadable() {
        let models = Arc::new(Models::default());
        models.set(Some("/m/ocr-a"));
        let svc = linux_service(models, Arc::new(Mutex::new(Vec::new())));
        assert_eq!(svc.unreadable_source(Some(Lang::Vi)), None);
        assert!(
            svc.capability_warning(Some(Lang::Vi)).is_some(),
            "warning kept"
        );
    }

    #[test]
    fn ac_003_16_auto_source_is_never_unreadable_on_windows() {
        let native = PackNative::new(&[]);
        let (svc, _) = pack_service(Platform::Windows, &native, None);
        assert_eq!(svc.unreadable_source(None), None);
    }

    #[test]
    fn ac_003_17_capability_is_checked_again_on_every_call() {
        let native = PackNative::new(&[Lang::En]);
        let (svc, models) = pack_service(Platform::Windows, &native, None);
        assert_eq!(svc.unreadable_source(Some(Lang::Ja)), Some(Lang::Ja));
        // The user installs the Japanese pack: readable at once, no restart.
        native
            .langs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Lang::Ja);
        assert_eq!(svc.unreadable_source(Some(Lang::Ja)), None);
        // Pack removed again, then a PaddleOCR model is downloaded instead.
        native
            .langs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|l| *l != Lang::Ja);
        assert_eq!(svc.unreadable_source(Some(Lang::Ja)), Some(Lang::Ja));
        models.set(Some("/m/ocr-a"));
        assert_eq!(svc.unreadable_source(Some(Lang::Ja)), None);
    }

    #[test]
    fn ac_003_18_macos_never_unreadable_for_any_source() {
        let native = PackNative::new(&[Lang::En]);
        let (svc, _) = pack_service(Platform::MacOs, &native, None);
        for source in [None, Some(Lang::Vi), Some(Lang::En), Some(Lang::Ja)] {
            assert_eq!(svc.unreadable_source(source), None, "{source:?}");
        }
        assert!(
            svc.capability_warning(Some(Lang::Vi)).is_some(),
            "warning kept"
        );
    }
}
