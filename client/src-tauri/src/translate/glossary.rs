//! User glossary: fixed term translations (SPEC-004 AC-10..12).

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use super::context::write_json;
use crate::error::{CoreError, Result};

pub const MAX_ENTRIES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryEntry {
    pub id: u64,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub note: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Data {
    next_id: u64,
    /// Bumped on every change; part of the translation cache key.
    version: u64,
    entries: Vec<GlossaryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    /// (1-based line number, reason)
    pub errors: Vec<(usize, String)>,
}

pub struct GlossaryStore {
    path: PathBuf,
    inner: Mutex<Data>,
}

fn invalid(msg: impl Into<String>) -> CoreError {
    CoreError::Translate(msg.into())
}

impl GlossaryStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let data = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Mutex::new(data),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn list(&self) -> Vec<GlossaryEntry> {
        self.lock().entries.clone()
    }

    pub fn version(&self) -> u64 {
        self.lock().version
    }

    /// Writes `next` (with the version bumped) and only then makes it the state in
    /// memory: a failed write leaves the glossary in use, `list()` and `version()`
    /// exactly as they were. The lock is held across the small write.
    fn commit(&self, g: &mut Data, mut next: Data) -> Result<()> {
        next.version += 1;
        write_json(&self.path, &next)?;
        *g = next;
        Ok(())
    }

    /// Adds (id = 0) or updates an entry.
    pub fn upsert(&self, mut e: GlossaryEntry) -> Result<GlossaryEntry> {
        e.source = e.source.trim().to_string();
        e.target = e.target.trim().to_string();
        if e.source.is_empty() || e.target.is_empty() {
            return Err(invalid("the term and its translation must not be empty"));
        }
        let mut g = self.lock();
        let mut next = g.clone();
        // Adding a term that already exists updates it (no conflicting pairs).
        if e.id == 0
            && let Some(x) = next.entries.iter().find(|x| x.source == e.source)
        {
            e.id = x.id;
        }
        if let Some(existing) = next.entries.iter_mut().find(|x| x.id == e.id && e.id != 0) {
            *existing = e.clone();
        } else {
            if next.entries.len() >= MAX_ENTRIES {
                return Err(invalid(format!("at most {MAX_ENTRIES} terms")));
            }
            next.next_id += 1;
            e.id = next.next_id;
            next.entries.push(e.clone());
        }
        self.commit(&mut g, next)?;
        Ok(e)
    }

    pub fn delete(&self, id: u64) -> Result<()> {
        let mut g = self.lock();
        // Nothing to delete: no write and no version bump, so the translation cache
        // and a held translation are left alone.
        if !g.entries.iter().any(|e| e.id == id) {
            return Ok(());
        }
        let mut next = g.clone();
        next.entries.retain(|e| e.id != id);
        self.commit(&mut g, next)
    }

    /// Enabled entries whose source term occurs in `text` (exact, case-sensitive).
    /// Longer terms first so "在庫データ" wins over "在庫" in the prompt.
    pub fn matches(&self, text: &str) -> Vec<GlossaryEntry> {
        let mut m: Vec<_> = self
            .lock()
            .entries
            .iter()
            .filter(|e| e.enabled && text.contains(&e.source))
            .cloned()
            .collect();
        m.sort_by_key(|e| std::cmp::Reverse(e.source.chars().count()));
        m
    }

    /// Imports `source,target,note` lines; bad lines are reported and skipped.
    pub fn import_csv(&self, csv: &str) -> Result<ImportReport> {
        let mut report = ImportReport {
            added: 0,
            updated: 0,
            errors: Vec::new(),
        };
        for (i, line) in csv.lines().enumerate() {
            let n = i + 1;
            if line.trim().is_empty() {
                continue;
            }
            let fields = match parse_csv_line(line) {
                Ok(f) => f,
                Err(e) => {
                    report.errors.push((n, e));
                    continue;
                }
            };
            if n == 1
                && fields
                    .first()
                    .is_some_and(|f| f.eq_ignore_ascii_case("source") || f == "ngu\u{1ed3}n")
            {
                continue; // header
            }
            if fields.len() < 2 || fields[0].trim().is_empty() || fields[1].trim().is_empty() {
                report
                    .errors
                    .push((n, "at least 2 columns are needed: source, target".into()));
                continue;
            }
            let existing = self
                .list()
                .into_iter()
                .find(|e| e.source == fields[0].trim());
            let entry = GlossaryEntry {
                id: existing.as_ref().map(|e| e.id).unwrap_or(0),
                source: fields[0].clone(),
                target: fields[1].clone(),
                note: fields.get(2).cloned().unwrap_or_default(),
                enabled: true,
            };
            match self.upsert(entry) {
                Ok(_) if existing.is_some() => report.updated += 1,
                Ok(_) => report.added += 1,
                Err(e) => report.errors.push((n, e.to_string())),
            }
        }
        Ok(report)
    }

    pub fn export_csv(&self) -> String {
        let mut out = String::from("source,target,note\n");
        for e in self.list() {
            out.push_str(&[quote(&e.source), quote(&e.target), quote(&e.note)].join(","));
            out.push('\n');
        }
        out
    }
}

