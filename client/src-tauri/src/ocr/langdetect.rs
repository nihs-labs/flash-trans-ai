//! Source language detection for `translate.source = auto` (SPEC-003 AC-003-07).

use unicode_normalization::UnicodeNormalization;

use crate::lang::Lang;

fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

fn is_kanji(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

/// Letters that only Vietnamese uses among vi/en/ja (ă â ê ô ơ ư đ) (after NFD decomposition the base
/// letter is plain Latin, so these are checked on the precomposed form).
fn is_vi_letter(c: char) -> bool {
    matches!(
        c,
        'ă' | 'Ă' | 'â' | 'Â' | 'ê' | 'Ê' | 'ô' | 'Ô' | 'ơ' | 'Ơ' | 'ư' | 'Ư' | 'đ' | 'Đ'
    )
}

/// Vietnamese tone marks as combining characters: grave, acute, tilde, hook above, dot below.
fn is_vi_tone_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}' | '\u{0301}' | '\u{0303}' | '\u{0309}' | '\u{0323}'
    )
}

/// Detects the language of OCR text:
/// kana → `ja`; Vietnamese-specific letters (ă â ê ô ơ ư đ) or tone marks → `vi`;
/// other Latin letters → `en`; only kanji (no kana) → `ja`; nothing recognizable → `None`.
pub fn detect_lang(text: &str) -> Option<Lang> {
    let mut kana = false;
    let mut kanji = false;
    let mut vi = false;
    let mut latin = false;
    for c in text.nfc() {
        if is_kana(c) {
            kana = true;
        } else if is_kanji(c) {
            kanji = true;
        } else if is_vi_letter(c) {
            vi = true;
        } else if c.is_alphabetic() && !c.is_ascii() {
            // Precomposed letter: look at its decomposition for tone marks.
            if std::iter::once(c).nfd().any(is_vi_tone_mark) {
                vi = true;
            }
            latin = true;
        } else if is_vi_tone_mark(c) {
            vi = true;
        } else if c.is_ascii_alphabetic() {
            latin = true;
        }
    }
    if kana {
        Some(Lang::Ja)
    } else if vi {
        Some(Lang::Vi)
    } else if latin {
        Some(Lang::En)
    } else if kanji {
        Some(Lang::Ja)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_003_07_text_with_kana_is_japanese() {
        assert_eq!(detect_lang("今日はいい天気ですね"), Some(Lang::Ja));
        assert_eq!(detect_lang("カタカナ OK"), Some(Lang::Ja));
    }

    #[test]
    fn ac_003_07_vietnamese_letters_or_tone_marks_are_vietnamese() {
        assert_eq!(detect_lang("Tôi chưa bao giờ nghĩ"), Some(Lang::Vi));
        assert_eq!(detect_lang("đi"), Some(Lang::Vi));
        assert_eq!(detect_lang("ăn"), Some(Lang::Vi));
        assert_eq!(detect_lang("Về nhà"), Some(Lang::Vi));
        // NFD input (combining dot below) is detected too.
        assert_eq!(detect_lang("Vie\u{0323}t"), Some(Lang::Vi));
    }

    #[test]
    fn ac_003_07_circumflex_vowels_are_vietnamese() {
        // â ê ô are used only by Vietnamese among vi / en / ja (SPEC-036 review).
        assert_eq!(detect_lang("Tôi"), Some(Lang::Vi));
        assert_eq!(detect_lang("Quê"), Some(Lang::Vi));
        assert_eq!(detect_lang("Â"), Some(Lang::Vi));
        assert_eq!(detect_lang("To\u{0302}i"), Some(Lang::Vi)); // NFD
    }

    #[test]
    fn ac_003_07_plain_latin_is_english() {
        assert_eq!(detect_lang("Press A to continue."), Some(Lang::En));
    }

    #[test]
    fn ac_003_07_kanji_only_without_kana_is_japanese() {
        assert_eq!(detect_lang("東京都庁"), Some(Lang::Ja));
    }

    /// SPEC-036 Q12: the edge cases tracked in `tests/eval/langdetect/edge-cases.json`
    /// keep the `detected` result written there (the rule itself did not change).
    #[test]
    fn ac_036_11_edge_case_list_matches_detect_lang() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("tests/eval/langdetect/edge-cases.json");
        let file: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in file["cases"].as_array().unwrap() {
            let want = case["detected"]
                .as_str()
                .map(|s| s.parse::<Lang>().unwrap());
            let text = case["text"].as_str().unwrap();
            assert_eq!(detect_lang(text), want, "{text}");
        }
        let mixed: Vec<Option<Lang>> = file["mixed_blocks"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| detect_lang(t.as_str().unwrap()))
            .collect();
        assert_eq!(mixed, vec![Some(Lang::Ja), Some(Lang::Vi), Some(Lang::En)]);
    }

    #[test]
    fn ac_003_07_no_letters_detects_nothing() {
        assert_eq!(detect_lang("123 !?"), None);
        assert_eq!(detect_lang(""), None);
    }
}
