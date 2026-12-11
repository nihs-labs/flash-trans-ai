//! Engine selection (SPEC-003 AC-003-01..03).
//!
//! - macOS / Windows: the OS OCR engine by default.
//! - Linux: PaddleOCR with the active OCR model from the model store.
//! - Windows without the OCR language pack for the source language: guide the user to
//!   install it and fall back to PaddleOCR when it can read that language (ja / en).
//! - Source `vi` / `auto` with an engine that cannot read Vietnamese: warn (ja / en are
//!   never blocked).

use super::OcrEngine;
use crate::i18n::{AppError, ErrorCode};
use crate::lang::Lang;

/// Languages the PaddleOCR models in the catalog can read (no Vietnamese diacritics).
pub const PADDLE_LANGS: [Lang; 2] = [Lang::Ja, Lang::En];

/// Windows Settings page where OCR language packs are installed.
pub const WINDOWS_LANGUAGE_SETTINGS_URI: &str = "ms-settings:regionlanguage";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineChoice {
    /// The OS OCR engine (Vision / Windows.Media.Ocr).
    Native,
    /// PaddleOCR with the active OCR model.
    Paddle,
    /// Nothing can run (Linux without an OCR model).
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub engine: EngineChoice,
    /// Warnings (code + parameters, the UI words them) when the choice cannot
    /// read the source language.
    pub warning: Option<Vec<AppError>>,
    /// Whether the chosen engine can read the fixed source language (always `true`
    /// for `auto`). Used on Windows to refuse starting (AC-003-12).
    pub reads_source: bool,
}

/// The fixed source language the chosen engine cannot read, only on Windows
/// (AC-003-12 / 13 / 15 / 16 / 18). `None` for `auto`, Linux and macOS.
pub fn unreadable_source(
    platform: Platform,
    selection: &Selection,
    source: Option<Lang>,
) -> Option<Lang> {
    match source {
        Some(l) if platform == Platform::Windows && !selection.reads_source => Some(l),
        _ => None,
    }
}

/// `vi,en` — language codes, which the UI turns into names in its language.
fn lang_codes(langs: &[Lang]) -> String {
    langs.iter().map(|l| l.code()).collect::<Vec<_>>().join(",")
}

/// Warning guiding the user to install Windows OCR language packs (AC-003-03).
pub fn windows_language_pack_warning(missing: &[Lang], paddle_fallback: bool) -> AppError {
    let code = if paddle_fallback {
        ErrorCode::OcrWindowsPackFallback
    } else {
        ErrorCode::OcrWindowsPack
    };
    AppError::new(code)
        .param("langs", lang_codes(missing))
        .param("uri", WINDOWS_LANGUAGE_SETTINGS_URI)
}

