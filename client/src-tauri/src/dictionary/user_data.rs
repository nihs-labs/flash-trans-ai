//! The learner's own data — history, starred words, saved AI explanations —
//! kept only in `<app_data>/dictionary/user.sqlite` (AC-014-26..28). Nothing
//! here is ever sent anywhere, and it lives outside the model store so
//! deleting the dictionary pack keeps it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use flashtrans_jptext::fold_vi;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::DictError;

pub const FILE: &str = "user.sqlite";
/// AC-014-26.
pub const MAX_HISTORY: i64 = 100;
const MAX_AI_WORDS: i64 = 20_000;
const MAX_AI_SENTENCES: i64 = 1_000;
/// AC-041-54.
pub const MAX_AI_REWRITES: i64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StarKind {
    Word,
    Kanji,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Star {
    pub kind: StarKind,
    /// Entry id (word) or the kanji itself.
    pub key: String,
    pub headword: String,
    pub reading: String,
    pub meaning: String,
}

pub struct UserData {
    path: PathBuf,
    db: Mutex<Connection>,
}

fn sql(e: rusqlite::Error) -> DictError {
    DictError::User(e.to_string())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl UserData {
    /// Opens (creating if needed) `<dir>/user.sqlite`.
    pub fn open(dir: &Path) -> Result<Self, DictError> {
        std::fs::create_dir_all(dir).map_err(|e| DictError::User(e.to_string()))?;
        let path = dir.join(FILE);
        let db = Connection::open(&path).map_err(sql)?;
        Self::init(&db)?;
        Ok(Self {
            path,
            db: Mutex::new(db),
        })
    }

    /// Fallback when the file cannot be opened (corrupt, locked): the
    /// dictionary still works, nothing is kept after the app closes.
    pub fn in_memory() -> Self {
        let db = Connection::open_in_memory().expect("in-memory SQLite");
        let _ = Self::init(&db);
        Self {
            path: PathBuf::new(),
            db: Mutex::new(db),
        }
    }

    /// `ai_sentences` had the sentence alone as its key; it is now keyed by
    /// `(sentence, lang)` and the old rows become `lang = "vi"` (AC-041-70).
    fn migrate_sentences(db: &Connection) -> Result<(), DictError> {
        let has_table = db
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'ai_sentences'",
            )
            .and_then(|mut st| st.exists([]))
            .map_err(sql)?;
        if !has_table {
            return Ok(());
        }
        let has_lang = db
            .prepare("SELECT name FROM pragma_table_info('ai_sentences') WHERE name = 'lang'")
            .and_then(|mut st| st.exists([]))
            .map_err(sql)?;
        if has_lang {
            return Ok(());
        }
        db.execute_batch(
            "BEGIN;
             ALTER TABLE ai_sentences RENAME TO ai_sentences_old;
             CREATE TABLE ai_sentences(sentence TEXT NOT NULL, lang TEXT NOT NULL, model TEXT NOT NULL,
                 json TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(sentence, lang));
             INSERT INTO ai_sentences(sentence, lang, model, json, at)
                 SELECT sentence, 'vi', model, json, at FROM ai_sentences_old;
             DROP TABLE ai_sentences_old;
             COMMIT;",
        )
        .map_err(sql)
    }

    fn init(db: &Connection) -> Result<(), DictError> {
        Self::migrate_sentences(db)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS history(query TEXT PRIMARY KEY, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS stars(kind TEXT NOT NULL, key TEXT NOT NULL, headword TEXT NOT NULL,
                 reading TEXT NOT NULL, meaning TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(kind, key));
             CREATE TABLE IF NOT EXISTS ai_words(entry_id INTEGER PRIMARY KEY, model TEXT NOT NULL,
                 json TEXT NOT NULL, folded TEXT NOT NULL, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS ai_sentences(sentence TEXT NOT NULL, lang TEXT NOT NULL, model TEXT NOT NULL,
                 json TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(sentence, lang));
             CREATE TABLE IF NOT EXISTS ai_rewrites(sentence TEXT NOT NULL, register TEXT NOT NULL, lang TEXT NOT NULL,
                 model TEXT NOT NULL, json TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(sentence, register, lang));",
        )
        .map_err(sql)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Strictly increasing timestamp so two lookups in the same millisecond
    /// still keep their order.
    fn tick(db: &Connection, table: &str) -> i64 {
        let last: i64 = db
            .query_row(
                &format!("SELECT coalesce(max(at), 0) FROM {table}"),
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        now_ms().max(last + 1)
    }

    /// Records a lookup: moves an existing one to the top, keeps the newest 100.
    pub fn history_add(&self, query: &str) -> Result<(), DictError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(());
        }
        let db = self.db();
        let at = Self::tick(&db, "history");
        db.execute(
            "INSERT INTO history(query, at) VALUES (?1, ?2) ON CONFLICT(query) DO UPDATE SET at = excluded.at",
            params![q, at],
        )
        .map_err(sql)?;
        db.execute(
            "DELETE FROM history WHERE query NOT IN (SELECT query FROM history ORDER BY at DESC LIMIT ?1)",
            [MAX_HISTORY],
        )
        .map_err(sql)?;
        Ok(())
    }

    pub fn history(&self) -> Result<Vec<String>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare("SELECT query FROM history ORDER BY at DESC")
            .map_err(sql)?;
        let rows = st
            .query_map([], |r| r.get(0))
            .map_err(sql)?
            .collect::<Result<Vec<String>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    pub fn history_remove(&self, query: &str) -> Result<(), DictError> {
        self.db()
            .execute("DELETE FROM history WHERE query = ?1", [query])
            .map_err(sql)?;
        Ok(())
    }

    pub fn history_clear(&self) -> Result<(), DictError> {
        self.db().execute("DELETE FROM history", []).map_err(sql)?;
        Ok(())
    }

    pub fn star(&self, s: &Star) -> Result<(), DictError> {
        let db = self.db();
        let at = Self::tick(&db, "stars");
        db.execute(
            "INSERT OR REPLACE INTO stars VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                kind_str(&s.kind),
                s.key,
                s.headword,
                s.reading,
                s.meaning,
                at
            ],
        )
        .map_err(sql)?;
        Ok(())
    }

    pub fn unstar(&self, kind: &StarKind, key: &str) -> Result<(), DictError> {
        self.db()
            .execute(
                "DELETE FROM stars WHERE kind = ?1 AND key = ?2",
                params![kind_str(kind), key],
            )
            .map_err(sql)?;
        Ok(())
    }

    pub fn is_starred(&self, kind: &StarKind, key: &str) -> bool {
        self.db()
            .query_row(
                "SELECT 1 FROM stars WHERE kind = ?1 AND key = ?2",
                params![kind_str(kind), key],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn stars(&self) -> Result<Vec<Star>, DictError> {
        let db = self.db();
        let mut st = db
            .prepare("SELECT kind, key, headword, reading, meaning FROM stars ORDER BY at DESC")
            .map_err(sql)?;
        let rows = st
            .query_map([], |r| {
                let kind: String = r.get(0)?;
                Ok(Star {
                    kind: if kind == "kanji" {
                        StarKind::Kanji
                    } else {
                        StarKind::Word
                    },
                    key: r.get(1)?,
                    headword: r.get(2)?,
                    reading: r.get(3)?,
                    meaning: r.get(4)?,
                })
            })
            .map_err(sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)?;
        Ok(rows)
    }

    /// Saves an AI word explanation; `meaning` is indexed for Vietnamese search.
    pub fn save_ai_word(
        &self,
        entry_id: i64,
        model: &str,
        json: &str,
        meaning: &str,
    ) -> Result<(), DictError> {
        let db = self.db();
        db.execute(
            "INSERT OR REPLACE INTO ai_words VALUES (?1, ?2, ?3, ?4, ?5)",
            params![entry_id, model, json, fold_vi(meaning), now_ms()],
        )
        .map_err(sql)?;
        db.execute(
            "DELETE FROM ai_words WHERE entry_id NOT IN (SELECT entry_id FROM ai_words ORDER BY at DESC LIMIT ?1)",
            [MAX_AI_WORDS],
        )
        .map_err(sql)?;
        Ok(())
    }

    pub fn ai_word(&self, entry_id: i64) -> Option<String> {
        self.db()
            .query_row(
                "SELECT json FROM ai_words WHERE entry_id = ?1",
                [entry_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Entry ids whose saved AI meaning contains the folded query (AC-014-04).
    pub fn ai_words_matching(&self, folded: &str, limit: usize) -> Vec<i64> {
        if folded.trim().is_empty() {
            return Vec::new();
        }
        let pattern = format!("%{}%", folded.replace(['%', '_'], ""));
        let db = self.db();
        let Ok(mut st) = db.prepare(
            "SELECT entry_id FROM ai_words WHERE folded LIKE ?1 ORDER BY at DESC LIMIT ?2",
        ) else {
            return Vec::new();
        };
        st.query_map(params![pattern, limit as i64], |r| r.get(0))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn save_ai_sentence(
        &self,
        sentence: &str,
        lang: &str,
        model: &str,
        json: &str,
    ) -> Result<(), DictError> {
        let db = self.db();
        db.execute(
            "INSERT OR REPLACE INTO ai_sentences(sentence, lang, model, json, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![sentence, lang, model, json, now_ms()],
        )
        .map_err(sql)?;
        db.execute(
            "DELETE FROM ai_sentences WHERE rowid NOT IN (SELECT rowid FROM ai_sentences ORDER BY at DESC LIMIT ?1)",
            [MAX_AI_SENTENCES],
        )
        .map_err(sql)?;
        Ok(())
    }

    pub fn ai_sentence(&self, sentence: &str, lang: &str) -> Option<String> {
        self.db()
            .query_row(
                "SELECT json FROM ai_sentences WHERE sentence = ?1 AND lang = ?2",
                params![sentence, lang],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Saves a rewrite for `(sentence, register, lang)` over any older one and
    /// keeps the newest 2000 rows (AC-041-49, 52, 54).
    pub fn save_ai_rewrite(
        &self,
        sentence: &str,
        register: &str,
        lang: &str,
        model: &str,
        json: &str,
    ) -> Result<(), DictError> {
        let db = self.db();
        let at = Self::tick(&db, "ai_rewrites");
        db.execute(
            "INSERT OR REPLACE INTO ai_rewrites(sentence, register, lang, model, json, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![sentence, register, lang, model, json, at],
        )
        .map_err(sql)?;
        db.execute(
            "DELETE FROM ai_rewrites WHERE rowid NOT IN (SELECT rowid FROM ai_rewrites ORDER BY at DESC LIMIT ?1)",
            [MAX_AI_REWRITES],
        )
        .map_err(sql)?;
        Ok(())
    }

    pub fn ai_rewrite(&self, sentence: &str, register: &str, lang: &str) -> Option<String> {
        self.db()
            .query_row(
                "SELECT json FROM ai_rewrites WHERE sentence = ?1 AND register = ?2 AND lang = ?3",
                params![sentence, register, lang],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Rows of `ai_rewrites` (AC-041-49, 53, 54).
    pub fn ai_rewrite_count(&self) -> i64 {
        self.db()
            .query_row("SELECT count(*) FROM ai_rewrites", [], |r| r.get(0))
            .unwrap_or(0)
    }
}

fn kind_str(k: &StarKind) -> &'static str {
    match k {
        StarKind::Word => "word",
        StarKind::Kanji => "kanji",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_014_26_history_keeps_latest_100_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let u = UserData::open(dir.path()).unwrap();
        for i in 0..120 {
            u.history_add(&format!("q{i}")).unwrap();
        }
        u.history_add("q50").unwrap(); // repeated → moves to the top, no duplicate
        let h = u.history().unwrap();
        assert_eq!(h.len(), 100);
        assert_eq!(h[0], "q50");
        assert_eq!(h.iter().filter(|q| *q == "q50").count(), 1);
        assert!(!h.contains(&"q0".to_string()), "oldest dropped");
        // Reopening keeps it; remove one / clear all.
        drop(u);
        let u = UserData::open(dir.path()).unwrap();
        assert_eq!(u.history().unwrap().len(), 100);
        u.history_remove("q50").unwrap();
        assert_eq!(u.history().unwrap().len(), 99);
        u.history_clear().unwrap();
        assert!(u.history().unwrap().is_empty());
    }

    #[test]
    fn ac_014_27_star_survives_restart_and_unstar_removes() {
        let dir = tempfile::tempdir().unwrap();
        let s = Star {
            kind: StarKind::Word,
            key: "1512670".into(),
            headword: "勉強".into(),
            reading: "べんきょう".into(),
            meaning: "học, học tập".into(),
        };
        {
            let u = UserData::open(dir.path()).unwrap();
            u.star(&s).unwrap();
            assert!(u.is_starred(&StarKind::Word, "1512670"));
        }
        let u = UserData::open(dir.path()).unwrap();
        assert_eq!(u.stars().unwrap(), vec![s.clone()]);
        u.unstar(&StarKind::Word, "1512670").unwrap();
        assert!(u.stars().unwrap().is_empty());
        assert!(!u.is_starred(&StarKind::Word, "1512670"));
    }
}
