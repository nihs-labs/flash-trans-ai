use std::path::Path;

use flashtrans_jptext::fold_vi;
use rusqlite::session::{ConflictAction, Session};
use rusqlite::{Connection, OpenFlags};

use crate::{PackError, Result};

/// Tables a changeset covers: every ordinary table except SQLite internals
/// and the FTS shadow tables (the index is rebuilt after applying).
fn data_tables(db: &Connection) -> Result<Vec<String>> {
    let mut st = db.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' \
         AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'vi_fts%' AND name NOT LIKE 'en_fts%' \
         ORDER BY name",
    )?;
    let names = st.query_map([], |r| r.get::<_, String>(0))?;
    Ok(names.collect::<std::result::Result<_, _>>()?)
}

/// The changeset that turns the database at `old` into the one at `new`
/// (SQLite session extension). Fails when the schemas differ: the caller then
/// publishes no delta for that pair.
pub fn make_changeset(old: &Path, new: &Path) -> Result<Vec<u8>> {
    let db = Connection::open_with_flags(new, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute(
        "ATTACH DATABASE ?1 AS old",
        [old.to_string_lossy().as_ref()],
    )?;
    let mut session = Session::new(&db)?;
    for t in data_tables(&db)? {
        session.attach(Some(t.as_str()))?;
        session
            .diff::<&str, &str>("old", t.as_str())
            .map_err(|e| PackError::Mismatch(format!("schema differs at {t}: {e}")))?;
    }
    let mut out = Vec::new();
    session.changeset_strm(&mut out)?;
    Ok(out)
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Rebuilds both full-text indexes (SPEC-042 AC-042-51), the only code that
/// fills them (`dictbuild` calls it too):
/// - `vi_fts` from `vi_senses` + `mt_senses` (when the pack has that table),
///   folded with `fold_vi`;
/// - `en_fts` (when the pack has it) from the English glosses in `senses`,
///   one row per gloss.
pub fn rebuild_fts(db: &Connection) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute("DELETE FROM vi_fts", [])?;
    {
        let mut ins = tx.prepare("INSERT INTO vi_fts(text, entry_id) VALUES (?1, ?2)")?;
        let mut tables = vec!["vi_senses"];
        if has_table(&tx, "mt_senses")? {
            tables.push("mt_senses");
        }
        for t in tables {
            let mut rows = tx.prepare(&format!(
                "SELECT gloss, entry_id FROM {t} ORDER BY entry_id, ord"
            ))?;
            let mut r = rows.query([])?;
            while let Some(row) = r.next()? {
                let gloss: String = row.get(0)?;
                let id: i64 = row.get(1)?;
                ins.execute(rusqlite::params![fold_vi(&gloss), id])?;
            }
        }
    }
    let en = has_table(&tx, "en_fts")?;
    if en {
        tx.execute("DELETE FROM en_fts", [])?;
        let mut rows = tx.prepare("SELECT entry_id, glosses FROM senses ORDER BY entry_id, ord")?;
        let mut ins = tx.prepare("INSERT INTO en_fts(text, entry_id) VALUES (?1, ?2)")?;
        let mut r = rows.query([])?;
        while let Some(row) = r.next()? {
            let id: i64 = row.get(0)?;
            let json: String = row.get(1)?;
            let glosses: Vec<String> = serde_json::from_str(&json).unwrap_or_else(|_| {
                eprintln!("[contentpack] senses.glosses của mục {id} không đọc được, bỏ qua khi dựng en_fts");
                Vec::new()
            });
            for g in glosses {
                ins.execute(rusqlite::params![g, id])?;
            }
        }
    }
    tx.commit()?;
    db.execute_batch("INSERT INTO vi_fts(vi_fts) VALUES ('optimize');")?;
    if en {
        db.execute_batch("INSERT INTO en_fts(en_fts) VALUES ('optimize');")?;
    }
    Ok(())
}

/// Applies a changeset to the database at `db_path` (a **copy**, never the one
/// in use) in one transaction, then rebuilds the FTS index. Any conflict aborts
/// and rolls back: the data was not the base the delta was made from.
pub fn apply_changeset(db_path: &Path, changeset: &[u8]) -> Result<()> {
    let db = Connection::open(db_path)?;
    db.execute_batch("BEGIN IMMEDIATE")?;
    let mut input = changeset;
    let applied = db.apply_strm(&mut input, None::<fn(&str) -> bool>, |_, _| {
        ConflictAction::SQLITE_CHANGESET_ABORT
    });
    if let Err(e) = applied {
        let _ = db.execute_batch("ROLLBACK");
        return Err(PackError::Mismatch(format!("delta does not apply: {e}")));
    }
    db.execute_batch("COMMIT")?;
    rebuild_fts(&db)?;
    Ok(())
}