fn quote(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn parse_csv_line(line: &str) -> std::result::Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if cur.is_empty() => quoted = true,
            (',', false) => fields.push(std::mem::take(&mut cur)),
            (c, _) => cur.push(c),
        }
    }
    if quoted {
        return Err("missing closing quote".into());
    }
    fields.push(cur);
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, GlossaryStore) {
        let d = tempfile::TempDir::new().unwrap();
        let s = GlossaryStore::open(d.path().join("glossary.json"));
        (d, s)
    }

    fn entry(s: &str, t: &str) -> GlossaryEntry {
        GlossaryEntry {
            id: 0,
            source: s.into(),
            target: t.into(),
            note: String::new(),
            enabled: true,
        }
    }

    /// a failed write must not leave an added, edited or deleted term in use.
    #[test]
    fn ac_004_11_failed_write_leaves_the_glossary_unchanged() {
        let (d, g) = store();
        let kept = g.upsert(entry("在庫", "Tồn kho")).unwrap();
        let (list, version) = (g.list(), g.version());
        // `write_json` writes `<file>.tmp` first: a directory there makes every write fail.
        let blocker = d.path().join("glossary.json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        assert!(g.upsert(entry("保存", "Lưu")).is_err()); // add
        assert!(
            g.upsert(GlossaryEntry {
                target: "Kho".into(),
                ..kept.clone()
            })
            .is_err()
        ); // edit
        assert!(g.delete(kept.id).is_err()); // delete
        assert_eq!(g.list(), list);
        assert_eq!(g.version(), version);
        assert!(g.matches("保存").is_empty());
        assert_eq!(g.matches("在庫")[0].target, "Tồn kho");
        std::fs::remove_dir(&blocker).unwrap();
        // The disk works again: the same add now succeeds and persists.
        g.upsert(entry("保存", "Lưu")).unwrap();
        assert_eq!(
            GlossaryStore::open(d.path().join("glossary.json")).matches("保存")[0].target,
            "Lưu"
        );
    }

    /// deleting an id that is not there changes nothing, not even the version
    /// that keys the translation cache, and does not touch the file.
    #[test]
    fn ac_004_11_deleting_a_missing_id_changes_nothing() {
        let (d, g) = store();
        let kept = g.upsert(entry("在庫", "Tồn kho")).unwrap();
        let version = g.version();
        let path = d.path().join("glossary.json");
        let before = std::fs::read(&path).unwrap();
        // A write would fail here, so any attempt to write shows up as an Err.
        std::fs::create_dir(d.path().join("glossary.json.tmp")).unwrap();
        g.delete(kept.id + 100).unwrap();
        assert_eq!(g.version(), version);
        assert_eq!(g.list(), vec![kept]);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn ac_004_10_only_terms_present_in_text_are_matched() {
        let (_d, g) = store();
        g.upsert(entry("保存", "Lưu")).unwrap();
        g.upsert(entry("在庫", "Tồn kho")).unwrap();
        g.upsert(entry("削除", "Xoá")).unwrap();
        let m: Vec<_> = g
            .matches("在庫を保存")
            .into_iter()
            .map(|e| e.target)
            .collect();
        assert_eq!(m.len(), 2);
        assert!(m.contains(&"Lưu".to_string()) && m.contains(&"Tồn kho".to_string()));
    }

    #[test]
    fn ac_004_11_crud_enable_disable_and_persistence() {
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("glossary.json");
        let g = GlossaryStore::open(&path);
        let mut e = g.upsert(entry("画面", "màn hình")).unwrap();
        let v = g.version();
        e.enabled = false;
        g.upsert(e.clone()).unwrap();
        assert!(g.version() > v);
        assert!(g.matches("画面").is_empty(), "disabled entries are ignored");
        let g2 = GlossaryStore::open(&path);
        assert_eq!(g2.list().len(), 1);
        g2.delete(e.id).unwrap();
        assert!(g2.list().is_empty());
        assert!(g2.upsert(entry(" ", "x")).is_err());
    }

    #[test]
    fn ac_004_11_adding_an_existing_term_updates_it() {
        let (_d, g) = store();
        let a = g.upsert(entry("保存", "bảo tồn")).unwrap();
        let b = g.upsert(entry("保存", "Lưu")).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(g.list().len(), 1);
        assert_eq!(g.matches("保存")[0].target, "Lưu");
    }

    #[test]
    fn ac_004_11_csv_import_reports_bad_lines_and_round_trips() {
        let (_d, g) = store();
        let csv = "nguồn,đích,ghi chú\n在庫,tồn kho,kho hàng\n\"a,b\",\"c \"\"d\"\"\",\nchỉ một cột\n\"chưa đóng,x\n";
        let r = g.import_csv(csv).unwrap();
        assert_eq!(r.added, 2);
        assert_eq!(r.errors.iter().map(|e| e.0).collect::<Vec<_>>(), [4, 5]);
        let out = g.export_csv();
        let (_d2, g2) = store();
        assert_eq!(g2.import_csv(&out).unwrap().added, 2);
        assert!(
            g2.list()
                .iter()
                .any(|e| e.source == "a,b" && e.target == "c \"d\"")
        );
    }

    #[test]
    fn ac_004_12_glossary_stays_in_app_data_file() {
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("settings").join("glossary.json");
        let g = GlossaryStore::open(&path);
        g.upsert(entry("在庫", "tồn kho")).unwrap();
        assert!(path.exists());
    }
}
