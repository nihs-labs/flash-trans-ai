//! Engine level tests of the on-disk translation memory (SPEC-037 §4.1, §4.4).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::translate::disk_cache::tests::FakeStore;
use crate::translate::disk_cache::{
    CodeLog, DiskStore, GET_TIMEOUT, SqliteStore, SystemClock, TranslationVault,
};
use crate::translate::glossary::GlossaryEntry;
use crate::translate::llama::fake::{Behaviour, FakeHost};

struct Cfg {
    model_id: Mutex<String>,
    sha: Mutex<String>,
    enabled: AtomicBool,
    model: std::path::PathBuf,
}

impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(SidecarConfig {
            model_id: self.model_id.lock().unwrap().clone(),
            prompt_family: None,
            model_path: self.model.clone(),
            threads: 2,
            threads_setting: 2,
            ctx_size: 65536,
            compute: crate::compute::ComputeDevice::Cpu,
        })
    }
    fn model_sha256(&self) -> String {
        self.sha.lock().unwrap().clone()
    }
    fn disk_cache_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }
}

struct Fx {
    data: std::path::PathBuf,
    _keep: Option<tempfile::TempDir>,
    host: Arc<FakeHost>,
    engine: Engine,
    cfg: Arc<Cfg>,
    /// The real store (when the fixture uses one).
    store: Option<Arc<SqliteStore>>,
}

fn pieces(text: &str) -> Behaviour {
    Behaviour {
        pieces: vec![text.to_string()],
        ..Default::default()
    }
}

fn build(data: &Path, b: Behaviour, store: Option<Arc<dyn DiskStore>>) -> Fx {
    let model = data.join("model.gguf");
    std::fs::write(&model, b"gguf").unwrap();
    let host = FakeHost::new(b);
    let sidecar = Sidecar::new(
        host.clone(),
        std::path::PathBuf::from("llama-server"),
        data.join("pid"),
    );
    let cfg = Arc::new(Cfg {
        model_id: Mutex::new("qwen3-4b-2507-q4km".into()),
        sha: Mutex::new("sha-1".into()),
        enabled: AtomicBool::new(true),
        model,
    });
    let dir = data.join("translation-cache");
    let (vault, sqlite) = match store {
        Some(s) => (
            TranslationVault::with_store(dir, s, CodeLog::new(|_| {})),
            None,
        ),
        None => {
            let s = Arc::new(SqliteStore::new(
                dir.clone(),
                Arc::new(SystemClock),
                CodeLog::new(|_| {}),
            ));
            (
                TranslationVault::with_store(dir, s.clone(), CodeLog::new(|_| {})),
                Some(s),
            )
        }
    };
    let engine = Engine::new(
        sidecar,
        cfg.clone(),
        Arc::new(ContextStore::open(data.join("ctx.json"))),
        Arc::new(GlossaryStore::open(data.join("glossary.json"))),
    )
    .with_vault(vault.clone());
    // A loaded test machine is not a miss; the two latency tests put the real ceiling back.
    vault.set_get_timeout(Duration::from_secs(5));
    Fx {
        data: data.to_path_buf(),
        _keep: None,
        host,
        engine,
        cfg,
        store: sqlite,
    }
}

fn fx(b: Behaviour) -> Fx {
    let d = tempfile::TempDir::new().unwrap();
    let mut f = build(d.path(), b, None);
    f._keep = Some(d);
    f
}

fn fx_fake(b: Behaviour) -> (Fx, Arc<FakeStore>) {
    let d = tempfile::TempDir::new().unwrap();
    let fake = Arc::new(FakeStore::default());
    let mut f = build(d.path(), b, Some(fake.clone()));
    f._keep = Some(d);
    (f, fake)
}

fn job(text: &str) -> Job {
    Job {
        id: 1,
        text: text.into(),
        source: Lang::Ja,
        target: Lang::Vi,
        previous: vec![],
    }
}

async fn run(f: &Fx, j: &Job) -> Done {
    struct Quiet;
    impl ChunkSink for Quiet {
        fn chunk(&self, _: u64, _: &str) {}
    }
    f.engine
        .translate(j, &CancellationToken::new(), &Quiet)
        .await
        .unwrap()
        .unwrap()
}

fn model_calls(f: &Fx) -> usize {
    f.host.bodies.lock().unwrap().len()
}

fn flush(f: &Fx) {
    if let Some(s) = &f.store {
        s.flush();
    }
}

fn rows(f: &Fx) -> i64 {
    flush(f);
    let db = f.data.join("translation-cache").join("cache.db");
    if !db.exists() {
        return 0;
    }
    rusqlite::Connection::open(db)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))
        .unwrap()
}

// ------------------------------------------------------------ 4.1

