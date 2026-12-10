//! The installed dictionary pack: read-only SQLite (`dict.sqlite`, FTS5) +
//! Lindera / UniDic (`unidic/`) + license texts (`LICENSES/`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use flashtrans_jptext::to_hiragana;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::Serialize;

use super::DictError;
use super::analyze::{Analyzer, Lexicon};
use super::hanviet;

pub const DB_FILE: &str = "dict.sqlite";
pub const UNIDIC_DIR: &str = "unidic";
pub const LICENSES_DIR: &str = "LICENSES";
/// Pack schema versions this app reads.
const SCHEMA: &str = "1";

#[derive(Debug, Clone, Serialize)]
pub struct PackMeta {
    pub version: String,
    pub built_at: String,
    pub license: String,
    pub content_hash: String,
    pub attribution: String,
    pub jlpt_words_verified: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DataSource {
    pub id: String,
    pub name: String,
    pub author: String,
    pub license: String,
    pub license_file: String,
    pub url: String,
    pub usage: String,
}

/// One row of an entry, straight from the pack.
#[derive(Debug, Clone)]
pub struct EntryRow {
    pub id: i64,
    pub headword: String,
    pub reading: String,
    pub common: bool,
    pub rank: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sense {
    pub pos: Vec<String>,
    pub misc: Vec<String>,
    pub glosses: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViSense {
    pub gloss: String,
    pub pos: String,
    pub url: String,
}

/// Machine-translated Vietnamese of one JMdict meaning (SPEC-042).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MtSense {
    pub ord: i64,
    pub gloss: String,
}

#[derive(Debug, Clone)]
pub struct ExampleRow {
    pub id: i64,
    pub ja: String,
    pub vi: Option<(i64, String)>,
    pub en: Option<(i64, String)>,
}

#[derive(Debug, Clone)]
pub struct KanjiRow {
    pub literal: String,
    pub hanviet: String,
    pub on: Vec<String>,
    pub kun: Vec<String>,
    pub meanings: Vec<String>,
    pub meanings_vi: Vec<String>,
    pub strokes: Option<i64>,
    pub radical: Option<i64>,
    pub grade: Option<i64>,
    pub jlpt: Option<i64>,
}

pub struct Pack {
    pub dir: PathBuf,
    db: Mutex<Connection>,
    pub analyzer: Analyzer,
    pub meta: PackMeta,
    overrides: HashMap<String, String>,
    kanji_hv: HashMap<char, String>,
    /// `mt_senses` / `mt_kanji` exist (packs from before SPEC-042 have neither).
    has_mt: bool,
    /// `en_fts` exists: search by English meaning works (AC-042-34).
    has_en_fts: bool,
}

/// A gloss as compared for whole-gloss matches: lower case, "(…)" notes
/// removed, a leading "to " / "the " / "a " / "an " dropped, trimmed
/// ("to eat" and "eat"; "water (esp. cool or cold)" and "water").
pub(super) fn norm_gloss(g: &str) -> String {
    let mut plain = String::with_capacity(g.len());
    let mut depth = 0u32;
    for c in g.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let lower = plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    for lead in ["to ", "the ", "an ", "a "] {
        if let Some(rest) = lower.strip_prefix(lead) {
            return rest.trim().to_string();
        }
    }
    lower
}

fn json_vec(s: String) -> Vec<String> {
    serde_json::from_str(&s).unwrap_or_default()
}

/// FTS5 phrase-prefix query of a folded Vietnamese query.
fn vi_phrase(folded: &str) -> Option<String> {
    let terms: Vec<&str> = folded.split_whitespace().collect();
    if terms.is_empty() {
        return None;
    }
    Some(format!("\"{}\" *", terms.join(" ").replace('"', "")))
}

/// Words so common in glosses that searching for them alone matches a large
/// part of the pack (~100 ms) and says nothing: not searched on their own.
const EN_STOP: [&str; 14] = [
    "a", "an", "the", "to", "of", "be", "in", "on", "at", "or", "and", "is", "it", "for",
];

/// FTS5 query of an English word or phrase: letters and digits only. The last
/// word is a prefix once it has 3 letters; a single letter or a single stop
/// word is not searched (typing "s" or "to" would scan most of `en_fts`,
/// AC-042-33).
fn en_phrase(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    // A stop word at the start or the end of the phrase adds nothing and makes the scan slow:
    // drop it. One in the middle stays ("piece of cake" is a phrase in the index); nothing left,
    // or a single letter, is not searched.
    let from = words.iter().position(|w| !EN_STOP.contains(&w.as_str()))?;
    let to = words.iter().rposition(|w| !EN_STOP.contains(&w.as_str()))?;
    let words = &words[from..=to];
    let last = words.last()?;
    if words.len() == 1 && last.chars().count() < 2 {
        return None;
    }
    let star = if last.chars().count() >= 3 { " *" } else { "" };
    Some(format!("\"{}\"{star}", words.join(" ")))
}

fn sql(e: rusqlite::Error) -> DictError {
    DictError::Pack(e.to_string())
}

impl Pack {
    pub fn open(dir: &Path) -> Result<Self, DictError> {
        let db = Connection::open_with_flags(
            dir.join(DB_FILE),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(sql)?;
        let meta_map: HashMap<String, String> = {
            let mut st = db.prepare("SELECT key, value FROM meta").map_err(sql)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql)?
                .collect::<Result<_, _>>()
                .map_err(sql)?
        };
        let m = |k: &str| meta_map.get(k).cloned().unwrap_or_default();
        if m("schema") != SCHEMA {
            return Err(DictError::Pack(format!(
                "gói từ điển schema {:?} không hỗ trợ",
                m("schema")
            )));
        }
        let meta = PackMeta {
            version: m("version"),
            built_at: m("built_at"),
            license: m("license"),
            content_hash: m("content_hash"),
            attribution: m("attribution"),
            jlpt_words_verified: m("jlpt_words_verified") == "true",
        };
        let overrides = {
            let mut st = db
                .prepare("SELECT word, hanviet FROM hanviet_overrides")
                .map_err(sql)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql)?
                .collect::<Result<_, _>>()
                .map_err(sql)?
        };
        let kanji_hv = {
            let mut st = db
                .prepare("SELECT literal, hanviet FROM kanji WHERE hanviet <> ''")
                .map_err(sql)?;
            let rows: Vec<(String, String)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql)?
                .collect::<Result<_, _>>()
                .map_err(sql)?;
            rows.into_iter()
                .filter_map(|(l, h)| Some((l.chars().next()?, h)))
                .collect()
        };
        let has = |name: &str| -> bool {
            db.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = ?1",
                [name],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
                > 0
        };
        let has_mt = has("mt_senses") && has("mt_kanji");
        let has_en_fts = has("en_fts");
        let analyzer = Analyzer::load(&dir.join(UNIDIC_DIR))?;
        Ok(Self {
            has_mt,
            has_en_fts,
            dir: dir.to_path_buf(),
            db: Mutex::new(db),
            analyzer,
            meta,
            overrides,
            kanji_hv,
        })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn hanviet_of(&self, text: &str) -> String {
        hanviet::word(
            text,
            |w| self.overrides.get(w).cloned(),
            |c| self.kanji_hv.get(&c).cloned(),
        )
    }

