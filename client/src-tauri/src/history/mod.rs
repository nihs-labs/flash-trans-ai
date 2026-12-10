//! Translation history kept only on this machine (SPEC-009, ADR-004).
//!
//! `<app_data>/history/history.db` (SQLite, WAL). Search runs on an FTS5
//! `trigram` index over a "folded" copy of the text (lower case, Vietnamese
//! diacritics removed, `đ`→`d`) so substrings match in every language,
//! Japanese included (AC-009-04). Writes go through one background thread:
//! [`HistoryStore::record`] never waits for the disk (NFR-009-02). Nothing
//! here is ever sent anywhere; screenshots are never stored (Q1).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;

use crate::lang::Lang;

pub const DB_FILE: &str = "history.db";
/// AC-009-03.
pub const MAX_ENTRIES: i64 = 10_000;
pub const DEFAULT_RETENTION_DAYS: u32 = 90;
const DAY_MS: i64 = 24 * 3600 * 1000;
const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 500;

#[derive(Debug, Clone, Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum HistoryError {
    #[error("history database error: {message}")]
    Db { message: String },
    #[error("I/O error: {message}")]
    Io { message: String },
}

fn db_err(e: rusqlite::Error) -> HistoryError {
    HistoryError::Db {
        message: e.to_string(),
    }
}

/// A finished translation to remember (AC-009-02). No image (Q1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub at_ms: i64,
    pub source_text: String,
    pub translation: String,
    pub source_lang: Lang,
    pub target_lang: Lang,
    pub model: String,
    /// Name of the pinned region in use, if any.
    pub region: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub at_ms: i64,
    pub source_text: String,
    pub translation: String,
    pub source_lang: String,
    pub target_lang: String,
    pub model: String,
    pub region: Option<String>,
}

/// Filters of the history page (AC-009-04). Empty fields do not filter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct HistoryQuery {
    pub text: String,
    /// Inclusive lower bound (epoch ms).
    pub from_ms: Option<i64>,
    /// Exclusive upper bound (epoch ms).
    pub to_ms: Option<i64>,
    pub source_lang: Option<Lang>,
    pub target_lang: Option<Lang>,
    /// Page size (default 100, max 500).
    pub limit: Option<u32>,
    /// Paging: only entries older than this id.
    pub before_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub has_more: bool,
}

/// Text indexed for search, folded the same way as queries: lower case,
/// Latin diacritics (U+0300–036F) removed, `đ`→`d`, whitespace collapsed.
/// Japanese dakuten are kept, so `が` does not match `か` (review fix).
pub fn fold(text: &str) -> String {
    let stripped: String = text
        .nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .map(|c| if c == 'đ' || c == 'Đ' { 'd' } else { c })
        .flat_map(char::to_lowercase)
        .collect();
    stripped
        .nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

struct Db {
    dir: PathBuf,
    conn: Option<Connection>,
    /// (source, translation) of the newest entry, to skip exact repeats.
    last: Option<(String, String)>,
}

struct Shared {
    db: Mutex<Db>,
    /// Bumped by `clear`: writes queued before it are dropped.
    generation: AtomicU64,
    /// History saving is on; checked by the writer under the db lock so a
    /// write racing "turn off" never recreates the file (review fix).
    enabled: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }
}

enum Msg {
    Record {
        entry: NewEntry,
        retention_days: u32,
        generation: u64,
    },
    Flush(SyncSender<()>),
}

pub struct HistoryStore {
    shared: Arc<Shared>,
    tx: Mutex<Sender<Msg>>,
}

const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    PRAGMA secure_delete = ON;
    CREATE TABLE IF NOT EXISTS entries (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        at_ms       INTEGER NOT NULL,
        source_text TEXT NOT NULL,
        translation TEXT NOT NULL,
        source_lang TEXT NOT NULL,
        target_lang TEXT NOT NULL,
        model       TEXT NOT NULL,
        region      TEXT
    );
    CREATE INDEX IF NOT EXISTS entries_at ON entries(at_ms);
    CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(folded, tokenize = 'trigram');
    CREATE TRIGGER IF NOT EXISTS entries_ad AFTER DELETE ON entries BEGIN
        DELETE FROM entries_fts WHERE rowid = old.id;
    END;
";