#[tokio::test]
async fn ac_037_01_a_sentence_from_the_last_session_needs_no_model() {
    let first = fx(pieces("Xin chào"));
    run(&first, &job("こんにちは")).await;
    flush(&first);
    // "Reopen the app": a new engine (empty RAM, new fake model) on the same folder.
    let second = build(&first.data, pieces("KHÔNG GỌI"), None);
    let d = run(&second, &job("こんにちは")).await;
    assert!(d.cached && !d.suspicious);
    assert_eq!(d.text, "Xin chào");
    assert_eq!(second.host.spawn_count(), 0, "the model never started");
}

#[tokio::test]
async fn ac_037_02_the_next_lookup_is_served_from_ram_not_the_disk() {
    let first = fx(pieces("Xin chào"));
    run(&first, &job("こんにちは")).await;
    flush(&first);
    let second = build(&first.data, pieces("x"), None);
    run(&second, &job("こんにちは")).await; // from disk
    let ops = second.store.as_ref().unwrap().ops();
    let d = run(&second, &job("こんにちは")).await;
    assert!(d.cached);
    assert_eq!(
        second.store.as_ref().unwrap().ops(),
        ops,
        "no new disk read"
    );
}

#[tokio::test]
async fn ac_037_03_a_new_sentence_calls_the_model_once_and_is_written() {
    let f = fx(pieces("Lưu"));
    run(&f, &job("保存")).await;
    assert_eq!(model_calls(&f), 1);
    assert_eq!(rows(&f), 1);
}

#[tokio::test]
async fn ac_037_04_a_second_engine_on_the_same_folder_gives_the_same_text() {
    let a = fx(pieces("Lưu"));
    let first = run(&a, &job("保存")).await;
    flush(&a);
    let data = a.data.clone();
    let b = build(&data, pieces("khác"), None);
    let second = run(&b, &job("保存")).await;
    assert!(second.cached);
    assert_eq!(second.text, first.text);
    assert_eq!(b.host.spawn_count(), 0);
}

#[tokio::test]
async fn ac_037_05_a_change_in_any_key_part_misses_the_disk() {
    let f = fx(pieces("Lưu"));
    run(&f, &job("保存")).await;
    flush(&f);
    let mut calls = model_calls(&f);

    // Whitespace only: still a hit.
    let d = run(&f, &job("  保存 ")).await;
    assert!(d.cached);
    assert_eq!(model_calls(&f), calls);

    // Each case changes ONE part, calls the model, and is undone afterwards.
    type Case = (&'static str, Box<dyn Fn(&Fx, &mut Job)>, Box<dyn Fn(&Fx)>);
    let cases: Vec<Case> = vec![
        (
            "text",
            Box::new(|_, j| j.text = "削除".into()),
            Box::new(|_| {}),
        ),
        (
            "source",
            Box::new(|_, j| j.source = Lang::En),
            Box::new(|_| {}),
        ),
        (
            "target",
            Box::new(|_, j| j.target = Lang::En),
            Box::new(|_| {}),
        ),
        (
            "model id",
            Box::new(|f, _| *f.cfg.model_id.lock().unwrap() = "qwen3-8b".into()),
            Box::new(|f| *f.cfg.model_id.lock().unwrap() = "qwen3-4b-2507-q4km".into()),
        ),
        (
            "model sha256",
            Box::new(|f, _| *f.cfg.sha.lock().unwrap() = "sha-2".into()),
            Box::new(|f| *f.cfg.sha.lock().unwrap() = "sha-1".into()),
        ),
        (
            "prompt version",
            Box::new(|f, _| f.engine.set_prompt_version(PROMPT_KEY + 1)),
            Box::new(|f| f.engine.set_prompt_version(PROMPT_KEY)),
        ),
        (
            "context",
            Box::new(|f, _| {
                f.engine.context.set("Màn hình quản lý kho").unwrap();
            }),
            Box::new(|f| {
                f.engine.context.set("").unwrap();
            }),
        ),
        (
            "glossary version",
            Box::new(|f, _| {
                f.engine
                    .glossary
                    .upsert(GlossaryEntry {
                        id: 0,
                        source: "在庫".into(),
                        target: "Tồn kho".into(),
                        note: String::new(),
                        enabled: true,
                    })
                    .unwrap();
            }),
            Box::new(|_| {}),
        ),
    ];
    for (name, change, undo) in cases {
        let mut j = job("保存");
        change(&f, &mut j);
        let d = run(&f, &j).await;
        assert!(!d.cached, "{name}: must miss");
        calls += 1;
        assert_eq!(model_calls(&f), calls, "{name}: the model ran");
        undo(&f);
        flush(&f);
        // The glossary change cannot be undone (version only grows): rebuild the base entry.
        if name == "glossary version" {
            break;
        }
    }
}

#[tokio::test]
async fn ac_037_06_translategemma_ignores_the_user_context_on_disk_too() {
    let f = fx(pieces("Lưu"));
    *f.cfg.model_id.lock().unwrap() = "translategemma-4b-it-q4".into();
    run(&f, &job("保存")).await;
    flush(&f);
    f.engine.context.set("Ngữ cảnh khác").unwrap();
    // A fresh engine has an empty RAM tier, so only the disk can answer.
    let g = build(&f.data, pieces("khác"), None);
    *g.cfg.model_id.lock().unwrap() = "translategemma-4b-it-q4".into();
    g.engine.context.set("Ngữ cảnh khác").unwrap();
    let d = run(&g, &job("保存")).await;
    assert!(d.cached, "context is not part of the key for this family");
    assert_eq!(g.host.spawn_count(), 0);
}

#[tokio::test]
async fn ac_037_07_a_suspicious_result_is_not_written() {
    let f = fx(pieces("   "));
    let d = run(&f, &job("保存")).await;
    assert!(d.suspicious);
    assert_eq!(rows(&f), 0);
}

#[tokio::test]
async fn ac_037_08_a_cancelled_job_is_not_written() {
    let f = fx(Behaviour {
        pieces: (0..20).map(|i| format!("w{i} ")).collect(),
        delay: Duration::from_millis(20),
        ..Default::default()
    });
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        c2.cancel();
    });
    struct Quiet;
    impl ChunkSink for Quiet {
        fn chunk(&self, _: u64, _: &str) {}
    }
    let r = f
        .engine
        .translate(&job("保存"), &cancel, &Quiet)
        .await
        .unwrap();
    assert!(r.is_none(), "cancelled");
    assert_eq!(rows(&f), 0);
}

