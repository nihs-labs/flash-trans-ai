//! Language checks for AI output (SPEC-041 AC-041-22, 23): is an explanation
//! written in the language the learner reads, is a rewritten sentence
//! Japanese. Pure functions over character counts; no model, no network.

use unicode_normalization::UnicodeNormalization;

use crate::i18n::VIETNAMESE_ONLY_CHARS;
use crate::lang::Lang;

/// Hiragana, Katakana (incl. phonetic extensions, half-width).
pub fn is_kana(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

/// Japanese character (J): kana, CJK ideographs, `々〆ー`.
pub fn is_japanese(c: char) -> bool {
    is_kana(c) || matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF) || "々〆ー".contains(c)
}

/// A letter of the Latin script, accented Vietnamese letters included (A).
pub fn is_latin_letter(c: char) -> bool {
    c.is_alphabetic()
        && matches!(c as u32, 0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F | 0x1E00..=0x1EFF)
        && c != '×'
        && c != '÷'
}

/// Letters only Vietnamese uses (V), either case.
pub fn is_vietnamese_only(c: char) -> bool {
    VIETNAMESE_ONLY_CHARS.contains(c)
}

/// Character counts of a text (composed form, so a letter plus its tone mark
/// counts once).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Japanese characters.
    pub j: usize,
    /// Kana.
    pub k: usize,
    /// Latin letters.
    pub a: usize,
    /// Letters only Vietnamese uses.
    pub v: usize,
}

impl Counts {
    pub fn of(text: &str) -> Self {
        let mut n = Self::default();
        for c in text.nfc() {
            if is_japanese(c) {
                n.j += 1;
                if is_kana(c) {
                    n.k += 1;
                }
            } else if is_latin_letter(c) {
                n.a += 1;
            }
            if is_vietnamese_only(c) {
                n.v += 1;
            }
        }
        n
    }

    /// J / (J + A); `None` when the text has neither.
    pub fn j_share(&self) -> Option<f64> {
        let d = self.j + self.a;
        (d > 0).then(|| self.j as f64 / d as f64)
    }
}

/// Is `text` an explanation written in `lang` (AC-041-22)?
/// `vi`: Latin letters, at least one Vietnamese-only letter, V / A >= 0.08 and
/// J / (J + A) <= 0.5; `en`: no Vietnamese-only letter, some Latin letters and
/// J / (J + A) <= 0.5; `ja`: no Vietnamese-only letter and J / (J + A) >= 0.6.
pub fn lang_ok(text: &str, lang: Lang) -> bool {
    let n = Counts::of(text);
    match lang {
        Lang::Vi => {
            n.a >= 1
                && n.v >= 1
                && n.v as f64 / n.a as f64 >= 0.08
                && n.j_share().is_some_and(|s| s <= 0.5)
        }
        Lang::En => n.v == 0 && n.a >= 1 && n.j_share().is_some_and(|s| s <= 0.5),
        Lang::Ja => n.v == 0 && n.j_share().is_some_and(|s| s >= 0.6),
    }
}

/// Is `text` a rewritten Japanese sentence (AC-041-23)? At least one kana, no
/// Vietnamese-only letter, J / (J + A) >= 0.9.
pub fn ja_ok(text: &str) -> bool {
    let n = Counts::of(text);
    n.k >= 1 && n.v == 0 && n.j_share().is_some_and(|s| s >= 0.9)
}

/// Does the text have a Japanese character at all (AC-041-07)?
pub fn has_japanese(text: &str) -> bool {
    text.chars().any(is_japanese)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_041_22_lang_ok_table() {
        let table = [
            ("Đây là dạng khiêm nhường của する", Lang::Vi, true),
            ("This is the humble form", Lang::Vi, false),
            ("Day la dang khiem nhuong", Lang::Vi, false),
            ("This is the humble form of する", Lang::En, true),
            ("Đây là", Lang::En, false),
            ("「致します」は謙譲語です", Lang::Ja, true),
            ("致す is humble", Lang::Ja, false),
            ("", Lang::Vi, false),
            ("", Lang::En, false),
            ("", Lang::Ja, false),
            ("123 !?", Lang::En, false),
        ];
        for (text, lang, want) in table {
            assert_eq!(lang_ok(text, lang), want, "{text:?} as {lang}");
        }
    }

    #[test]
    fn ac_041_22_decomposed_vietnamese_counts_like_composed() {
        let composed = "Đây là dạng khiêm nhường";
        let decomposed: String = composed.nfd().collect();
        assert!(lang_ok(&decomposed, Lang::Vi));
    }

    #[test]
    fn ac_041_23_ja_ok_table() {
        let table = [
            ("今日の進捗を報告します。", true),
            ("I will report today's progress.", false),
            ("本日 progress report", false),
            ("報告", false),
            ("", false),
            ("ありがとうございます", true),
            ("カタカナ", true),
        ];
        for (text, want) in table {
            assert_eq!(ja_ok(text), want, "{text:?}");
        }
    }

    #[test]
    fn ac_041_07_japanese_detection() {
        assert!(has_japanese("本日の進捗"));
        for s in ["hello", "xin chào", "123"] {
            assert!(!has_japanese(s), "{s}");
        }
    }
}
