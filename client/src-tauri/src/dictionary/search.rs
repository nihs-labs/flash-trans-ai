//! Search (AC-014-03..07): kanji / kana / romaji (with or without macrons) /
//! Vietnamese with or without diacritics; conjugated forms are traced back
//! to their dictionary form with the analyser.

use flashtrans_jptext::{fold_vi, is_japanese, is_kana, romaji_to_kana, to_hiragana};
use unicode_normalization::UnicodeNormalization;

use super::analyze::PosClass;
use super::pack::{EntryRow, Pack};
use super::user_data::UserData;
use super::{DictError, MeaningLang};

/// The lookup box reads this much; longer text belongs in Phân tích câu.
const MAX_QUERY_CHARS: usize = 64;

/// Candidates ranked before cutting to `limit` in English mode, so an exact
/// whole-gloss match is not lost to the cut.
const MEANING_POOL: usize = 300;

pub struct Found {
    pub rows: Vec<EntryRow>,
    pub kana: Option<String>,
    pub base_form: Option<String>,
    pub multi_word: bool,
    /// Matches in the other meaning language, counted only when nothing matched
    /// (AC-042-32).
    pub other_lang_hits: u32,
}

fn push_unique(out: &mut Vec<EntryRow>, rows: impl IntoIterator<Item = EntryRow>, limit: usize) {
    for r in rows {
        if out.len() >= limit {
            break;
        }
        if !out.iter().any(|o| o.id == r.id) {
            out.push(r);
        }
    }
}

/// Japanese key as stored in the pack: kana-only text in hiragana.
fn jp_key(q: &str) -> String {
    if q.chars().all(|c| is_kana(c) || c == 'ー') {
        to_hiragana(q)
    } else {
        q.to_string()
    }
}

pub fn run(
    p: &Pack,
    user: &UserData,
    query: &str,
    limit: usize,
    lang: MeaningLang,
) -> Result<Found, DictError> {
    // NFKC: full-width romaji / digits → ASCII, half-width kana → full-width.
    let q: String = query.trim().nfkc().take(MAX_QUERY_CHARS).collect();
    let mut found = Found {
        rows: Vec::new(),
        kana: None,
        base_form: None,
        multi_word: false,
        other_lang_hits: 0,
    };
    if q.is_empty() {
        return Ok(found);
    }
    if q.chars().any(is_japanese) {
        let key = jp_key(&q);
        let rows = p.by_key(&key, limit)?;
        let exact = rows.iter().any(|(_, x)| *x);
        if !exact {
            // Conjugated form? 勉強しています → 勉強する, 食べた → 食べる.
            let tokens = p.analyzer.analyze(&q, p);
            let words: Vec<_> = tokens
                .iter()
                .filter(|t| t.pos != PosClass::Symbol)
                .collect();
            found.multi_word = words.len() > 1;
            if let Some(first) = words.first() {
                let suru =
                    first.pos == PosClass::Noun && words.get(1).is_some_and(|t| t.base == "する");
                let base = first.base.clone();
                if base != q && !base.is_empty() {
                    let base_rows = p.by_key(&jp_key(&base), limit)?;
                    if base_rows.iter().any(|(_, x)| *x) {
                        found.base_form = Some(if suru { format!("{base}する") } else { base });
                        push_unique(
                            &mut found.rows,
                            base_rows.into_iter().map(|(r, _)| r),
                            limit,
                        );
                    }
                }
            }
        }
        push_unique(&mut found.rows, rows.into_iter().map(|(r, _)| r), limit);
        if found.rows.is_empty() {
            found.base_form = None;
        }
        return Ok(found);
    }
    // Latin text: romaji and / or Vietnamese. Exact romaji matches first,
    // then Vietnamese meanings, then romaji prefixes, so unaccented
    // Vietnamese ("hoc tap") is not crowded out by kana prefixes.
    // Ranking (AC-042-31): exact reading > meaning matches (whole
    // gloss before partial) > reading prefixes.
    let mut prefix: Vec<EntryRow> = Vec::new();
    let mut exact_reading: Vec<EntryRow> = Vec::new();
    if let Some(kana) = romaji_to_kana(&q) {
        let rows = p.by_key(&kana, limit)?;
        found.kana = Some(kana);
        // The converter drops a trailing consonant ("water" → わて), so such a
        // match is a prefix at best, not an exact reading; "key" → け and
        // "day" → だ lose their "y" the same way.
        let dangling = q
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphabetic() && !"aeioun".contains(c.to_ascii_lowercase()));
        for (r, exact) in rows {
            if exact && !dangling {
                exact_reading.push(r);
            } else {
                prefix.push(r);
            }
        }
    }
    let folded = fold_vi(&q);
    let mut meaning = match lang {
        MeaningLang::Vi => {
            let mut vi = p.by_vi(&folded, limit)?;
            // Meanings the AI wrote earlier count too (AC-014-04).
            for id in user.ai_words_matching(&folded, limit) {
                if !vi.iter().any(|r| r.id == id)
                    && let Some(r) = p.entry_row(id)?
                {
                    vi.push(r);
                }
            }
            vi
        }
        MeaningLang::En => p.by_en(&q, limit.max(MEANING_POOL))?,
    };
    // One query gives the whole-gloss position of every candidate.
    let pos = if lang == MeaningLang::En {
        let ids: Vec<i64> = exact_reading
            .iter()
            .chain(meaning.iter())
            .map(|r| r.id)
            .collect();
        p.whole_gloss_positions(&ids, &q)?
    } else {
        Default::default()
    };
    // Exact readings keep AC-042-31's first place; a whole-gloss match only
    // breaks ties inside the group (stable sort keeps the pack's order).
    exact_reading.sort_by_key(|r| !pos.contains_key(&r.id));
    push_unique(&mut found.rows, exact_reading, limit);
    // Meaning-only: whole-gloss matches before partial ones; common words
    // first, then the sense / position of the gloss, then frequency rank.
    meaning.sort_by_key(|r| match pos.get(&r.id) {
        Some(&(sense, gloss)) => (0u8, sense > 0, !r.common, gloss, r.rank, r.id),
        None => (1u8, false, !r.common, 0, r.rank, r.id),
    });
    push_unique(&mut found.rows, meaning, limit);
    push_unique(&mut found.rows, prefix, limit);
    if found.rows.is_empty() {
        found.other_lang_hits = match lang {
            MeaningLang::Vi => p.count_en(&q),
            MeaningLang::En => {
                p.count_vi(&folded) + user.ai_words_matching(&folded, 100).len() as u32
            }
        };
    }
    found.multi_word = found.rows.is_empty() && q.split_whitespace().count() > 3;
    Ok(found)
}
