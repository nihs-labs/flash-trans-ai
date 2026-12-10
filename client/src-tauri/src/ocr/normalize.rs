//! Text clean-up after OCR (SPEC-003 AC-003-06).

use unicode_normalization::UnicodeNormalization;

/// True for characters written without spaces in Japanese text: kanji, kana,
/// CJK punctuation and full-width forms.
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F   // CJK symbols & punctuation (、。「」 …)
        | 0x3040..=0x309F // Hiragana
        | 0x30A0..=0x30FF // Katakana
        | 0x31F0..=0x31FF // Katakana phonetic extensions
        | 0x3400..=0x4DBF // CJK Ext A
        | 0x4E00..=0x9FFF // CJK unified ideographs
        | 0xF900..=0xFAFF // CJK compatibility ideographs
        | 0xFF00..=0xFFEF // Half-/full-width forms (！？（）ｱ …)
        | 0x20000..=0x2FA1F)
}

/// Normalizes one piece of OCR text:
/// - Unicode NFC (Vietnamese diacritics become precomposed characters);
/// - every run of whitespace (including line breaks and the ideographic space) becomes one
///   ASCII space, leading/trailing whitespace is removed;
/// - spaces between two CJK characters are removed (Japanese does not use them).
pub fn normalize_text(text: &str) -> String {
    let nfc: String = text.nfc().collect();
    let mut tokens: Vec<char> = Vec::with_capacity(nfc.len());
    let mut pending_space = false;
    for c in nfc.chars() {
        if c.is_whitespace() {
            pending_space = !tokens.is_empty();
            continue;
        }
        if pending_space {
            let prev_cjk = tokens.last().is_some_and(|&p| is_cjk(p));
            if !(prev_cjk && is_cjk(c)) {
                tokens.push(' ');
            }
            pending_space = false;
        }
        tokens.push(c);
    }
    tokens.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_003_06_collapses_and_trims_whitespace() {
        assert_eq!(
            normalize_text("  Hello \t  world \n again  "),
            "Hello world again"
        );
        assert_eq!(normalize_text("   "), "");
    }

    #[test]
    fn ac_003_06_removes_spaces_between_cjk_characters() {
        assert_eq!(
            normalize_text("今日 は いい 天気 です ね 。"),
            "今日はいい天気ですね。"
        );
        assert_eq!(normalize_text("こんにちは　世界"), "こんにちは世界");
        // Space between CJK and Latin is kept.
        assert_eq!(normalize_text("東京 Tower へ"), "東京 Tower へ");
    }

    #[test]
    fn ac_003_06_converts_to_nfc_precomposed_vietnamese() {
        // "Tiếng Việt" written with combining marks (NFD).
        let decomposed = "Tie\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t";
        let out = normalize_text(decomposed);
        assert_eq!(out, "Tiếng Việt");
        assert!(out.chars().all(|c| !('\u{0300}'..='\u{036F}').contains(&c)));
    }
}
