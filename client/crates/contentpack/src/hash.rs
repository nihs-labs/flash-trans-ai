use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use rusqlite::types::ValueRef;
use sha2::{Digest, Sha256};

use crate::Result;

/// Tables covered by `content_hash`, in hashing order (derived / volatile
/// tables — `vi_fts`, `en_fts`, `meta` — are excluded).
pub const HASHED: [&str; 17] = [
    "meta_sources",
    "data_sources",
    "entries",
    "forms",
    "keys",
    "senses",
    "vi_senses",
    "kanji",
    "kanji_words",
    "strokes",
    "hanviet_overrides",
    "examples",
    "entry_examples",
    "jlpt_words",
    "licenses_index",
    // SPEC-042: only hashed when the pack has them, so an older pack keeps its hash.
    "mt_senses",
    "mt_kanji",
];

/// sha256 over every data table, rows in primary-key order: identical inputs
/// give an identical hash (SPEC-015 AC-04). The app recomputes it after
/// applying a delta (AC-18).
pub fn content_hash(db: &Connection) -> Result<String> {
    let mut h = Sha256::new();
    for t in HASHED {
        let present: i64 = db.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [t],
            |r| r.get(0),
        )?;
        if present == 0 {
            continue;
        }
        h.update(t.as_bytes());
        let n: i64 = db.query_row(
            &format!("SELECT count(*) FROM pragma_table_info('{t}')"),
            [],
            |r| r.get(0),
        )?;
        let n = n as usize;
        let order: Vec<String> = (1..=n).map(|i| i.to_string()).collect();
        let mut st = db.prepare(&format!("SELECT * FROM {t} ORDER BY {}", order.join(",")))?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            for i in 0..n {
                // Canonical, version-independent encoding.
                match r.get_ref(i)? {
                    ValueRef::Null => h.update(b"N"),
                    ValueRef::Integer(n) => {
                        h.update(b"I");
                        h.update(n.to_le_bytes());
                    }
                    ValueRef::Real(f) => {
                        h.update(b"R");
                        h.update(f.to_bits().to_le_bytes());
                    }
                    ValueRef::Text(b) | ValueRef::Blob(b) => {
                        h.update(b"T");
                        h.update((b.len() as u64).to_le_bytes());
                        h.update(b);
                    }
                }
            }
            h.update(b"\x1e");
        }
    }
    Ok(format!("sha256:{}", hex::encode(h.finalize())))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for e in rd {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let rel_name = format!("{rel}/{name}");
        let ty = e.file_type()?;
        if ty.is_dir() {
            walk(&e.path(), &rel_name, out)?;
        } else if ty.is_file() {
            out.push((rel_name, e.path()));
        }
    }
    Ok(())
}

/// `sha256:` hash of the pack files a delta does not touch: everything under
/// `unidic/` and `LICENSES/`, by relative path and content.
pub fn aux_hash(pack: &Path) -> Result<String> {
    let mut files = Vec::new();
    for d in ["unidic", "LICENSES"] {
        walk(&pack.join(d), d, &mut files)?;
    }
    files.sort();
    let mut h = Sha256::new();
    for (rel, path) in files {
        h.update((rel.len() as u64).to_le_bytes());
        h.update(rel.as_bytes());
        h.update(sha256_file(&path)?.as_bytes());
    }
    Ok(format!("sha256:{}", hex::encode(h.finalize())))
}

/// Hex sha256 of bytes in memory.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
