//! Sentence analysis (AC-014-16): Lindera + UniDic tokens, merged into
//! learner-friendly words (日本+語 → 日本語 when JMdict knows it; verb +
//! auxiliaries → い+ます = います), with reading, furigana, base form,
//! part of speech and Sino-Vietnamese reading.

use std::borrow::Cow;
use std::path::Path;

use flashtrans_jptext::{has_kanji, is_kana, is_kanji, kana_to_romaji, to_hiragana};
use lindera::dictionary::load_fs_dictionary;
use lindera::mode::Mode;
use lindera::segmenter::Segmenter;
use serde::Serialize;

use super::DictError;

/// AC-014-21: only the first 2000 characters are analysed.
pub const MAX_CHARS: usize = 2000;
/// Longest noun compound merged from UniDic short units.
const MAX_MERGE: usize = 4;

/// What the analyser needs from the dictionary data.
pub trait Lexicon {
    /// Is `text` a JMdict headword (kanji form)?
    fn is_word(&self, text: &str) -> bool;
    /// JMdict readings of a kanji form, most common first.
    fn readings_of(&self, text: &str) -> Vec<String>;
    /// Best JMdict entry for a base form (+ its reading when known).
    fn lookup(&self, base: &str, reading: Option<&str>) -> Option<(i64, String)>;
    /// Sino-Vietnamese reading (upper case) of a word.
    fn hanviet(&self, text: &str) -> String;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Seg {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ruby: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PosClass {
    Noun,
    Verb,
    Adj,
    Adv,
    Particle,
    Aux,
    Symbol,
    Other,
}

impl PosClass {
    /// Fixed English name sent to the model (SPEC-041 AC-041-14), whatever
    /// language the interface speaks.
    pub fn english(self) -> &'static str {
        match self {
            PosClass::Noun => "noun",
            PosClass::Verb => "verb",
            PosClass::Adj => "adjective",
            PosClass::Adv => "adverb",
            PosClass::Particle => "particle",
            PosClass::Aux => "auxiliary verb",
            PosClass::Symbol => "symbol",
            PosClass::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Token {
    pub surface: String,
    /// Character offset in the analysed text.
    pub start: usize,
    /// Hiragana reading of the surface ("" for symbols).
    pub reading: String,
    pub furigana: Vec<Seg>,
    pub base: String,
    pub pos: PosClass,
    pub pos_label: String,
    pub hanviet: String,
    pub romaji: String,
    pub entry_id: Option<i64>,
    /// English meaning from JMdict (filled by the caller).
    pub gloss: Option<String>,
    /// `"vi"` | `"en"`: language of `gloss` (SPEC-042 AC-042-35).
    pub gloss_lang: Option<&'static str>,
    /// `"wiktionary"` | `"ai"` | `"mt"` | `"jmdict"`.
    pub gloss_src: Option<&'static str>,
}

/// One UniDic token (unidic-mecab 2.1.2 columns).
#[derive(Debug, Clone)]
struct Raw {
    surface: String,
    pos1: String,
    pos2: String,
    /// Lemma reading (katakana), may be empty for symbols.
    lform: String,
    /// UniDic lemma (語彙素), e.g. 居る for い, 為る for し.
    lemma: String,
    orth_base: String,
}

pub struct Analyzer {
    seg: Segmenter,
}

impl Analyzer {
    pub fn load(dir: &Path) -> Result<Self, DictError> {
        let dict = load_fs_dictionary(dir).map_err(|e| DictError::Pack(format!("UniDic: {e}")))?;
        Ok(Self {
            seg: Segmenter::new(Mode::Normal, dict, None),
        })
    }

    fn raw(&self, text: &str) -> Vec<(usize, Raw)> {
        let Ok(tokens) = self.seg.segment(Cow::Borrowed(text)) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(tokens.len());
        for mut t in tokens {
            let start = text[..t.byte_start].chars().count();
            let surface = t.surface.to_string();
            let d = t.details();
            let get = |i: usize| {
                d.get(i)
                    .copied()
                    .filter(|s| *s != "*")
                    .unwrap_or("")
                    .to_string()
            };
            let mut raw = Raw {
                surface: surface.clone(),
                pos1: get(0),
                pos2: get(1),
                lform: get(6),
                lemma: get(7).split('-').next().unwrap_or("").to_string(),
                orth_base: get(10),
            };
            if raw.orth_base.is_empty() {
                raw.orth_base = surface;
            }
            out.push((start, raw));
        }
        out
    }

    /// Tokenises `text` (callers cap it at [`MAX_CHARS`]).
    pub fn analyze(&self, text: &str, lex: &dyn Lexicon) -> Vec<Token> {
        let raw = self.raw(text);
        let mut out = Vec::new();
        let mut i = 0;
        while i < raw.len() {
            let (start, head) = &raw[i];
            // Whitespace is not a word.
            if head.surface.trim().is_empty() {
                i += 1;
                continue;
            }
            let mut end = i + 1;
            if matches!(head.pos1.as_str(), "名詞" | "接頭辞") {
                // Longest noun compound JMdict knows.
                for j in (i + 2..=(i + MAX_MERGE).min(raw.len())).rev() {
                    let all_nouns = raw[i..j]
                        .iter()
                        .all(|(_, r)| matches!(r.pos1.as_str(), "名詞" | "接頭辞" | "接尾辞"));
                    let s: String = raw[i..j].iter().map(|(_, r)| r.surface.as_str()).collect();
                    if all_nouns && lex.is_word(&s) {
                        end = j;
                        break;
                    }
                }
            } else if matches!(head.pos1.as_str(), "動詞" | "形容詞") {
                while end < raw.len() && raw[end].1.pos1 == "助動詞" {
                    end += 1;
                }
            }
            let group: Vec<&Raw> = raw[i..end].iter().map(|(_, r)| r).collect();
            out.push(build(*start, &group, lex));
            i = end;
        }
        out
    }
}

fn build(start: usize, group: &[&Raw], lex: &dyn Lexicon) -> Token {
    let head = group[0];
    let surface: String = group.iter().map(|r| r.surface.as_str()).collect();
    let merged_noun = group.len() > 1 && matches!(head.pos1.as_str(), "名詞" | "接頭辞");
    let reading = if merged_noun {
        lex.readings_of(&surface)
            .into_iter()
            .next()
            .unwrap_or_else(|| group.iter().map(|r| raw_reading(r, lex)).collect())
    } else {
        group.iter().map(|r| raw_reading(r, lex)).collect()
    };
    let base = if merged_noun {
        surface.clone()
    } else {
        head.orth_base.clone()
    };
    let (pos, pos_label) = pos_of(head);
    let symbol = pos == PosClass::Symbol;
    let furigana = if has_kanji(&surface) {
        align(&surface, &reading)
    } else {
        vec![Seg {
            text: surface.clone(),
            ruby: None,
        }]
    };
    let base_reading = if base == surface {
        Some(reading.clone())
    } else if !head.lform.is_empty() {
        Some(to_hiragana(&head.lform))
    } else {
        None
    };
    // The UniDic lemma names the right homograph (い → 居る, not 要る).
    let entry_id = if symbol {
        None
    } else if !merged_noun
        && has_kanji(&head.lemma)
        && head.lemma != base
        && lex.is_word(&head.lemma)
    {
        lex.lookup(&head.lemma, base_reading.as_deref())
            .or_else(|| lex.lookup(&base, base_reading.as_deref()))
            .map(|(id, _)| id)
    } else {
        lex.lookup(&base, base_reading.as_deref()).map(|(id, _)| id)
    };
    Token {
        start,
        hanviet: lex.hanviet(&surface),
        romaji: if symbol {
            String::new()
        } else {
            kana_to_romaji(&reading)
        },
        reading: if symbol { String::new() } else { reading },
        surface,
        furigana,
        base,
        pos,
        pos_label: pos_label.to_string(),
        entry_id,
        gloss: None,
        gloss_lang: None,
        gloss_src: None,
    }
}

fn kana_suffix(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.iter().rev().take_while(|c| is_kana(**c)).count();
    chars[chars.len() - n..].iter().collect()
}

/// Hiragana reading of one UniDic token's surface.
fn raw_reading(r: &Raw, lex: &dyn Lexicon) -> String {
    if !has_kanji(&r.surface) {
        return to_hiragana(&r.surface);
    }
    let lemma = to_hiragana(&r.lform);
    if r.surface == r.orth_base {
        let jm = lex.readings_of(&r.surface);
        if jm.contains(&lemma) || (jm.is_empty() && !lemma.is_empty()) {
            return lemma;
        }
        if let Some(first) = jm.into_iter().next() {
            return first;
        }
        return lemma;
    }
    // Inflected: lemma reading minus the base's okurigana, plus the surface's.
    let base_tail = to_hiragana(&kana_suffix(&r.orth_base));
    let surf_tail = to_hiragana(&kana_suffix(&r.surface));
    match lemma.strip_suffix(base_tail.as_str()) {
        Some(stem) if !stem.is_empty() => format!("{stem}{surf_tail}"),
        _ => lemma,
    }
}

/// Splits `surface` into kana / kanji runs and gives each kanji run its part
/// of `reading` (お茶 + おちゃ → お | 茶[ちゃ]). Falls back to one ruby over
/// the whole word when the kana do not line up.
pub fn align(surface: &str, reading: &str) -> Vec<Seg> {
    let mut runs: Vec<(bool, String)> = Vec::new();
    for c in surface.chars() {
        let kana = !is_kanji(c);
        match runs.last_mut() {
            Some((k, s)) if *k == kana => s.push(c),
            _ => runs.push((kana, c.to_string())),
        }
    }
    let r: Vec<char> = to_hiragana(reading).chars().collect();
    fn go(runs: &[(bool, String)], r: &[char], out: &mut Vec<Seg>) -> bool {
        let Some(((kana, text), rest)) = runs.split_first() else {
            return r.is_empty();
        };
        if *kana {
            let h: Vec<char> = to_hiragana(text).chars().collect();
            if r.len() >= h.len() && r[..h.len()] == h[..] {
                out.push(Seg {
                    text: text.clone(),
                    ruby: None,
                });
                if go(rest, &r[h.len()..], out) {
                    return true;
                }
                out.pop();
            }
            return false;
        }
        for n in 1..=r.len() {
            out.push(Seg {
                text: text.clone(),
                ruby: Some(r[..n].iter().collect()),
            });
            if go(rest, &r[n..], out) {
                return true;
            }
            out.pop();
        }
        false
    }
    let mut out = Vec::new();
    if !r.is_empty() && go(&runs, &r, &mut out) {
        return out;
    }
    vec![Seg {
        text: surface.to_string(),
        ruby: (!reading.is_empty()).then(|| to_hiragana(reading)),
    }]
}

fn pos_of(r: &Raw) -> (PosClass, &'static str) {
    match r.pos1.as_str() {
        "名詞" if r.pos2 == "固有名詞" => (PosClass::Noun, "Danh từ riêng"),
        "名詞" if r.pos2 == "数詞" => (PosClass::Noun, "Số từ"),
        "名詞" => (PosClass::Noun, "Danh từ"),
        "代名詞" => (PosClass::Noun, "Đại từ"),
        "動詞" => (PosClass::Verb, "Động từ"),
        "形容詞" => (PosClass::Adj, "Tính từ đuôi い"),
        "形状詞" => (PosClass::Adj, "Tính từ đuôi な"),
        "連体詞" => (PosClass::Adj, "Liên thể từ"),
        "副詞" => (PosClass::Adv, "Phó từ"),
        "助詞" => (PosClass::Particle, "Trợ từ"),
        "助動詞" => (PosClass::Aux, "Trợ động từ"),
        "接続詞" => (PosClass::Other, "Liên từ"),
        "感動詞" => (PosClass::Other, "Thán từ"),
        "接頭辞" => (PosClass::Other, "Tiền tố"),
        "接尾辞" => (PosClass::Other, "Hậu tố"),
        "補助記号" | "記号" | "空白" => (PosClass::Symbol, "Dấu câu"),
        _ => (PosClass::Other, "Khác"),
    }
}

/// Caps text at [`MAX_CHARS`] characters; `true` when it was longer.
pub fn cap(text: &str) -> (String, bool) {
    let n = text.chars().count();
    if n <= MAX_CHARS {
        (text.to_string(), false)
    } else {
        (text.chars().take(MAX_CHARS).collect(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_kana_and_kanji_runs() {
        let seg = |t: &str, r: Option<&str>| Seg {
            text: t.into(),
            ruby: r.map(str::to_string),
        };
        assert_eq!(
            align("勉強", "べんきょう"),
            vec![seg("勉強", Some("べんきょう"))]
        );
        assert_eq!(
            align("食べ", "たべ"),
            vec![seg("食", Some("た")), seg("べ", None)]
        );
        assert_eq!(
            align("取り扱い", "とりあつかい"),
            vec![
                seg("取", Some("と")),
                seg("り", None),
                seg("扱", Some("あつか")),
                seg("い", None)
            ]
        );
        // Kana that do not line up → one ruby over the whole word.
        assert_eq!(align("食べ", "のみ"), vec![seg("食べ", Some("のみ"))]);
    }

    #[test]
    fn cap_keeps_first_2000_chars() {
        let long = "あ".repeat(2500);
        let (t, cut) = cap(&long);
        assert!(cut);
        assert_eq!(t.chars().count(), MAX_CHARS);
        assert_eq!(cap("短い"), ("短い".to_string(), false));
    }
}
