//! SPEC-042 AC-042-51 / AC-042-52: the two full-text indexes and what they do
//! to the changeset and the content hash.

use flashtrans_contentpack::{content_hash, make_changeset, rebuild_fts};
use rusqlite::Connection;

const SCHEMA: &str = "
    CREATE TABLE meta_sources(id TEXT, name TEXT, version TEXT, url TEXT, sha256 TEXT);
    CREATE TABLE senses(entry_id INTEGER, ord INTEGER, glosses TEXT, PRIMARY KEY(entry_id, ord));
    CREATE TABLE vi_senses(entry_id INTEGER, ord INTEGER, gloss TEXT, PRIMARY KEY(entry_id, ord));
    CREATE TABLE mt_senses(entry_id INTEGER, ord INTEGER, gloss TEXT, PRIMARY KEY(entry_id, ord));
    CREATE VIRTUAL TABLE vi_fts USING fts5(text, entry_id UNINDEXED, tokenize = 'unicode61 remove_diacritics 2');
    CREATE VIRTUAL TABLE en_fts USING fts5(text, entry_id UNINDEXED, tokenize = 'porter unicode61');
    INSERT INTO senses VALUES (1, 0, '[\"study\",\"diligence\"]');
    INSERT INTO vi_senses VALUES (1, 0, 'Sự học');
    INSERT INTO mt_senses VALUES (2, 0, 'học tập');";

fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn fresh() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(SCHEMA).unwrap();
    rebuild_fts(&db).unwrap();
    db
}

#[test]
fn ac_042_51_rebuild_fills_vi_from_wiktionary_and_mt_and_en_from_senses() {
    let db = fresh();
    assert_eq!(count(&db, "SELECT count(*) FROM vi_fts"), 2);
    assert_eq!(
        count(
            &db,
            "SELECT entry_id FROM vi_fts WHERE vi_fts MATCH 'hoc tap'"
        ),
        2
    );
    assert_eq!(
        count(
            &db,
            "SELECT entry_id FROM en_fts WHERE en_fts MATCH 'studying'"
        ),
        1,
        "porter stemming"
    );
}

#[test]
fn ac_042_52_hash_ignores_fts_and_survives_a_rebuild() {
    let db = fresh();
    let before = content_hash(&db).unwrap();
    db.execute_batch("DELETE FROM vi_fts; DELETE FROM en_fts;")
        .unwrap();
    assert_eq!(content_hash(&db).unwrap(), before);
    rebuild_fts(&db).unwrap();
    assert_eq!(content_hash(&db).unwrap(), before);
}

#[test]
fn ac_042_52_hash_covers_mt_tables_and_skips_missing_ones() {
    let db = fresh();
    let with = content_hash(&db).unwrap();
    db.execute("UPDATE mt_senses SET gloss = 'khác'", [])
        .unwrap();
    assert_ne!(content_hash(&db).unwrap(), with);
    // An older pack without the table hashes without it.
    let old = Connection::open_in_memory().unwrap();
    old.execute_batch(
        "CREATE TABLE meta_sources(id TEXT, name TEXT, version TEXT, url TEXT, sha256 TEXT);",
    )
    .unwrap();
    assert!(content_hash(&old).unwrap().starts_with("sha256:"));
}

#[test]
fn ac_042_52_changeset_ignores_fts_shadow_tables() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.sqlite"), dir.path().join("b.sqlite"));
    for p in [&a, &b] {
        let db = Connection::open(p).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        rebuild_fts(&db).unwrap();
    }
    Connection::open(&b)
        .unwrap()
        .execute("INSERT INTO mt_senses VALUES (3, 0, 'mới')", [])
        .unwrap();
    // Only the new data row, never the FTS shadow tables (tables that differ).
    let cs = make_changeset(&a, &b).unwrap();
    assert!(!cs.is_empty());
    let text = String::from_utf8_lossy(&cs);
    assert!(text.contains("mt_senses"));
    assert!(!text.contains("en_fts") && !text.contains("vi_fts"));
}
