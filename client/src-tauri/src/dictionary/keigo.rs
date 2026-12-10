//! Honorific notes (SPEC-041 AC-041-15, 16): a small table shipped with the
//! app (`keigo.tsv`), fed to the model next to the tokens so it does not have
//! to guess which words are 尊敬語 / 謙譲語. Draft written by AI, to be
//! reviewed by someone who reads Japanese (SPEC-041 Q10).

use std::collections::HashMap;
use std::sync::OnceLock;

const TABLE: &str = include_str!("keigo.tsv");

/// One row: `base<TAB>kind<TAB>plain<TAB>note`.
pub struct Row {
    pub base: &'static str,
    pub kind: &'static str,
    pub plain: &'static str,
    pub note: &'static str,
}

pub const KINDS: [&str; 4] = ["sonkeigo", "kenjougo", "teineigo", "formal_word"];

/// Rows of `text`; a line that does not have 4 columns is skipped.
pub fn parse(text: &'static str) -> Vec<Row> {
    text.lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            let row = Row {
                base: c.next()?.trim(),
                kind: c.next()?.trim(),
                plain: c.next()?.trim(),
                note: c.next()?.trim(),
            };
            (c.next().is_none() && !row.base.is_empty() && !row.note.is_empty()).then_some(row)
        })
        .collect()
}

fn index() -> &'static HashMap<&'static str, &'static str> {
    static INDEX: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    INDEX.get_or_init(|| parse(TABLE).into_iter().map(|r| (r.base, r.note)).collect())
}

/// The note of a base form, taken as written in the table.
pub fn note(base: &str) -> Option<&'static str> {
    index().get(base).copied()
}

pub fn table() -> &'static str {
    TABLE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_041_16_table_is_valid() {
        let text = table();
        assert!(text.len() <= 50 * 1024, "{} bytes", text.len());
        let rows = parse(text);
        assert_eq!(rows.len(), text.lines().count(), "every line has 4 columns");
        assert!(rows.len() >= 60, "{} rows", rows.len());
        for r in &rows {
            assert!(KINDS.contains(&r.kind), "{} has kind {}", r.base, r.kind);
            assert!(!r.plain.is_empty(), "{}", r.base);
        }
        let mut seen = std::collections::HashSet::new();
        for r in &rows {
            assert!(seen.insert(r.base), "duplicate {}", r.base);
        }
        for must in [
            "本日",
            "致す",
            "申す",
            "参る",
            "おる",
            "伺う",
            "いらっしゃる",
            "おっしゃる",
            "存じる",
            "頂く",
        ] {
            assert!(seen.contains(must), "missing {must}");
        }
    }

    #[test]
    fn ac_041_15_kana_spellings_share_the_note_of_the_kanji_form() {
        // 「報告いたします」 reads いたす; 「報告致します」 reads 致す.
        for (kana, kanji) in [
            ("いたす", "致す"),
            ("まいる", "参る"),
            ("うかがう", "伺う"),
            ("ぞんじる", "存じる"),
            ("もうしあげる", "申し上げる"),
            ("さしあげる", "差し上げる"),
            ("めしあがる", "召し上がる"),
            ("うけたまわる", "承る"),
            ("おそれいる", "恐れ入る"),
            ("ちょうだい", "頂戴"),
            ("ただいま", "只今"),
            ("まこと", "誠"),
            ("なにとぞ", "何卒"),
        ] {
            assert!(note(kana).is_some(), "{kana}");
            assert_eq!(note(kana), note(kanji), "{kana}");
        }
        assert!(note("本日").is_some(), "本日 keeps its note");
    }

    #[test]
    fn ac_041_15_note_is_the_table_text() {
        assert_eq!(
            note("致す"),
            Some("humble-polite (丁重語 / 謙譲語II) form of する")
        );
        assert_eq!(note("本日"), Some("formal word for 今日"));
        assert_eq!(note("勉強"), None);
        // Real UniDic: 誠に → 誠 + に, ご存じ → ご + 存じ (存ずる), よろしく is its own lemma.
        assert!(note("誠").is_some() && note("誠に").is_none());
        assert!(note("存ずる").unwrap().contains("ご存じ"));
        assert!(note("ぞんずる").unwrap().contains("ご存じ"));
        assert!(note("よろしく").is_some());
        assert!(note("くださる").unwrap().contains("〜てください"));
        for gone in ["お目にかかる", "であります", "お越し"] {
            assert_eq!(note(gone), None, "{gone} is multi-token");
        }
    }
}
