use std::time::{Duration, Instant};

use super::*;

const NOW: i64 = 1_800_000_000_000;

fn entry(src: &str, dst: &str) -> NewEntry {
    NewEntry {
        at_ms: NOW,
        source_text: src.into(),
        translation: dst.into(),
        source_lang: Lang::Ja,
        target_lang: Lang::Vi,
        model: "qwen3-4b".into(),
        region: Some("Phim".into()),
    }
}

fn store() -> (tempfile::TempDir, HistoryStore) {
    let d = tempfile::TempDir::new().unwrap();
    let s = HistoryStore::open(d.path().join("history"));
    (d, s)
}

fn all(s: &HistoryStore) -> Vec<HistoryEntry> {
    s.flush();
    s.search(&HistoryQuery {
        limit: Some(500),
        ..Default::default()
    })
    .unwrap()
    .entries
}

fn texts(s: &HistoryStore, q: HistoryQuery) -> Vec<String> {
    s.flush();
    s.search(&q)
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.source_text)
        .collect()
}

#[test]
fn ac_009_02_records_every_field_without_image() {
    let (_d, s) = store();
    s.record(entry("猫が好き", "Tôi thích mèo"), 90);
    let got = all(&s);
    assert_eq!(got.len(), 1);
    let e = &got[0];
    assert_eq!(e.at_ms, NOW);
    assert_eq!(e.source_text, "猫が好き");
    assert_eq!(e.translation, "Tôi thích mèo");
    assert_eq!(
        (e.source_lang.as_str(), e.target_lang.as_str()),
        ("ja", "vi")
    );
    assert_eq!(e.model, "qwen3-4b");
    assert_eq!(e.region.as_deref(), Some("Phim"));
    // Q1: no screenshot column / blob anywhere in the schema.
    let c = Connection::open(s.dir().join(DB_FILE)).unwrap();
    let blobs: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('entries') WHERE type = 'BLOB'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(blobs, 0);
}

#[test]
fn ac_009_02_exact_repeat_of_previous_line_is_not_stored() {
    let (_d, s) = store();
    s.record(entry("A line", "Một dòng"), 90);
    s.record(entry("A line", "Một dòng"), 90);
    s.record(entry("Other", "Khác"), 90);
    s.record(entry("A line", "Một dòng"), 90);
    let got: Vec<_> = all(&s).into_iter().map(|e| e.source_text).collect();
    assert_eq!(got, ["A line", "Other", "A line"]);
}

#[test]
fn ac_009_02_repeat_check_survives_restart() {
    let d = tempfile::TempDir::new().unwrap();
    {
        let s = HistoryStore::open(d.path());
        s.record(entry("Same", "Giống"), 90);
        s.flush();
    }
    let s = HistoryStore::open(d.path());
    s.record(entry("Same", "Giống"), 90);
    assert_eq!(all(&s).len(), 1);
}

#[test]
fn ac_009_02_nothing_on_disk_until_first_record() {
    let (_d, s) = store();
    assert!(all(&s).is_empty());
    assert_eq!(s.count().unwrap(), 0);
    assert!(files_in(&s.dir()).is_empty());
}

