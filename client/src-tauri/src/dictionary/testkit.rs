//! Test helpers: the fixture pack (the snapshot of `contract/contentpack/out`, built by the server
//! and unpacked once per test binary — SPEC-024), a fixed locator and an event collector.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::explain::Llm;
use super::explain::fake::FakeLlm;
use super::rewrite::RewriteEvent;
use super::user_data::UserData;
use super::{Dictionary, ExplainEvent, ExplainSink, PackLocator};

static PACK: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();

/// The server-built sample snapshot (version 2026.11.0).
pub fn contract_snapshot() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/contentpack/out/full-2026.11.0.tar.zst")
}

/// Directory of the fixture pack (unpacked on first use).
pub fn fixture_pack() -> PathBuf {
    PACK.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("ja-dict");
        flashtrans_contentpack::unpack_tar_zst(&contract_snapshot(), &out).unwrap();
        (tmp, out)
    })
    .1
    .clone()
}

static OLD: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();

/// The fixture pack as it was before SPEC-042: no `mt_senses`, `mt_kanji`,
/// `en_fts` (AC-042-34).
pub fn old_schema_pack() -> PathBuf {
    OLD.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("ja-dict-old");
        flashtrans_contentpack::link_or_copy_tree(&fixture_pack(), &out, &["dict.sqlite"]).unwrap();
        let db = rusqlite::Connection::open(out.join("dict.sqlite")).unwrap();
        db.execute_batch("DROP TABLE mt_senses; DROP TABLE mt_kanji; DROP TABLE en_fts;")
            .unwrap();
        (tmp, out)
    })
    .1
    .clone()
}

pub struct FixedLocator {
    pub dir: Mutex<Option<PathBuf>>,
    pub catalog: Option<(String, u64)>,
}

impl PackLocator for FixedLocator {
    fn pack_dir(&self) -> Option<PathBuf> {
        self.dir.lock().unwrap().clone()
    }
    fn catalog_pack(&self) -> Option<(String, u64)> {
        self.catalog.clone()
    }
}

#[derive(Default)]
pub struct Events(pub Mutex<Vec<ExplainEvent>>, pub Mutex<Vec<RewriteEvent>>);

impl ExplainSink for Events {
    fn emit(&self, ev: &ExplainEvent) {
        self.0.lock().unwrap().push(ev.clone());
    }

    fn emit_rewrite(&self, ev: &RewriteEvent) {
        self.1.lock().unwrap().push(ev.clone());
    }
}

impl Events {
    pub fn all(&self) -> Vec<ExplainEvent> {
        self.0.lock().unwrap().clone()
    }

    /// `dict://rewrite` events (SPEC-041).
    pub fn rewrites(&self) -> Vec<RewriteEvent> {
        self.1.lock().unwrap().clone()
    }
}

pub struct Kit {
    pub dict: Arc<Dictionary>,
    pub llm: Arc<FakeLlm>,
    pub events: Arc<Events>,
    pub locator: Arc<FixedLocator>,
    pub _user_dir: tempfile::TempDir,
}

/// A dictionary on the fixture pack with a scripted model.
pub fn kit(llm: Arc<FakeLlm>) -> Kit {
    kit_at(llm, Some(fixture_pack()))
}

pub fn kit_at(llm: Arc<FakeLlm>, pack: Option<PathBuf>) -> Kit {
    let user_dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Events::default());
    let locator = Arc::new(FixedLocator {
        dir: Mutex::new(pack),
        catalog: Some(("ja-dict".into(), 98_000_000)),
    });
    let dict = Arc::new(Dictionary::new(
        locator.clone(),
        UserData::open(&user_dir.path().join("dictionary")).unwrap(),
        llm.clone() as Arc<dyn Llm>,
        events.clone(),
    ));
    Kit {
        dict,
        llm,
        events,
        locator,
        _user_dir: user_dir,
    }
}