    fn entry_from(r: &rusqlite::Row<'_>) -> rusqlite::Result<EntryRow> {
        Ok(EntryRow {
            id: r.get(0)?,
            headword: r.get(1)?,
            reading: r.get(2)?,
            common: r.get::<_, i64>(3)? != 0,
            rank: r.get(4)?,
        })
    }

    pub fn entry_row(&self, id: i64) -> Result<Option<EntryRow>, DictError> {
        self.db()
            .query_row(
                "SELECT id, headword, reading, common, rank FROM entries WHERE id = ?1",
                [id],
                Self::entry_from,
            )
            .optional()
            .map_err(sql)
    }

    /// Entries whose search key equals `key` or starts with it, exact
    /// matches first, then common words, frequency rank, shorter keys.
    /// Returns (entry, matched exactly).
    pub fn by_key(&self, key: &str, limit: usize) -> Result<Vec<(EntryRow, bool)>, DictError> {
        let upper = format!("{key}\u{10FFFF}");
        // `keys` carries `common` + `rank`, so the range is ranked without a
        // join; only the winners are looked up in `entries` (AC-014-06).
        let ids: Vec<(i64, bool)> = {
            let db = self.db();
            let mut st = db
                .prepare_cached(
                    "SELECT entry_id, key = ?1 AS exact FROM keys
                     WHERE key >= ?1 AND key < ?2
                     ORDER BY exact DESC, common DESC, rank ASC, length(key) ASC, entry_id ASC
                     LIMIT ?3",
                )
                .map_err(sql)?;
            st.query_map(params![key, upper, (limit * 4) as i64], |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? == 1))
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?
        };
        let mut out: Vec<(EntryRow, bool)> = Vec::new();
        for (id, exact) in ids {
            if out.len() >= limit {
                break;
            }
            if out.iter().any(|(e, _)| e.id == id) {
                continue;
            }
            if let Some(e) = self.entry_row(id)? {
                out.push((e, exact));
            }
        }
        Ok(out)
    }