impl Db {
    fn path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    /// Opens the database, creating it only when `create` is set.
    fn conn(&mut self, create: bool) -> Result<Option<&Connection>, HistoryError> {
        if self.conn.is_none() {
            let path = self.path();
            if !create && !path.exists() {
                return Ok(None);
            }
            std::fs::create_dir_all(&self.dir).map_err(|e| HistoryError::Io {
                message: e.to_string(),
            })?;
            let c = Connection::open(&path).map_err(db_err)?;
            c.execute_batch(SCHEMA).map_err(db_err)?;
            self.last = c
                .query_row(
                    "SELECT source_text, translation FROM entries ORDER BY id DESC LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            self.conn = Some(c);
        }
        Ok(self.conn.as_ref())
    }

    fn insert(&mut self, e: &NewEntry, retention_days: u32) -> Result<bool, HistoryError> {
        let key = (e.source_text.clone(), e.translation.clone());
        if self.conn(false)?.is_some() && self.last.as_ref() == Some(&key) {
            return Ok(false);
        }
        let c = self.conn(true)?.expect("created");
        let tx = c.unchecked_transaction().map_err(db_err)?;
        tx.execute(
            "INSERT INTO entries (at_ms, source_text, translation, source_lang, target_lang, model, region)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                e.at_ms,
                e.source_text,
                e.translation,
                e.source_lang.code(),
                e.target_lang.code(),
                e.model,
                e.region
            ],
        )
        .map_err(db_err)?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO entries_fts (rowid, folded) VALUES (?1, ?2)",
            rusqlite::params![
                id,
                format!("{}\n{}", fold(&e.source_text), fold(&e.translation))
            ],
        )
        .map_err(db_err)?;
        prune(&tx, e.at_ms, retention_days)?;
        tx.commit().map_err(db_err)?;
        self.last = Some(key);
        Ok(true)
    }

    /// Closes the connection and removes the database with its WAL / SHM files.
    fn wipe(&mut self) -> Result<(), HistoryError> {
        if let Some(c) = self.conn.take() {
            let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            let _ = c.close();
        }
        self.last = None;
        let base = self.path();
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut p = base.as_os_str().to_owned();
            p.push(suffix);
            match std::fs::remove_file(PathBuf::from(p)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(HistoryError::Io {
                        message: e.to_string(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Drops entries older than `retention_days` and keeps the newest
/// [`MAX_ENTRIES`] (AC-009-03).
fn prune(c: &Connection, now_ms: i64, retention_days: u32) -> Result<(), HistoryError> {
    let cutoff = now_ms - i64::from(retention_days.max(1)) * DAY_MS;
    c.execute("DELETE FROM entries WHERE at_ms < ?1", [cutoff])
        .map_err(db_err)?;
    c.execute(
        "DELETE FROM entries WHERE id <= (SELECT id FROM entries ORDER BY id DESC LIMIT 1 OFFSET ?1)",
        [MAX_ENTRIES],
    )
    .map_err(db_err)?;
    Ok(())
}

fn writer(shared: Arc<Shared>, rx: Receiver<Msg>) {
    for msg in rx {
        match msg {
            Msg::Record {
                entry,
                retention_days,
                generation,
            } => {
                let mut db = shared.lock();
                // Turned off, or a `clear` happened after this was queued: drop it.
                if !shared.enabled.load(Ordering::SeqCst)
                    || shared.generation.load(Ordering::SeqCst) != generation
                {
                    continue;
                }
                if let Err(e) = db.insert(&entry, retention_days) {
                    eprintln!("[history] {e}");
                }
            }
            Msg::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('%');
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl HistoryStore {
    /// Uses `<dir>/history.db`; the file is only created by the first record.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let shared = Arc::new(Shared {
            db: Mutex::new(Db {
                dir: dir.into(),
                conn: None,
                last: None,
            }),
            generation: AtomicU64::new(0),
            enabled: AtomicBool::new(true),
        });
        let (tx, rx) = mpsc::channel();
        let s = shared.clone();
        std::thread::Builder::new()
            .name("history-writer".into())
            .spawn(move || writer(s, rx))
            .expect("spawn history writer");
        Self {
            shared,
            tx: Mutex::new(tx),
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.shared.lock().dir.clone()
    }

    /// Queues `entry` for the background writer and returns at once
    /// (NFR-009-02). Exact repeats of the newest entry are skipped (AC-009-02).
    pub fn record(&self, entry: NewEntry, retention_days: u32) {
        let generation = self.shared.generation.load(Ordering::SeqCst);
        let tx = self.tx.lock().unwrap_or_else(|p| p.into_inner());
        let _ = tx.send(Msg::Record {
            entry,
            retention_days,
            generation,
        });
    }

    /// Mirrors `history.enabled`. Turning off also wipes the files.
    pub fn set_enabled(&self, enabled: bool) -> Result<(), HistoryError> {
        let _db = self.shared.lock();
        self.shared.enabled.store(enabled, Ordering::SeqCst);
        drop(_db);
        if enabled { Ok(()) } else { self.clear() }
    }

    /// Waits until every queued write is on disk (tests, before searching).
    pub fn flush(&self) {
        let (done, wait) = mpsc::sync_channel(1);
        {
            let tx = self.tx.lock().unwrap_or_else(|p| p.into_inner());
            if tx.send(Msg::Flush(done)).is_err() {
                return;
            }
        }
        let _ = wait.recv();
    }

    /// Applies the retention rule now (startup, setting changed).
    pub fn prune_now(&self, now_ms: i64, retention_days: u32) -> Result<(), HistoryError> {
        let mut db = self.shared.lock();
        if let Some(c) = db.conn(false)? {
            prune(c, now_ms, retention_days)?;
        }
        Ok(())
    }

    pub fn search(&self, q: &HistoryQuery) -> Result<HistoryPage, HistoryError> {
        let mut db = self.shared.lock();
        let Some(c) = db.conn(false)? else {
            return Ok(HistoryPage {
                entries: vec![],
                has_more: false,
            });
        };
        let mut sql = String::from(
            "SELECT id, at_ms, source_text, translation, source_lang, target_lang, model, region
             FROM entries WHERE 1 = 1",
        );
        let mut args: Vec<Value> = Vec::new();
        let folded = fold(q.text.trim());
        if folded.chars().count() >= 3 {
            // Trigram index: a quoted phrase matches any substring.
            sql.push_str(" AND id IN (SELECT rowid FROM entries_fts WHERE entries_fts MATCH ?)");
            args.push(Value::Text(format!("\"{}\"", folded.replace('"', "\"\""))));
        } else if !folded.is_empty() {
            // 1–2 characters: the trigram index cannot help, scan the column.
            sql.push_str(
                " AND id IN (SELECT rowid FROM entries_fts WHERE folded LIKE ? ESCAPE '\\')",
            );
            args.push(Value::Text(escape_like(&folded)));
        }
        if let Some(v) = q.from_ms {
            sql.push_str(" AND at_ms >= ?");
            args.push(Value::Integer(v));
        }
        if let Some(v) = q.to_ms {
            sql.push_str(" AND at_ms < ?");
            args.push(Value::Integer(v));
        }
        if let Some(l) = q.source_lang {
            sql.push_str(" AND source_lang = ?");
            args.push(Value::Text(l.code().into()));
        }
        if let Some(l) = q.target_lang {
            sql.push_str(" AND target_lang = ?");
            args.push(Value::Text(l.code().into()));
        }
        if let Some(id) = q.before_id {
            sql.push_str(" AND id < ?");
            args.push(Value::Integer(id));
        }
        let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
        sql.push_str(" ORDER BY id DESC LIMIT ?");
        args.push(Value::Integer(i64::from(limit) + 1));
        let mut stmt = c.prepare(&sql).map_err(db_err)?;
        let mut entries = stmt
            .query_map(params_from_iter(args), |r| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    at_ms: r.get(1)?,
                    source_text: r.get(2)?,
                    translation: r.get(3)?,
                    source_lang: r.get(4)?,
                    target_lang: r.get(5)?,
                    model: r.get(6)?,
                    region: r.get(7)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        let has_more = entries.len() > limit as usize;
        entries.truncate(limit as usize);
        Ok(HistoryPage { entries, has_more })
    }

    pub fn count(&self) -> Result<i64, HistoryError> {
        let mut db = self.shared.lock();
        match db.conn(false)? {
            None => Ok(0),
            Some(c) => c
                .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))
                .map_err(db_err),
        }
    }

    /// Deletes one entry.
    pub fn delete(&self, id: i64) -> Result<(), HistoryError> {
        let mut db = self.shared.lock();
        if let Some(c) = db.conn(false)? {
            c.execute("DELETE FROM entries WHERE id = ?1", [id])
                .map_err(db_err)?;
        } else {
            return Ok(());
        }
        db.last = None;
        Ok(())
    }

    /// "Xoá toàn bộ" / history turned off: removes every file from disk,
    /// WAL included (AC-009-06). Writes still queued are dropped.
    pub fn clear(&self) -> Result<(), HistoryError> {
        let mut db = self.shared.lock();
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        db.wipe()
    }
}

/// Files that make up the history database (tests, diagnostics).
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    ["", "-wal", "-shm", "-journal"]
        .iter()
        .map(|s| {
            let mut p = dir.join(DB_FILE).into_os_string();
            p.push(s);
            PathBuf::from(p)
        })
        .filter(|p| p.exists())
        .collect()
}

#[cfg(test)]
mod tests;