#[test]
fn ac_009_03_keeps_at_most_ten_thousand_newest() {
    let (_d, s) = store();
    {
        let mut db = s.shared.lock();
        db.conn(true).unwrap();
        let c = db.conn.as_ref().unwrap();
        let tx = c.unchecked_transaction().unwrap();
        for i in 0..MAX_ENTRIES {
            tx.execute(
                "INSERT INTO entries (at_ms, source_text, translation, source_lang, target_lang, model)
                 VALUES (?1, ?2, 'x', 'en', 'vi', 'm')",
                rusqlite::params![NOW, format!("line {i}")],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    s.record(entry("newest", "mới nhất"), 90);
    s.flush();
    assert_eq!(s.count().unwrap(), MAX_ENTRIES);
    let page = s
        .search(&HistoryQuery {
            text: "line 0".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(
        page.entries.iter().all(|e| e.source_text != "line 0"),
        "oldest dropped"
    );
    assert_eq!(all(&s)[0].source_text, "newest");
}

#[test]
fn ac_009_03_entries_older_than_retention_are_dropped() {
    let (_d, s) = store();
    let mut old = entry("old", "cũ");
    old.at_ms = NOW - 31 * DAY_MS;
    let mut recent = entry("recent", "mới");
    recent.at_ms = NOW - 29 * DAY_MS;
    s.record(old.clone(), 90);
    s.record(recent, 90);
    s.flush();
    assert_eq!(s.count().unwrap(), 2, "both within 90 days");
    s.record(entry("now", "bây giờ"), 30);
    let got: Vec<_> = all(&s).into_iter().map(|e| e.source_text).collect();
    assert_eq!(got, ["now", "recent"]);
    // Default retention is 90 days.
    assert_eq!(DEFAULT_RETENTION_DAYS, 90);
    s.prune_now(NOW + 29 * DAY_MS, 30).unwrap();
    assert_eq!(s.count().unwrap(), 1);
}

#[test]
fn ac_009_04_search_ignores_vietnamese_diacritics_and_case() {
    let (_d, s) = store();
    s.record(entry("cat", "Tôi thích con mèo đen"), 90);
    s.record(entry("dog", "Con chó vàng"), 90);
    for q in ["meo", "MÈO", "thich con", "den", "đen", "mèo đen"] {
        assert_eq!(
            texts(
                &s,
                HistoryQuery {
                    text: q.into(),
                    ..Default::default()
                }
            ),
            ["cat"],
            "{q}"
        );
    }
    // Short query (< 3 characters) still matches.
    assert_eq!(
        texts(
            &s,
            HistoryQuery {
                text: "ch".into(),
                ..Default::default()
            }
        ),
        ["dog", "cat"]
    );
    // LIKE wildcards and FTS syntax in the query are literal.
    for q in ["%", "_", "\"", "a\" OR \"b"] {
        assert!(
            texts(
                &s,
                HistoryQuery {
                    text: q.into(),
                    ..Default::default()
                }
            )
            .is_empty(),
            "{q}"
        );
    }
}

#[test]
fn ac_009_04_search_matches_japanese_substring_in_source() {
    let (_d, s) = store();
    s.record(entry("今日は猫が好きです", "Hôm nay"), 90);
    s.record(entry("犬", "Chó"), 90);
    // Voiced kana are not folded into plain ones (が ≠ か).
    s.record(entry("ハカ", "x"), 90);
    assert!(
        texts(
            &s,
            HistoryQuery {
                text: "パカ".into(),
                ..Default::default()
            }
        )
        .is_empty()
    );
    for q in ["猫が好き", "猫", "今日"] {
        assert_eq!(
            texts(
                &s,
                HistoryQuery {
                    text: q.into(),
                    ..Default::default()
                }
            ),
            ["今日は猫が好きです"],
            "{q}"
        );
    }
}

#[test]
fn ac_009_04_filters_by_date_and_language_pair() {
    let (_d, s) = store();
    let mut a = entry("en line", "x");
    a.source_lang = Lang::En;
    a.at_ms = NOW - 2 * DAY_MS;
    let mut b = entry("ja line", "y");
    b.at_ms = NOW - DAY_MS;
    let mut c = entry("ja to en", "z");
    c.target_lang = Lang::En;
    for e in [a, b, c] {
        s.record(e, 90);
    }
    let q = |f: &dyn Fn(&mut HistoryQuery)| {
        let mut q = HistoryQuery::default();
        f(&mut q);
        texts(&s, q)
    };
    assert_eq!(q(&|q| q.source_lang = Some(Lang::En)), ["en line"]);
    assert_eq!(
        q(&|q| {
            q.source_lang = Some(Lang::Ja);
            q.target_lang = Some(Lang::Vi)
        }),
        ["ja line"]
    );
    assert_eq!(
        q(&|q| {
            q.from_ms = Some(NOW - DAY_MS - 1);
            q.to_ms = Some(NOW)
        }),
        ["ja line"]
    );
}

#[test]
fn ac_009_04_paging_with_before_id() {
    let (_d, s) = store();
    for i in 0..5 {
        s.record(entry(&format!("l{i}"), "t"), 90);
    }
    s.flush();
    let p1 = s
        .search(&HistoryQuery {
            limit: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert!(p1.has_more);
    let p2 = s
        .search(&HistoryQuery {
            limit: Some(10),
            before_id: Some(p1.entries[1].id),
            ..Default::default()
        })
        .unwrap();
    assert!(!p2.has_more);
    let names: Vec<_> = p1
        .entries
        .iter()
        .chain(&p2.entries)
        .map(|e| e.source_text.as_str())
        .collect();
    assert_eq!(names, ["l4", "l3", "l2", "l1", "l0"]);
}

/// Fills `s` with `n` realistic subtitle lines in one transaction.
fn fill(s: &HistoryStore, n: i64) {
    let mut db = s.shared.lock();
    db.conn(true).unwrap();
    let c = db.conn.as_ref().unwrap();
    let tx = c.unchecked_transaction().unwrap();
    for i in 0..n {
        let src = format!("第{i}話 今日はとても良い天気ですね、散歩に行きましょう {i}");
        let dst = format!("Tập {i}: Hôm nay trời đẹp quá nhỉ, chúng ta đi dạo nhé số {i}");
        tx.execute(
            "INSERT INTO entries (at_ms, source_text, translation, source_lang, target_lang, model, region)
             VALUES (?1, ?2, ?3, 'ja', 'vi', 'qwen3-4b-2507-q4km', 'Phim')",
            rusqlite::params![NOW + i, src, dst],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO entries_fts (rowid, folded) VALUES (?1, ?2)",
            rusqlite::params![
                tx.last_insert_rowid(),
                format!("{}\n{}", fold(&src), fold(&dst))
            ],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

#[test]
fn ac_009_04_search_ten_thousand_entries_within_200ms() {
    let (_d, s) = store();
    fill(&s, MAX_ENTRIES);
    for q in ["di dao nhe so 9999", "散歩", "tap 5", "zzz không có"] {
        let start = Instant::now();
        let page = s
            .search(&HistoryQuery {
                text: q.into(),
                ..Default::default()
            })
            .unwrap();
        let took = start.elapsed();
        assert!(took < Duration::from_millis(200), "{q}: {took:?}");
        if q.starts_with("di dao") {
            assert_eq!(page.entries.len(), 1);
        }
    }
}

#[test]
fn nfr_009_01_ten_thousand_entries_fit_in_10mb() {
    let (_d, s) = store();
    fill(&s, MAX_ENTRIES);
    {
        let db = s.shared.lock();
        db.conn
            .as_ref()
            .unwrap()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
    }
    let size: u64 = files_in(&s.dir())
        .iter()
        .map(|p| std::fs::metadata(p).unwrap().len())
        .sum();
    assert!(size <= 10 * 1024 * 1024, "{size} bytes");
}

#[test]
fn ac_009_06_clear_removes_database_and_wal_from_disk() {
    let (_d, s) = store();
    s.record(entry("secret line", "dòng bí mật"), 90);
    s.flush();
    let dir = s.dir();
    assert!(dir.join(DB_FILE).exists());
    assert!(
        files_in(&dir)
            .iter()
            .any(|p| p.to_string_lossy().ends_with("-wal")),
        "WAL mode in use"
    );
    s.clear().unwrap();
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
    assert!(all(&s).is_empty());
    // Usable again afterwards.
    s.record(entry("after", "sau"), 90);
    assert_eq!(all(&s).len(), 1);
}

#[test]
fn ac_009_06_write_racing_turn_off_does_not_recreate_file() {
    let (_d, s) = store();
    let held = s.shared.lock();
    // Queued with the current generation, then history is turned off.
    s.record(entry("late", "muộn"), 90);
    s.shared.enabled.store(false, Ordering::SeqCst);
    drop(held);
    s.flush();
    assert!(files_in(&s.dir()).is_empty());
    s.set_enabled(true).unwrap();
    s.record(entry("on", "bật"), 90);
    assert_eq!(all(&s).len(), 1);
    s.set_enabled(false).unwrap();
    assert!(files_in(&s.dir()).is_empty());
}

#[test]
fn ac_009_06_writes_queued_before_clear_are_dropped() {
    let (_d, s) = store();
    let held = s.shared.lock();
    s.record(entry("queued", "đang chờ"), 90);
    // Simulate `clear` winning the race while the writer waits for the lock.
    s.shared.generation.fetch_add(1, Ordering::SeqCst);
    drop(held);
    s.flush();
    assert!(files_in(&s.dir()).is_empty());
}

#[test]
fn ac_009_06_delete_single_entry() {
    let (_d, s) = store();
    s.record(entry("a", "1"), 90);
    s.record(entry("b", "2"), 90);
    let id = all(&s)[0].id;
    s.delete(id).unwrap();
    let got: Vec<_> = all(&s).into_iter().map(|e| e.source_text).collect();
    assert_eq!(got, ["a"]);
    assert!(
        texts(
            &s,
            HistoryQuery {
                text: "b".into(),
                ..Default::default()
            }
        )
        .is_empty(),
        "FTS row removed too"
    );
}

#[test]
fn nfr_009_02_record_never_waits_for_the_disk() {
    let (_d, s) = store();
    // Hold the database lock as if a slow write / search were running.
    let held = s.shared.lock();
    let start = Instant::now();
    for i in 0..100 {
        s.record(entry(&format!("line {i}"), "x"), 90);
    }
    assert!(start.elapsed() < Duration::from_millis(500));
    drop(held);
    assert_eq!(all(&s).len(), 100);
}
