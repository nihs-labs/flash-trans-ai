//! Benchmarks on the REAL dictionary pack (SPEC-014 §7: nightly job, not in
//! `test:all`). Build the pack first, then:
//!
//! ```text
//! (in server/)  cargo run -p dictbuild --release -- --version 2026.11.0 --out target/dict-pack
//! (in client/)  FLASHTRANS_DICT_PACK=<server>/target/dict-pack \
//!   cargo test --release --test dictionary_real -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use flashtrans_ai_lib::dictionary::explain::{BoxFut, Llm};
use flashtrans_ai_lib::dictionary::user_data::UserData;
use flashtrans_ai_lib::dictionary::{
    Dictionary, ExplainEvent, ExplainSink, MeaningLang, PackLocator,
};
use flashtrans_ai_lib::translate::llama::StreamEnd;
use flashtrans_ai_lib::translate::prompt::ChatPayload;
use tokio_util::sync::CancellationToken;

struct Real(PathBuf);
impl PackLocator for Real {
    fn pack_dir(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn catalog_pack(&self) -> Option<(String, u64)> {
        None
    }
}

struct NoLlm;
impl Llm for NoLlm {
    fn model_id(&self) -> Option<String> {
        None
    }
    fn stream<'a>(
        &'a self,
        _: ChatPayload,
        _: u32,
        _: &'a CancellationToken,
        _: &'a mut (dyn FnMut(&str) + Send),
    ) -> BoxFut<'a, flashtrans_ai_lib::error::Result<StreamEnd>> {
        Box::pin(async { Ok(StreamEnd::Cancelled) })
    }
}

struct NoSink;
impl ExplainSink for NoSink {
    fn emit(&self, _: &ExplainEvent) {}
}

fn dict() -> (Dictionary, tempfile::TempDir) {
    // SPEC-024: the pack is built in server/ (`dictbuild`); this test only reads it.
    let dir = PathBuf::from(std::env::var("FLASHTRANS_DICT_PACK").expect(
        "set FLASHTRANS_DICT_PACK to a pack built in server/ (cargo run -p dictbuild --release …)",
    ));
    let tmp = tempfile::tempdir().unwrap();
    let d = Dictionary::new(
        Arc::new(Real(dir)),
        UserData::open(tmp.path()).unwrap(),
        Arc::new(NoLlm),
        Arc::new(NoSink),
    );
    (d, tmp)
}

fn p95(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[(v.len() * 95 / 100).min(v.len() - 1)]
}

#[test]
#[ignore = "needs the real pack (FLASHTRANS_DICT_PACK)"]
fn ac_014_06_type_ahead_p95_under_50ms_on_full_pack() {
    let (d, _tmp) = dict();
    let t = Instant::now();
    d.search("a", 20, MeaningLang::Vi).unwrap();
    println!("pack open: {:?}", t.elapsed());
    // Every prefix of what a learner types, in all supported scripts.
    let queries = [
        "benkyou",
        "taberu",
        "nihongo",
        "hoc tap",
        "học tập",
        "べんきょう",
        "勉強",
        "食べた",
        "勉強しています",
        "ありがとう",
        "gakkou",
        "tiếng nhật",
    ];
    let mut times = Vec::new();
    for q in queries {
        let chars: Vec<char> = q.chars().collect();
        for n in 1..=chars.len() {
            let prefix: String = chars[..n].iter().collect();
            let t = Instant::now();
            d.search(&prefix, 20, MeaningLang::Vi).unwrap();
            times.push(t.elapsed());
        }
    }
    let p = p95(times.clone());
    println!(
        "{} lookups, p95 = {p:?}, max = {:?}",
        times.len(),
        times.iter().max().unwrap()
    );
    for q in ["勉強", "べんきょう", "benkyou", "benkyō"] {
        assert_eq!(
            d.search(q, 5, MeaningLang::Vi).unwrap().hits[0].headword,
            "勉強",
            "{q}"
        );
    }
    assert!(p <= Duration::from_millis(50), "p95 {p:?}");
}

/// SPEC-042 AC-042-33 / NFR-042-01: typing stays under 50 ms p95 in both
/// meaning languages, on the pack that has `mt_senses` and `en_fts`.
#[test]
#[ignore = "needs the real pack (FLASHTRANS_DICT_PACK)"]
fn ac_042_33_type_ahead_p95_under_50ms_in_both_meaning_languages() {
    let (d, _tmp) = dict();
    d.search("a", 20, MeaningLang::En).unwrap();
    let queries = [
        "study",
        "diligence",
        "teacher",
        "kanji",
        "benkyou",
        "hoc tap",
        "học tập",
        "giáo viên",
        "to eat",
        "xyzzy",
    ];
    for lang in [MeaningLang::Vi, MeaningLang::En] {
        let mut times = Vec::new();
        for q in queries {
            let chars: Vec<char> = q.chars().collect();
            for n in 1..=chars.len() {
                let prefix: String = chars[..n].iter().collect();
                let t = Instant::now();
                d.search(&prefix, 20, lang).unwrap();
                times.push(t.elapsed());
            }
        }
        let p = p95(times.clone());
        println!(
            "{lang:?}: {} lookups, p95 = {p:?}, max = {:?}",
            times.len(),
            times.iter().max().unwrap()
        );
        assert!(p <= Duration::from_millis(50), "{lang:?} p95 {p:?}");
    }
    let r = d.search("study", 5, MeaningLang::En).unwrap();
    assert!(!r.hits.is_empty() && r.en_search_supported);
}

