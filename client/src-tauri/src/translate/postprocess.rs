//! Cleans model output (SPEC-004 AC-16).

const PREFIXES: [&str; 8] = [
    "Bản dịch:",
    "Dịch:",
    "Translation:",
    "Translated text:",
    "翻訳:",
    "翻訳：",
    "訳:",
    "Vietnamese:",
];

const QUOTES: [(char, char); 5] = [
    ('"', '"'),
    ('“', '”'),
    ('「', '」'),
    ('『', '』'),
    ('\'', '\''),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    pub suspicious: bool,
}

fn strip_think(s: &str) -> String {
    let mut out = s.to_string();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    // Unterminated thinking (still streaming): drop everything from <think>.
    if let Some(a) = out.find("<think>") {
        out.truncate(a);
    }
    out
}

/// Gemma 4 "thought" channel: `<|channel>thought … <channel|>` (SPEC-026).
fn strip_channel(s: &str) -> String {
    const OPEN: &str = "<|channel>";
    const CLOSE: &str = "<channel|>";
    let mut out = s.to_string();
    while let Some(a) = out.find(OPEN) {
        match out[a..].find(CLOSE) {
            Some(rel) => out.replace_range(a..a + rel + CLOSE.len(), ""),
            // Unterminated (still streaming): drop everything from the opener.
            None => out.truncate(a),
        }
    }
    out
}

/// Removes thinking blocks, "Bản dịch:"-style prefixes, wrapping quotes and a
/// trailing explanation after a blank line. Flags empty / runaway output.
pub fn clean(raw: &str, source: &str) -> Cleaned {
    let mut t = strip_channel(&strip_think(raw)).trim().to_string();
    for p in PREFIXES {
        if let Some(rest) = t.strip_prefix(p) {
            t = rest.trim().to_string();
        }
    }
    // Explanation after a blank line, unless the source itself had paragraphs.
    if !source.contains("\n\n")
        && let Some(i) = t.find("\n\n")
    {
        t.truncate(i);
    }
    let t = t.trim();
    let t = QUOTES
        .iter()
        .find_map(|&(a, b)| {
            let inner = t.strip_prefix(a)?.strip_suffix(b)?;
            (!inner.contains(a) && !inner.contains(b) && !source.starts_with(a)).then_some(inner)
        })
        .unwrap_or(t)
        .trim()
        .to_string();

    let src_len = source.chars().count().max(1);
    // > 4× the source (+20 chars of slack for 1–3 character sources such as
    // "はい" → "Vâng, đúng vậy"), or the model just echoed the source.
    let echoed = !t.is_empty() && t == source.trim() && t.chars().any(|c| !c.is_ascii_digit());
    let suspicious = t.is_empty() || echoed || t.chars().count() > src_len * 4 + 20;
    Cleaned {
        text: t,
        suspicious,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_004_16_strips_prefixes_quotes_explanations_and_thinking() {
        let cases = [
            ("Bản dịch: Hôm nay trời đẹp", "Hôm nay trời đẹp"),
            ("\"Hôm nay trời đẹp\"", "Hôm nay trời đẹp"),
            ("「今日はいい天気」", "今日はいい天気"),
            (
                "Hôm nay trời đẹp\n\nGiải thích: câu này dùng ね để…",
                "Hôm nay trời đẹp",
            ),
            (
                "<think>user wants…</think>\nHôm nay trời đẹp",
                "Hôm nay trời đẹp",
            ),
            ("Translation: “Save”", "Save"),
        ];
        for (raw, want) in cases {
            let c = clean(raw, "今日はいい天気ですね");
            assert_eq!(c.text, want, "{raw:?}");
            assert!(!c.suspicious);
        }
    }

    #[test]
    fn ac_004_16_flags_empty_or_runaway_output() {
        assert!(clean("   ", "保存").suspicious);
        assert!(clean(&"rất dài ".repeat(20), "保存").suspicious);
        assert!(!clean("Lưu", "保存").suspicious);
        assert!(
            clean("今日はいい天気", "今日はいい天気").suspicious,
            "echo of the source"
        );
        assert!(
            !clean("2024", "2024").suspicious,
            "numbers may stay as they are"
        );
    }

    #[test]
    fn ac_004_14_streaming_partial_think_is_hidden() {
        assert_eq!(clean("<think>đang nghĩ", "x").text, "");
    }

    /// Raw outputs of the SPEC-026 families. The strings follow the models'
    /// chat templates (ADR-008); they are NOT yet captured from a real eval run.
    #[test]
    fn ac_026_28_cleans_hy_mt2_and_gemma4_output() {
        let src = "在庫を保存してください";
        let cases = [
            // Hy-MT2 30B-A3B (hy_v3) may emit an empty thinking block.
            ("<think></think>\nHãy lưu tồn kho", "Hãy lưu tồn kho"),
            ("Hãy lưu tồn kho", "Hãy lưu tồn kho"),
            ("Bản dịch: \"Hãy lưu tồn kho\"", "Hãy lưu tồn kho"),
            // Gemma 4 E2B can open the thought channel itself.
            (
                "<|channel>thought\nngười dùng muốn dịch…<channel|>Hãy lưu tồn kho",
                "Hãy lưu tồn kho",
            ),
            (
                "<|channel>thought\n<channel|>Hãy lưu tồn kho",
                "Hãy lưu tồn kho",
            ),
            (
                "Translation: Hãy lưu tồn kho\n\nGhi chú: …",
                "Hãy lưu tồn kho",
            ),
        ];
        for (raw, want) in cases {
            let c = clean(raw, src);
            assert_eq!(c.text, want, "{raw:?}");
            assert!(!c.suspicious, "{raw:?}");
        }
        assert!(clean(src, src).suspicious, "echoed source is flagged");
        assert_eq!(clean("<|channel>thought\nđang nghĩ", src).text, "");
    }
}
