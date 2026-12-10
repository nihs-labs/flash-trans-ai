//! Sino-Vietnamese reading of a word (AC-014-15): per kanji, the pack's
//! override table first (longest matching word wins), kana skipped.

use flashtrans_jptext::is_kanji;

/// `overrides(word)` returns the reviewed reading of a whole word (or of a
/// single kanji); `kanji(c)` the Unihan-derived reading of one character.
pub fn word(
    text: &str,
    overrides: impl Fn(&str) -> Option<String>,
    kanji: impl Fn(char) -> Option<String>,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_kanji(chars[i]) {
            i += 1;
            continue;
        }
        // Longest run of kanji starting here that has an override.
        let mut end = i;
        while end < chars.len() && is_kanji(chars[end]) {
            end += 1;
        }
        let mut matched = false;
        for j in (i + 1..=end).rev() {
            let w: String = chars[i..j].iter().collect();
            if let Some(hv) = overrides(&w) {
                out.extend(hv.split_whitespace().map(str::to_string));
                i = j;
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        if let Some(hv) = kanji(chars[i]).filter(|s| !s.is_empty()) {
            out.push(hv);
        }
        i += 1;
    }
    out.join(" ").to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn hv(text: &str, ov: &[(&str, &str)], k: &[(char, &str)]) -> String {
        let ov: HashMap<String, String> = ov
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let k: HashMap<char, String> = k.iter().map(|(a, b)| (*a, b.to_string())).collect();
        word(text, |w| ov.get(w).cloned(), |c| k.get(&c).cloned())
    }

    #[test]
    fn ac_014_15_hanviet_per_kanji_overrides_first_kana_skipped() {
        let k = [
            ('食', "thực"),
            ('勉', "miễn"),
            ('強', "càng"),
            ('日', "nhật"),
            ('本', "bản"),
            ('語', "ngữ"),
        ];
        // Kana skipped: 食べる → THỰC.
        assert_eq!(hv("食べる", &[], &k), "THỰC");
        // Per kanji, upper case.
        assert_eq!(hv("日本語", &[], &k), "NHẬT BẢN NGỮ");
        // A single-kanji override replaces the Unihan reading…
        assert_eq!(hv("勉強", &[("強", "cường")], &k), "MIỄN CƯỜNG");
        // …and a whole-word override wins over per-kanji readings.
        assert_eq!(
            hv("勉強", &[("勉強", "miễn cưỡng"), ("強", "cường")], &k),
            "MIỄN CƯỠNG"
        );
        // Longest override inside a longer word, rest per kanji.
        assert_eq!(hv("日本語", &[("日本", "nhật bổn")], &k), "NHẬT BỔN NGỮ");
        // Unknown kanji contributes nothing; pure kana gives nothing.
        assert_eq!(hv("する", &[], &k), "");
    }
}