    /// Entries with exactly this key, best first.
    fn exact_key(&self, key: &str) -> Result<Vec<EntryRow>, DictError> {
        let ids: Vec<i64> = {
            let db = self.db();
            let mut st = db
                .prepare_cached(
                    "SELECT entry_id FROM keys WHERE key = ?1 ORDER BY common DESC, rank ASC, entry_id ASC LIMIT 16",
                )
                .map_err(sql)?;
            st.query_map([key], |r| r.get(0))
                .map_err(sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(sql)?
        };
        let mut out = Vec::new();
        for id in ids {
            if let Some(e) = self.entry_row(id)? {
                out.push(e);
            }
        }
        Ok(out)
    }

    /// Entries whose Vietnamese gloss (Wiktionary or machine translation)
    /// matches the folded query.
    pub fn by_vi(&self, folded: &str, limit: usize) -> Result<Vec<EntryRow>, DictError> {
        let Some(phrase) = vi_phrase(folded) else {
            return Ok(Vec::new());
        };
        let scored: Vec<(i64, f64)> = {
            let db = self.db();
            let mut st = db
                .prepare_cached("SELECT entry_id, bm25(vi_fts) FROM vi_fts WHERE vi_fts MATCH ?1 ORDER BY rank LIMIT 2000")
                .map_err(sql)?;
            st.query_map([phrase], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(sql)?
        };
        self.rank_hits(scored, limit)
    }

    /// True when the pack can search English meanings (AC-042-34).
    pub fn en_search_supported(&self) -> bool {
        self.has_en_fts
    }

    /// Entries whose English gloss matches `query` (`en_fts`, porter stemmer).
    /// Common words first, then frequency rank, then relevance.
    pub fn by_en(&self, query: &str, limit: usize) -> Result<Vec<EntryRow>, DictError> {
        let Some(phrase) = en_phrase(query) else {
            return Ok(Vec::new());
        };
        if !self.has_en_fts {
            return Ok(Vec::new());
        }
        let scored: Vec<(i64, f64)> = {
            let db = self.db();
            let mut st = db
                .prepare_cached("SELECT entry_id, bm25(en_fts) FROM en_fts WHERE en_fts MATCH ?1 ORDER BY rank LIMIT 2000")
                .map_err(sql)?;
            st.query_map([phrase], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(sql)?
        };
        self.rank_hits(scored, limit)
    }

    /// How many entries (at most 100) match in the other language, to offer
    /// the switch when a search found nothing (AC-042-32).
    pub fn count_en(&self, query: &str) -> u32 {
        let Some(phrase) = en_phrase(query).filter(|_| self.has_en_fts) else {
            return 0;
        };
        self.db()
            .query_row(
                "SELECT count(*) FROM (SELECT 1 FROM en_fts WHERE en_fts MATCH ?1 LIMIT 100)",
                [phrase],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0) as u32
    }

    pub fn count_vi(&self, folded: &str) -> u32 {
        let Some(phrase) = vi_phrase(folded) else {
            return 0;
        };
        self.db()
            .query_row(
                "SELECT count(*) FROM (SELECT 1 FROM vi_fts WHERE vi_fts MATCH ?1 LIMIT 100)",
                [phrase],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0) as u32
    }

    fn rank_hits(&self, scored: Vec<(i64, f64)>, limit: usize) -> Result<Vec<EntryRow>, DictError> {
        let mut best: HashMap<i64, f64> = HashMap::new();
        for (id, score) in scored {
            let s = best.entry(id).or_insert(score);
            *s = s.min(score);
        }
        let mut rows = Vec::with_capacity(best.len());
        for (&id, &score) in &best {
            if let Some(e) = self.entry_row(id)? {
                rows.push((e, score));
            }
        }
        rows.sort_by(|(a, sa), (b, sb)| {
            (!a.common, a.rank)
                .cmp(&(!b.common, b.rank))
                .then(sa.total_cmp(sb))
                .then(a.id.cmp(&b.id))
        });
        Ok(rows.into_iter().take(limit).map(|(e, _)| e).collect())
    }

    /// Machine-translated meanings of an entry, in JMdict order (AC-042-11).
    pub fn mt_senses(&self, id: i64) -> Result<Vec<MtSense>, DictError> {
        if !self.has_mt {
            return Ok(Vec::new());
        }
        let db = self.db();
        let mut st = db
            .prepare_cached("SELECT ord, gloss FROM mt_senses WHERE entry_id = ?1 ORDER BY ord")
            .map_err(sql)?;
        let rows = st
            .query_map([id], |r| {
                Ok(MtSense {
                    ord: r.get(0)?,
                    gloss: r.get(1)?,
                })
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    /// Machine-translated KANJIDIC2 meanings of a kanji (AC-042-22).
    pub fn mt_kanji(&self, literal: &str) -> Result<Vec<String>, DictError> {
        if !self.has_mt {
            return Ok(Vec::new());
        }
        let db = self.db();
        let mut st = db
            .prepare_cached("SELECT gloss FROM mt_kanji WHERE literal = ?1 ORDER BY ord")
            .map_err(sql)?;
        let rows = st
            .query_map([literal], |r| r.get::<_, String>(0))
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    pub fn forms(&self, id: i64) -> Result<(Vec<String>, Vec<String>), DictError> {
        let db = self.db();
        let mut st = db
            .prepare_cached("SELECT kind, text FROM forms WHERE entry_id = ?1 ORDER BY kind, ord")
            .map_err(sql)?;
        let mut k = Vec::new();
        let mut r = Vec::new();
        for row in st
            .query_map([id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(sql)?
        {
            let (kind, text) = row.map_err(sql)?;
            if kind == 0 {
                k.push(text)
            } else {
                r.push(text)
            }
        }
        Ok((k, r))
    }

    /// For each entry in `ids` whose meanings have a gloss equal to `query` as
    /// a whole (see [`norm_gloss`]): (sense order, position in that sense's
    /// gloss list) of the first such gloss. One query for all ids, so ranking
    /// a few hundred candidates costs no per-entry lookups (AC-014-06).
    pub fn whole_gloss_positions(
        &self,
        ids: &[i64],
        query: &str,
    ) -> Result<HashMap<i64, (usize, usize)>, DictError> {
        let q = norm_gloss(query);
        let mut out = HashMap::new();
        if q.is_empty() || ids.is_empty() {
            return Ok(out);
        }
        let marks = vec!["?"; ids.len()].join(",");
        let sql_text = format!(
            "SELECT entry_id, glosses FROM senses WHERE entry_id IN ({marks}) ORDER BY entry_id, ord"
        );
        let db = self.db();
        let mut st = db.prepare(&sql_text).map_err(sql)?;
        let mut rows = st
            .query(rusqlite::params_from_iter(ids.iter()))
            .map_err(sql)?;
        let mut cur: (i64, usize) = (i64::MIN, 0);
        while let Some(r) = rows.next().map_err(sql)? {
            let id: i64 = r.get(0).map_err(sql)?;
            if id != cur.0 {
                cur = (id, 0);
            } else {
                cur.1 += 1;
            }
            if out.contains_key(&id) {
                continue;
            }
            let glosses = json_vec(r.get(1).map_err(sql)?);
            if let Some(j) = glosses.iter().position(|g| norm_gloss(g) == q) {
                out.insert(id, (cur.1, j));
            }
        }
        Ok(out)
    }

    pub fn senses(&self, id: i64) -> Result<Vec<Sense>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare_cached(
                "SELECT pos, misc, glosses FROM senses WHERE entry_id = ?1 ORDER BY ord",
            )
            .map_err(sql)?;
        let rows = st
            .query_map([id], |r| {
                Ok(Sense {
                    pos: json_vec(r.get(0)?),
                    misc: json_vec(r.get(1)?),
                    glosses: json_vec(r.get(2)?),
                })
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    pub fn vi_senses(&self, id: i64) -> Result<Vec<ViSense>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare_cached(
                "SELECT gloss, pos, url FROM vi_senses WHERE entry_id = ?1 ORDER BY ord",
            )
            .map_err(sql)?;
        let rows = st
            .query_map([id], |r| {
                Ok(ViSense {
                    gloss: r.get(0)?,
                    pos: r.get(1)?,
                    url: r.get(2)?,
                })
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    pub fn examples(&self, id: i64) -> Result<Vec<ExampleRow>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare_cached(
                "SELECT x.id, x.ja, x.vi_id, x.vi, x.en_id, x.en FROM entry_examples ee
                 JOIN examples x ON x.id = ee.example_id WHERE ee.entry_id = ?1 ORDER BY ee.ord LIMIT 5",
            )
            .map_err(sql)?;
        let rows = st
            .query_map([id], |r| {
                let pair = |a: Option<i64>, b: Option<String>| a.zip(b);
                Ok(ExampleRow {
                    id: r.get(0)?,
                    ja: r.get(1)?,
                    vi: pair(r.get(2)?, r.get(3)?),
                    en: pair(r.get(4)?, r.get(5)?),
                })
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    pub fn kanji(&self, literal: &str) -> Result<Option<KanjiRow>, DictError> {
        self.db()
            .query_row(
                "SELECT literal, hanviet, onyomi, kunyomi, meanings, meanings_vi, strokes, radical, grade, jlpt
                 FROM kanji WHERE literal = ?1",
                [literal],
                |r| {
                    Ok(KanjiRow {
                        literal: r.get(0)?,
                        hanviet: r.get(1)?,
                        on: json_vec(r.get(2)?),
                        kun: json_vec(r.get(3)?),
                        meanings: json_vec(r.get(4)?),
                        meanings_vi: json_vec(r.get(5)?),
                        strokes: r.get(6)?,
                        radical: r.get(7)?,
                        grade: r.get(8)?,
                        jlpt: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(sql)
    }

    pub fn kanji_words(&self, literal: &str) -> Result<Vec<EntryRow>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare_cached(
                "SELECT e.id, e.headword, e.reading, e.common, e.rank FROM kanji_words w
                 JOIN entries e ON e.id = w.entry_id WHERE w.literal = ?1 ORDER BY w.ord LIMIT 20",
            )
            .map_err(sql)?;
        let rows = st
            .query_map([literal], Self::entry_from)
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    pub fn strokes(&self, literal: &str) -> Result<Vec<String>, DictError> {
        let s: Option<String> = self
            .db()
            .query_row(
                "SELECT paths FROM strokes WHERE literal = ?1",
                [literal],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        Ok(s.map(json_vec).unwrap_or_default())
    }

    /// Word JLPT level — only when the pack says the list's license was
    /// verified (AC-014-24).
    pub fn jlpt_word(&self, id: i64) -> Result<Option<i64>, DictError> {
        if !self.meta.jlpt_words_verified {
            return Ok(None);
        }
        self.db()
            .query_row(
                "SELECT level FROM jlpt_words WHERE entry_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)
    }

    pub fn data_sources(&self) -> Result<Vec<DataSource>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare("SELECT id, name, author, license, license_file, url, usage FROM data_sources ORDER BY ord")
            .map_err(sql)?;
        let rows = st
            .query_map([], |r| {
                Ok(DataSource {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    author: r.get(2)?,
                    license: r.get(3)?,
                    license_file: r.get(4)?,
                    url: r.get(5)?,
                    usage: r.get(6)?,
                })
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    /// Full text of a license shipped in `LICENSES/` (name must be a plain
    /// file name listed in the pack).
    pub fn license_text(&self, file: &str) -> Result<String, DictError> {
        let listed: bool = self
            .db()
            .query_row(
                "SELECT count(*) FROM licenses_index WHERE file = ?1",
                [file],
                |r| r.get::<_, i64>(0),
            )
            .map_err(sql)?
            > 0;
        if !listed || file.contains(['/', '\\']) || file.starts_with('.') {
            return Err(DictError::NotFound);
        }
        std::fs::read_to_string(self.dir.join(LICENSES_DIR).join(file))
            .map_err(|e| DictError::Pack(e.to_string()))
    }
}

/// Kana-only keys are stored in hiragana.
fn to_hiragana_if_kana(s: &str) -> String {
    if s.chars()
        .all(|c| flashtrans_jptext::is_kana(c) || c == 'ー')
    {
        to_hiragana(s)
    } else {
        s.to_string()
    }
}

impl Lexicon for Pack {
    fn is_word(&self, text: &str) -> bool {
        self.db()
            .prepare_cached("SELECT 1 FROM forms WHERE text = ?1 AND kind = 0 LIMIT 1")
            .and_then(|mut st| st.exists([text]))
            .unwrap_or(false)
    }

    fn readings_of(&self, text: &str) -> Vec<String> {
        let db = self.db();
        let Ok(mut st) = db.prepare_cached(
            "SELECT r.text FROM forms k JOIN entries e ON e.id = k.entry_id
             JOIN forms r ON r.entry_id = k.entry_id AND r.kind = 1
             WHERE k.kind = 0 AND k.text = ?1
             ORDER BY e.common DESC, e.rank ASC, k.common DESC, r.common DESC, r.ord ASC",
        ) else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        if let Ok(rows) = st.query_map([text], |r| r.get::<_, String>(0)) {
            for r in rows.flatten() {
                let h = to_hiragana(&r);
                if !out.contains(&h) {
                    out.push(h);
                }
            }
        }
        out
    }

    fn lookup(&self, base: &str, reading: Option<&str>) -> Option<(i64, String)> {
        let exact = self.exact_key(&to_hiragana_if_kana(base)).ok()?;
        let pick = reading
            .and_then(|rd| exact.iter().find(|e| to_hiragana(&e.reading) == rd))
            .or(exact.first())?;
        Some((pick.id, pick.headword.clone()))
    }

    fn hanviet(&self, text: &str) -> String {
        self.hanviet_of(text)
    }
}

#[cfg(test)]
mod tests {
    use super::en_phrase;

    #[test]
    fn ac_042_33_english_query_shapes_keep_typing_fast() {
        // One letter or one stop word would scan most of en_fts: not searched.
        for q in ["", " ", "s", "to", "The", "a"] {
            assert_eq!(en_phrase(q), None, "{q:?}");
        }
        // Short last word: exact; 3+ letters: prefix; phrases keep their words.
        assert_eq!(en_phrase("st").as_deref(), Some("\"st\""));
        assert_eq!(en_phrase("Study").as_deref(), Some("\"study\" *"));
        assert_eq!(en_phrase("to ea").as_deref(), Some("\"ea\""));
        assert_eq!(en_phrase("to eat!").as_deref(), Some("\"eat\" *"));
        assert_eq!(en_phrase("to be or").as_deref(), None);
        assert_eq!(en_phrase("the big dog").as_deref(), Some("\"big dog\" *"));
        // A stop word inside the phrase is kept, or the FTS phrase would not match the gloss.
        assert_eq!(
            en_phrase("piece of cake").as_deref(),
            Some("\"piece of cake\" *")
        );
        assert_eq!(
            en_phrase("out of order").as_deref(),
            Some("\"out of order\" *")
        );
        assert_eq!(en_phrase("in front of").as_deref(), Some("\"front\" *"));
        assert_eq!(en_phrase("go").as_deref(), Some("\"go\""));
    }
}
