//! App UI language on the Rust side (SPEC-030).
//!
//! The string sets are the same JSON files the frontend bundles
//! (`client/src/lib/i18n/locales/{vi,en,ja}.json`). Rust only uses the keys it
//! has to show itself: the tray menu (`tray.*`), system notifications
//! (`notify.*`), window titles (`window.*`) and the `error.*` / `toast.*` keys
//! its tests check against the codes it sends.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

pub mod error;

pub use error::{AppError, ErrorCode};

static VI: &str = include_str!("../../../src/lib/i18n/locales/vi.json");
static EN: &str = include_str!("../../../src/lib/i18n/locales/en.json");
static JA: &str = include_str!("../../../src/lib/i18n/locales/ja.json");

/// `appearance.ui_language`: the language of the app's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLang {
    #[default]
    Vi,
    En,
    Ja,
}

impl UiLang {
    pub const ALL: [UiLang; 3] = [UiLang::Vi, UiLang::En, UiLang::Ja];

    pub const fn code(self) -> &'static str {
        match self {
            UiLang::Vi => "vi",
            UiLang::En => "en",
            UiLang::Ja => "ja",
        }
    }
}

/// OS locale → UI language (SPEC-030 Q1): `vi*` → Vi, `ja*` → Ja, everything
/// else (including `zh`, `ko`, empty and unreadable) → En. Only the primary
/// language subtag counts; case is ignored; `_` and `.encoding` are accepted.
pub fn ui_language_from_os_locale(locale: Option<&str>) -> UiLang {
    let primary = locale
        .unwrap_or("")
        .split(['-', '_', '.', '@'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match primary.as_str() {
        "vi" => UiLang::Vi,
        "ja" => UiLang::Ja,
        _ => UiLang::En,
    }
}

/// UI language for the locale the OS reports right now.
pub fn ui_language_from_os() -> UiLang {
    ui_language_from_os_locale(sys_locale::get_locale().as_deref())
}

/// Letters that only Vietnamese uses (SPEC-030 AC-030-28). Shared by the scan tests
/// here and the language check of SPEC-041.
pub const VIETNAMESE_ONLY_CHARS: &str = "ăâđêôơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹĂÂĐÊÔƠƯẠẢẤẦẨẪẬẮẰẲẴẶẸẺẼẾỀỂỄỆỈỊỌỎỐỒỔỖỘỚỜỞỠỢỤỦỨỪỬỮỰỲỴỶỸ";

/// True when `text` has a letter only Vietnamese uses.
pub fn has_vietnamese_chars(text: &str) -> bool {
    text.chars().any(|c| VIETNAMESE_ONLY_CHARS.contains(c))
}

type Bundle = HashMap<String, String>;

fn parse(json: &str) -> Bundle {
    let raw: HashMap<String, serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
    raw.into_iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
        .collect()
}

fn bundles() -> &'static [Bundle; 3] {
    static B: OnceLock<[Bundle; 3]> = OnceLock::new();
    B.get_or_init(|| [parse(VI), parse(EN), parse(JA)])
}

fn bundle(lang: UiLang) -> &'static Bundle {
    &bundles()[match lang {
        UiLang::Vi => 0,
        UiLang::En => 1,
        UiLang::Ja => 2,
    }]
}

/// All keys of one string set (tests).
pub fn keys(lang: UiLang) -> impl Iterator<Item = &'static String> {
    bundle(lang).keys()
}

/// Raw value of `key` in `lang`, without fallback.
pub fn raw(lang: UiLang, key: &str) -> Option<&'static str> {
    bundle(lang).get(key).map(String::as_str)
}

fn interpolate(text: &str, params: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (name, value) in params {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// Text for `key` in `lang` with `{name}` placeholders filled in. A key missing
/// from `lang` falls back to `en`, then `vi`, then the key itself.
pub fn tr(lang: UiLang, key: &str, params: &[(&str, &str)]) -> String {
    let text = raw(lang, key)
        .or_else(|| raw(UiLang::En, key))
        .or_else(|| raw(UiLang::Vi, key))
        .unwrap_or(key);
    interpolate(text, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_030_54_rust_still_embeds_all_three_string_sets() {
        assert_eq!(tr(UiLang::Vi, "lang.auto", &[]), "Tự nhận diện");
        assert_eq!(tr(UiLang::En, "lang.auto", &[]), "Auto-detect");
        assert_eq!(tr(UiLang::Ja, "lang.auto", &[]), "自動検出");
    }

    #[test]
    fn ac_030_56_ocr_only_keys_exist_in_all_three_sets_and_old_ones_are_gone() {
        for lang in UiLang::ALL {
            for key in [
                "tray.ocr_only",
                "tray.status.ocr_only",
                "toast.ocr_only_copy",
            ] {
                assert_ne!(tr(lang, key, &[]), key, "{key} missing for {lang:?}");
            }
            for key in [
                concat!("tray.", "oo"),
                concat!("tray.status.", "oo"),
                concat!("toast.", "oo", "_copy"),
            ] {
                assert_eq!(tr(lang, key, &[]), key, "{key} should be gone");
            }
        }
    }

    #[test]
    fn ac_030_01_os_locale_maps_to_ui_language() {
        let cases: [(Option<&str>, UiLang); 11] = [
            (Some("vi-VN"), UiLang::Vi),
            (Some("vi"), UiLang::Vi),
            (Some("ja-JP"), UiLang::Ja),
            (Some("ja_JP.UTF-8"), UiLang::Ja),
            (Some("en-US"), UiLang::En),
            (Some("en-GB"), UiLang::En),
            (Some("fr-FR"), UiLang::En),
            (Some("zh-Hans-CN"), UiLang::En),
            (Some("ko-KR"), UiLang::En),
            (Some(""), UiLang::En),
            (None, UiLang::En),
        ];
        for (input, want) in cases {
            assert_eq!(ui_language_from_os_locale(input), want, "{input:?}");
        }
        assert_eq!(ui_language_from_os_locale(Some("VI_vn")), UiLang::Vi);
    }

    /// AC-030-33: nothing that talks to the server can know the UI language, so a request is the
    /// same byte for byte whatever it is. The modules that build requests never read it.
    #[test]
    fn ac_030_33_no_network_module_reads_the_ui_language() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        for dir in ["update", "content", "net", "models"] {
            let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
                continue;
            };
            files.extend(entries.flatten().map(|e| e.path()));
        }
        files.push(root.join("update_commands.rs"));
        files.push(root.join("content_commands.rs"));
        let mut checked = 0;
        for f in files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "rs"))
        {
            let text = std::fs::read_to_string(f).expect("read");
            let lower = text.to_ascii_lowercase();
            for banned in [
                "ui_language",
                "uilang",
                "accept-language",
                "accept_language",
            ] {
                assert!(!lower.contains(banned), "{} mentions {banned}", f.display());
            }
            checked += 1;
        }
        assert!(checked >= 10, "the scan found only {checked} files");
    }

    #[test]
    fn ac_030_32_tr_falls_back_to_en_then_vi_then_key() {
        assert_eq!(tr(UiLang::En, "tray.quit", &[]), "Quit FlashTransAI");
        assert_eq!(tr(UiLang::Vi, "no.such.key", &[]), "no.such.key");
        assert_eq!(
            tr(UiLang::En, "tray.model", &[("name", "Qwen")]),
            "Translation model: Qwen"
        );
    }
}