/// Chooses the engine for `source` (`None` = auto).
///
/// `native` is the OS engine (absent on Linux); `paddle_installed` tells whether an
/// active OCR model exists in the model store.
pub fn select_engine(
    platform: Platform,
    native: Option<&dyn OcrEngine>,
    paddle_installed: bool,
    source: Option<Lang>,
) -> Selection {
    let wanted: Vec<Lang> = match source {
        Some(l) => vec![l],
        None => Lang::ALL.to_vec(),
    };
    match native {
        Some(engine) => {
            let missing: Vec<Lang> = wanted
                .iter()
                .copied()
                .filter(|&l| !engine.supports(l))
                .collect();
            if missing.is_empty() {
                return Selection {
                    engine: EngineChoice::Native,
                    warning: None,
                    reads_source: true,
                };
            }
            let paddle_fallback =
                paddle_installed && source.is_some_and(|l| PADDLE_LANGS.contains(&l));
            let warning = if platform == Platform::Windows {
                windows_language_pack_warning(&missing, paddle_fallback)
            } else if missing.contains(&Lang::Vi) {
                AppError::new(ErrorCode::OcrNoVietnamese)
            } else {
                AppError::new(ErrorCode::OcrLanguagesMissing).param("langs", lang_codes(&missing))
            };
            Selection {
                engine: if paddle_fallback {
                    EngineChoice::Paddle
                } else {
                    EngineChoice::Native
                },
                warning: Some(vec![warning]),
                reads_source: source.is_none() || paddle_fallback,
            }
        }
        None => {
            let mut parts: Vec<AppError> = Vec::new();
            if !paddle_installed {
                parts.push(AppError::new(ErrorCode::OcrNoModel));
            }
            if wanted.contains(&Lang::Vi) {
                parts.push(AppError::new(ErrorCode::OcrNoVietnamese));
            }
            Selection {
                engine: if paddle_installed {
                    EngineChoice::Paddle
                } else {
                    EngineChoice::None
                },
                warning: (!parts.is_empty()).then_some(parts),
                reads_source: source.is_none_or(|l| paddle_installed && PADDLE_LANGS.contains(&l)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Result;
    use crate::ocr::{Frame, TextBlock};

    fn codes(sel: &Selection) -> Vec<ErrorCode> {
        sel.warning.iter().flatten().map(|w| w.code).collect()
    }

    /// OS engine fake with a fixed set of installed languages.
    struct FakeNative(Vec<Lang>);
    impl OcrEngine for FakeNative {
        fn name(&self) -> &str {
            "fake-native"
        }
        fn recognize(&self, _f: &Frame, _h: Option<Lang>) -> Result<Vec<TextBlock>> {
            Ok(vec![])
        }
        fn supports(&self, lang: Lang) -> bool {
            self.0.contains(&lang)
        }
    }

    fn all() -> FakeNative {
        FakeNative(Lang::ALL.to_vec())
    }

    #[test]
    fn ac_003_01_macos_and_windows_default_to_os_ocr_for_every_source() {
        let native = all();
        for platform in [Platform::MacOs, Platform::Windows] {
            for source in [None, Some(Lang::Vi), Some(Lang::En), Some(Lang::Ja)] {
                // Even with a PaddleOCR model installed, the OS engine wins.
                let sel = select_engine(platform, Some(&native), true, source);
                assert_eq!(sel.engine, EngineChoice::Native, "{platform:?} {source:?}");
                assert_eq!(sel.warning, None);
            }
        }
    }

    #[test]
    fn ac_003_01_linux_defaults_to_paddle_with_active_model() {
        for source in [Some(Lang::En), Some(Lang::Ja)] {
            let sel = select_engine(Platform::Linux, None, true, source);
            assert_eq!(sel.engine, EngineChoice::Paddle);
            assert_eq!(sel.warning, None);
        }
        let sel = select_engine(Platform::Linux, None, false, Some(Lang::Ja));
        assert_eq!(sel.engine, EngineChoice::None);
        assert_eq!(codes(&sel), [ErrorCode::OcrNoModel]);
    }

    #[test]
    fn ac_003_01_current_platform_matches_build_target() {
        let p = Platform::current();
        if cfg!(target_os = "macos") {
            assert_eq!(p, Platform::MacOs);
        } else if cfg!(windows) {
            assert_eq!(p, Platform::Windows);
        } else {
            assert_eq!(p, Platform::Linux);
        }
    }

    #[test]
    fn ac_003_02_warns_vietnamese_unsupported_on_paddle_for_vi_and_auto() {
        for source in [Some(Lang::Vi), None] {
            let sel = select_engine(Platform::Linux, None, true, source);
            assert_eq!(sel.engine, EngineChoice::Paddle, "not blocked");
            assert_eq!(codes(&sel), [ErrorCode::OcrNoVietnamese]);
        }
    }

    #[test]
    fn ac_003_02_no_warning_for_japanese_or_english() {
        for source in [Some(Lang::Ja), Some(Lang::En)] {
            let sel = select_engine(Platform::Linux, None, true, source);
            assert_eq!(sel.warning, None);
        }
    }

    #[test]
    fn ac_003_02_os_engine_without_vietnamese_warns() {
        let native = FakeNative(vec![Lang::En, Lang::Ja]);
        let sel = select_engine(Platform::MacOs, Some(&native), true, Some(Lang::Vi));
        assert_eq!(sel.engine, EngineChoice::Native);
        assert_eq!(codes(&sel), [ErrorCode::OcrNoVietnamese]);
    }

    #[test]
    fn ac_003_03_windows_missing_pack_guides_install_and_falls_back_to_paddle() {
        let native = FakeNative(vec![Lang::En, Lang::Vi]);
        let sel = select_engine(Platform::Windows, Some(&native), true, Some(Lang::Ja));
        assert_eq!(sel.engine, EngineChoice::Paddle);
        let w = sel.warning.unwrap_or_default();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].code, ErrorCode::OcrWindowsPackFallback);
        assert_eq!(w[0].params["langs"], "ja");
        assert_eq!(w[0].params["uri"], WINDOWS_LANGUAGE_SETTINGS_URI);
    }

    #[test]
    fn ac_003_03_windows_missing_pack_without_paddle_model_keeps_os_engine() {
        let native = FakeNative(vec![Lang::En]);
        let sel = select_engine(Platform::Windows, Some(&native), false, Some(Lang::Ja));
        assert_eq!(sel.engine, EngineChoice::Native);
        let w = sel.warning.unwrap_or_default();
        assert_eq!(w[0].code, ErrorCode::OcrWindowsPack);
        assert_eq!(w[0].params["uri"], WINDOWS_LANGUAGE_SETTINGS_URI);
    }

    #[test]
    fn ac_003_03_windows_missing_vietnamese_pack_cannot_fall_back_to_paddle() {
        let native = FakeNative(vec![Lang::En, Lang::Ja]);
        let sel = select_engine(Platform::Windows, Some(&native), true, Some(Lang::Vi));
        assert_eq!(sel.engine, EngineChoice::Native);
        let w = sel.warning.unwrap_or_default();
        assert_eq!(w[0].params["langs"], "vi");
        assert_eq!(w[0].params["uri"], WINDOWS_LANGUAGE_SETTINGS_URI);
    }

    #[test]
    fn ac_003_12_windows_missing_ja_or_en_pack_without_paddle_is_unreadable() {
        for lang in [Lang::Ja, Lang::En] {
            let others: Vec<Lang> = Lang::ALL.iter().copied().filter(|l| *l != lang).collect();
            let native = FakeNative(others);
            let sel = select_engine(Platform::Windows, Some(&native), false, Some(lang));
            assert!(!sel.reads_source);
            assert_eq!(
                unreadable_source(Platform::Windows, &sel, Some(lang)),
                Some(lang)
            );
        }
    }

    #[test]
    fn ac_003_13_windows_missing_vi_pack_is_unreadable_even_with_paddle() {
        let native = FakeNative(vec![Lang::En, Lang::Ja]);
        for paddle in [false, true] {
            let sel = select_engine(Platform::Windows, Some(&native), paddle, Some(Lang::Vi));
            assert_eq!(
                unreadable_source(Platform::Windows, &sel, Some(Lang::Vi)),
                Some(Lang::Vi)
            );
        }
    }

    #[test]
    fn ac_003_14_windows_paddle_fallback_reads_ja_and_en() {
        let native = FakeNative(vec![Lang::Vi]);
        for lang in [Lang::Ja, Lang::En] {
            let sel = select_engine(Platform::Windows, Some(&native), true, Some(lang));
            assert!(sel.reads_source);
            assert_eq!(unreadable_source(Platform::Windows, &sel, Some(lang)), None);
        }
    }

    #[test]
    fn ac_003_15_linux_vi_is_never_refused_only_warned() {
        let sel = select_engine(Platform::Linux, None, true, Some(Lang::Vi));
        assert!(!sel.reads_source);
        assert_eq!(
            unreadable_source(Platform::Linux, &sel, Some(Lang::Vi)),
            None
        );
        assert_eq!(codes(&sel), [ErrorCode::OcrNoVietnamese]);
    }

    #[test]
    fn ac_003_16_auto_source_is_never_unreadable() {
        let native = FakeNative(vec![]);
        let sel = select_engine(Platform::Windows, Some(&native), false, None);
        assert!(sel.reads_source);
        assert_eq!(unreadable_source(Platform::Windows, &sel, None), None);
        assert!(codes(&sel).contains(&ErrorCode::OcrWindowsPack));
    }

    #[test]
    fn ac_003_18_macos_never_unreadable_and_vi_keeps_warning() {
        let native = FakeNative(vec![Lang::En, Lang::Ja]);
        let sel = select_engine(Platform::MacOs, Some(&native), false, Some(Lang::Vi));
        assert_eq!(
            unreadable_source(Platform::MacOs, &sel, Some(Lang::Vi)),
            None
        );
        assert_eq!(codes(&sel), [ErrorCode::OcrNoVietnamese]);
    }
}