#[tokio::test]
async fn ac_037_09_the_same_language_never_touches_the_disk() {
    let f = fx(pieces("x"));
    let mut j = job("Xin chào");
    j.source = Lang::Vi;
    let d = run(&f, &j).await;
    assert!(d.note.is_some());
    assert_eq!(f.store.as_ref().unwrap().ops(), 0);
    assert_eq!(rows(&f), 0);
    assert!(
        !f.data.join("translation-cache").exists(),
        "nothing created for it"
    );
}

#[tokio::test]
async fn ac_037_10_forget_deletes_the_disk_entry_under_all_three_sources() {
    let (f, fake) = fx_fake(pieces("Lưu"));
    run(&f, &job("保存")).await;
    assert_eq!(fake.rows.lock().unwrap().len(), 1);
    f.engine.forget("保存", Lang::Vi);
    let vault = f.engine.vault().unwrap();
    let key = |source| EntryKey {
        text: "保存".into(),
        source,
        target: Lang::Vi,
        engine: "local:qwen3-4b-2507-q4km".into(),
        model_sha256: "sha-1".into(),
        prompt_version: PROMPT_KEY,
        context: String::new(),
        glossary_version: f.engine.glossary.version(),
    };
    let deleted = fake.deletes.lock().unwrap().clone();
    for s in Lang::ALL {
        assert!(
            deleted.contains(&vault.id_for(&key(s)).unwrap()),
            "source {s}"
        );
    }
    assert!(fake.rows.lock().unwrap().is_empty());
    // The next request is a full miss and writes the new text over it.
    let calls = model_calls(&f);
    let d = run(&f, &job("保存")).await;
    assert!(!d.cached);
    assert_eq!(model_calls(&f), calls + 1);
    assert_eq!(fake.rows.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn ac_037_11_a_paused_disk_does_not_stop_the_translation() {
    // Functional half (the timing of the write path is in disk_cache/tests.rs).
    let f = fx(pieces("Lưu"));
    run(&f, &job("warm up")).await;
    flush(&f);
    f.engine.vault().unwrap().set_get_timeout(GET_TIMEOUT);
    f.store.as_ref().unwrap().set_paused(true);
    let d = run(&f, &job("保存")).await;
    f.store.as_ref().unwrap().set_paused(false);
    assert!(!d.cached);
    assert_eq!(d.text, "Lưu");
}

#[tokio::test]
async fn ac_037_12_a_slow_read_is_a_miss_and_the_model_answers() {
    // Functional half (the 20 ms ceiling itself is timed in disk_cache/tests.rs).
    let (f, fake) = fx_fake(pieces("Lưu"));
    run(&f, &job("warm up")).await;
    f.engine.vault().unwrap().set_get_timeout(GET_TIMEOUT);
    *fake.get_delay.lock().unwrap() = Duration::from_millis(200);
    let calls = model_calls(&f);
    let d = run(&f, &job("保存")).await;
    assert!(!d.cached);
    assert_eq!(model_calls(&f), calls + 1, "the late answer was ignored");
}

#[tokio::test]
async fn ac_037_14_a_translation_over_16_kib_stays_in_ram_only() {
    let f = fx(pieces(&"あ".repeat(6000)));
    let src = "い".repeat(1500);
    let d = run(&f, &job(&src)).await;
    assert!(d.text.len() > 16 * 1024 && !d.suspicious);
    assert_eq!(rows(&f), 0);
    let again = run(&f, &job(&src)).await;
    assert!(again.cached, "RAM tier still has it");
}

// ------------------------------------------------------------ 4.4

#[tokio::test]
async fn ac_037_51_switched_off_the_disk_is_never_touched() {
    let f = fx(pieces("Lưu"));
    f.cfg.enabled.store(false, Ordering::SeqCst);
    for i in 0..5 {
        run(&f, &job(&format!("文{i}"))).await;
    }
    assert_eq!(f.store.as_ref().unwrap().ops(), 0);
    assert!(!f.data.join("translation-cache").exists());
    assert_eq!(f.engine.disk_state(), CacheState::Off);
}

#[tokio::test]
async fn ac_037_52_switching_off_keeps_the_files_and_stops_reading() {
    let f = fx(pieces("Lưu"));
    for i in 0..10 {
        run(&f, &job(&format!("文{i}"))).await;
    }
    assert_eq!(rows(&f), 10);
    f.cfg.enabled.store(false, Ordering::SeqCst);
    let g = build(&f.data, pieces("mới"), None);
    g.cfg.enabled.store(false, Ordering::SeqCst);
    let d = run(&g, &job("文3")).await;
    assert!(!d.cached, "off: the model answers");
    assert_eq!(g.host.bodies.lock().unwrap().len(), 1);
    assert_eq!(g.store.as_ref().unwrap().ops(), 0, "no disk read");
    assert_eq!(rows(&f), 10, "the files stay");
    assert_eq!(g.engine.disk_state(), CacheState::Off);

    // AC-037-53: on again, the entry is found.
    g.cfg.enabled.store(true, Ordering::SeqCst);
    let h = build(&f.data, pieces("khác"), None);
    let d = run(&h, &job("文3")).await;
    assert!(d.cached);
    assert_eq!(h.host.spawn_count(), 0);
}

#[tokio::test]
async fn ac_037_57_clear_empties_ram_disk_and_the_key() {
    let f = fx(pieces("Lưu"));
    for i in 0..10 {
        run(&f, &job(&format!("文{i}"))).await;
    }
    assert_eq!(rows(&f), 10);
    let key_path = f.data.join("translation-cache").join("key");
    let old_key = std::fs::read(&key_path).unwrap();
    assert_eq!(f.engine.cache().len(), 10);
    f.engine.clear_memory();
    for name in ["cache.db", "cache.db-wal", "cache.db-shm", "key"] {
        assert!(
            !f.data.join("translation-cache").join(name).exists(),
            "{name}"
        );
    }
    assert!(f.engine.cache().is_empty());
    assert_eq!(f.engine.vault().unwrap().bytes(), 0);
    let calls = model_calls(&f);
    let d = run(&f, &job("文1")).await;
    assert!(!d.cached);
    assert_eq!(model_calls(&f), calls + 1);
    flush(&f);
    assert_ne!(std::fs::read(&key_path).unwrap(), old_key, "a new key");
}

#[tokio::test]
async fn ac_037_58_clear_drops_the_writes_still_waiting() {
    let f = fx(pieces("Lưu"));
    run(&f, &job("warm up")).await;
    flush(&f);
    f.engine.vault().unwrap().set_get_timeout(GET_TIMEOUT);
    let s = f.store.as_ref().unwrap();
    s.set_paused(true);
    for i in 0..50 {
        run(&f, &job(&format!("文{i}"))).await;
    }
    s.set_paused(false);
    f.engine.clear_memory();
    assert_eq!(rows(&f), 0, "the new database has no rows");
}

#[tokio::test]
async fn tcache_stats_report_off_ok_and_size() {
    let f = fx(pieces("Lưu"));
    assert_eq!(f.engine.disk_state(), CacheState::Ok);
    run(&f, &job("保存")).await;
    flush(&f);
    assert!(f.engine.vault().unwrap().bytes() > 0);
    f.cfg.enabled.store(false, Ordering::SeqCst);
    assert_eq!(f.engine.disk_state(), CacheState::Off);
}

#[test]
#[ignore = "waits for SPEC-029 (engine remote:…) to be coded"]
fn ac_037_61_remote_engine_writes_nothing_to_disk() {}