#[test]
#[ignore = "needs the real pack (FLASHTRANS_DICT_PACK)"]
fn nfr_014_03_tokenize_100_chars_under_30ms_on_full_pack() {
    let (d, _tmp) = dict();
    d.analyze("始め", MeaningLang::Vi).unwrap();
    let text = "毎日日本語を勉強しています。昨日は友達と一緒に東京へ行って、美味しいラーメンを食べました。来週から新しい仕事が始まるので、少し緊張していますが、頑張りたいと思います。";
    let text: String = text.chars().cycle().take(100).collect();
    let mut times = Vec::new();
    for _ in 0..50 {
        let t = Instant::now();
        let a = d.analyze(&text, MeaningLang::Vi).unwrap();
        times.push(t.elapsed());
        assert!(!a.tokens.is_empty());
    }
    let p = p95(times);
    let a = d
        .analyze("毎日日本語を勉強しています。", MeaningLang::Vi)
        .unwrap();
    let s: Vec<String> = a
        .tokens
        .iter()
        .map(|t| format!("{}[{}|{}|{}]", t.surface, t.reading, t.base, t.hanviet))
        .collect();
    println!("p95 = {p:?}\n{}", s.join(" "));
    assert!(p <= Duration::from_millis(30), "p95 {p:?}");
}

/// Dumps real responses for a visual check of the UI (`DICT_DUMP=<file>`).
#[test]
#[ignore = "needs the real pack; writes a JSON file for UI review"]
fn dump_ui_samples() {
    let (d, _tmp) = dict();
    let search = d.search("benkyou", 30, MeaningLang::Vi).unwrap();
    let id = search.hits[0].id;
    let entry = d.entry(id).unwrap();
    let kanji = d.kanji("強", MeaningLang::Vi).unwrap();
    let analysis = d
        .analyze("毎日日本語を勉強しています。", MeaningLang::Vi)
        .unwrap();
    let out = serde_json::json!({
        "dict_status": d.status(), "dict_search": search, "dict_entry": entry,
        "dict_kanji": kanji, "dict_analyze": analysis, "dict_sources": d.sources().unwrap(),
        "dict_history": ["benkyou", "食べた"], "dict_stars": [],
    });
    std::fs::write(
        std::env::var("DICT_DUMP").unwrap(),
        serde_json::to_string(&out).unwrap(),
    )
    .unwrap();
}

/// SPEC-042 AC-042-31: an English query that is a whole gloss ranks
/// the word with that gloss high, even when the query is also a romaji reading.
#[test]
#[ignore = "needs the real pack (FLASHTRANS_DICT_PACK)"]
fn ac_042_31_whole_gloss_ranks_high_on_the_real_pack() {
    let (d, _tmp) = dict();
    let heads = |q: &str| -> Vec<String> {
        d.search(q, 20, MeaningLang::En)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.headword)
            .collect()
    };
    let study = heads("study");
    println!("study: {:?}", &study[..study.len().min(10)]);
    assert!(study.iter().take(3).any(|h| h == "勉強"), "{study:?}");
    for w in ["研究", "学習"] {
        assert!(study.iter().take(10).any(|h| h == w), "{w} in {study:?}");
    }
    let kanji = heads("kanji");
    println!("kanji: {:?}", &kanji[..kanji.len().min(10)]);
    assert_eq!(kanji.first().map(String::as_str), Some("漢字"), "{kanji:?}");
    let water = heads("water");
    println!("water: {:?}", &water[..water.len().min(10)]);
    assert_eq!(water.first().map(String::as_str), Some("水"), "{water:?}");
    for (q, bad) in [("key", "毛"), ("day", "だ"), ("way", "わ")] {
        let h = heads(q);
        println!("{q}: {:?}", &h[..h.len().min(6)]);
        assert_ne!(h.first().map(String::as_str), Some(bad), "{q}: {h:?}");
    }
    let sake = heads("sake");
    println!("sake: {:?}", &sake[..sake.len().min(10)]);
    let at = |w: &str| sake.iter().position(|h| h == w);
    assert!(at("酒").is_some(), "{sake:?}");
    for rare in ["般若湯", "ポン酒"] {
        if let Some(r) = at(rare) {
            assert!(at("酒") < Some(r), "{sake:?}");
        }
    }
}
