//! Context leak eval (SPEC-004 AC-004-13): the user context is a topic
//! hint only. With a real model, a sentence unrelated to the context must be
//! translated, never replaced by (a translation of) the context — Qwen3 1.7B once
//! turned every line into "Cách mạng IT" with the context "Tài liệu IT".
//!
//! Data: `tests/eval/translate/context/cases.json` (see the README there).
//! The data check runs in `test:all`; the real-model run is `#[ignore]`d:
//!
//! FLASHTRANS_TRANSLATE_MODEL=<path/to/model.gguf> FLASHTRANS_TRANSLATE_MODEL_ID=qwen3-1.7b-q4km \
//! FLASHTRANS_LLAMA_SERVER=<path/to/llama-server> \
//!   cargo test --test context_leak_eval -- --ignored --nocapture
//!
//! It prints every output and writes `tests/eval/out/context-leak-<model>.json`
//! (git-ignored); it fails when any output leaks a forbidden word.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use flashtrans_ai_lib::error::Result;
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::translate::context::ContextStore;
use flashtrans_ai_lib::translate::engine::{ChunkSink, ConfigSource, Engine, Job};
use flashtrans_ai_lib::translate::glossary::GlossaryStore;
use flashtrans_ai_lib::translate::llama::{OsProcessHost, Sidecar, SidecarConfig, locate_binary};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Deserialize)]
struct Cases {
    contexts: Vec<Context>,
    sentences: Vec<Sentence>,
}

#[derive(Debug, Deserialize)]
struct Context {
    id: String,
    text: String,
    /// Target language code → words of the context that must not show up in a
    /// translation of an unrelated sentence.
    forbid: std::collections::BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Sentence {
    id: String,
    source: String,
    target: String,
    text: String,
}

fn cases_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/eval/translate/context/cases.json")
}

fn load() -> Cases {
    let raw = std::fs::read_to_string(cases_path()).expect("cases.json");
    serde_json::from_str(&raw).expect("cases.json is valid")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Forbidden words found in `output` as whole words. A term written in ASCII
/// capitals (`IT`, `API`) matches case-sensitively, so Vietnamese "ít" is not
/// "IT"; any other term matches case-insensitively.
fn leaks(output: &str, forbid: &[String]) -> Vec<String> {
    let mut found = vec![];
    for term in forbid {
        let exact = term.chars().all(|c| c.is_ascii_uppercase());
        let (hay, needle) = if exact {
            (output.to_string(), term.clone())
        } else {
            (output.to_lowercase(), term.to_lowercase())
        };
        let mut from = 0;
        while let Some(pos) = hay[from..].find(&needle) {
            let start = from + pos;
            let end = start + needle.len();
            let before = hay[..start].chars().next_back();
            let after = hay[end..].chars().next();
            if !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char) {
                found.push(term.clone());
                break;
            }
            from = end;
        }
    }
    found
}

#[test]
fn ac_004_13_context_leak_cases_are_valid() {
    let c = load();
    assert!(c.contexts.len() >= 3 && c.sentences.len() >= 4);
    let ids: std::collections::BTreeSet<_> = c.contexts.iter().map(|x| &x.id).collect();
    assert_eq!(ids.len(), c.contexts.len(), "context ids are unique");
    let targets: std::collections::BTreeSet<_> =
        c.sentences.iter().map(|s| s.target.as_str()).collect();
    for ctx in &c.contexts {
        assert!(!ctx.text.trim().is_empty() && ctx.text.chars().count() <= 500);
        for t in &targets {
            let f = ctx
                .forbid
                .get(*t)
                .unwrap_or_else(|| panic!("{}: no forbidden words for target {t}", ctx.id));
            assert!(!f.is_empty(), "{}: forbid.{t} is empty", ctx.id);
        }
    }
    for s in &c.sentences {
        s.source.parse::<Lang>().expect("source code");
        s.target.parse::<Lang>().expect("target code");
        assert_ne!(s.source, s.target, "{}", s.id);
        // The sentence itself must be unrelated to every context, or a correct
        // translation could contain a "forbidden" word.
        for ctx in &c.contexts {
            assert!(
                leaks(&s.text, &ctx.forbid[&s.target]).is_empty(),
                "{} mentions a word of {}",
                s.id,
                ctx.id
            );
        }
    }
    // The case of the bug report is in the set.
    assert!(c.contexts.iter().any(|x| x.text == "Tài liệu IT"));
    assert!(
        c.sentences
            .iter()
            .any(|s| s.text == "駅の近くに新しいパン屋ができました。" && s.target == "vi")
    );
}

#[test]
fn ac_004_13_leak_detector_matches_whole_words() {
    let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        leaks("Cách mạng IT", &f(&["IT", "cách mạng"])),
        f(&["IT", "cách mạng"])
    );
    // Case-sensitive for capitals: "ít" (few) and "It" are not "IT".
    assert!(leaks("Có ít người. It is fine.", &f(&["IT"])).is_empty());
    // Whole words only: "games" is not "game", "phimx" is not "phim".
    assert!(leaks("Many games, phimx", &f(&["game", "phim"])).is_empty());
    assert_eq!(
        leaks("Một trò chơi mới", &f(&["trò chơi"])),
        f(&["trò chơi"])
    );
    assert_eq!(leaks("New GAME!", &f(&["game"])), f(&["game"]));
}

struct Cfg(SidecarConfig);
impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(self.0.clone())
    }
}

struct Quiet;
impl ChunkSink for Quiet {
    fn chunk(&self, _id: u64, _t: &str) {}
}

/// A fresh engine (empty translation cache) on `d`. The cache key does not
/// include the previous lines, so each mode needs its own engine.
fn engine(d: &Path, model: &Path, model_id: &str, bin: &Path) -> Engine {
    let compute = Arc::new(
        flashtrans_ai_lib::compute::detect::ComputeService::new(
            Arc::new(OsProcessHost::new()),
            bin.to_path_buf(),
            d.join("sidecar-probe-tmp"),
        )
        .with_data_dir(d),
    );
    let sidecar = Sidecar::new(
        Arc::new(OsProcessHost::new()),
        bin.to_path_buf(),
        d.join("llama.pid"),
    )
    .with_compute(compute);
    Engine::new(
        sidecar,
        Arc::new(Cfg(SidecarConfig {
            model_id: model_id.into(),
            prompt_family: None,
            model_path: model.to_path_buf(),
            threads: 4,
            threads_setting: 4,
            ctx_size: flashtrans_ai_lib::pipeline_commands::CTX_SIZE,
            compute: flashtrans_ai_lib::compute::eval_device().expect("FLASHTRANS_COMPUTE_DEVICE"),
        })),
        Arc::new(ContextStore::open(d.join("ctx.json"))),
        Arc::new(GlossaryStore::open(d.join("glossary.json"))),
    )
}

#[tokio::test]
#[ignore = "needs llama-server binary and a real translation model"]
async fn ac_004_13_real_model_context_does_not_leak_into_output() {
    let model = PathBuf::from(std::env::var("FLASHTRANS_TRANSLATE_MODEL").expect("model path"));
    let model_id = std::env::var("FLASHTRANS_TRANSLATE_MODEL_ID").unwrap_or_default();
    let bin = locate_binary().expect("set FLASHTRANS_LLAMA_SERVER or run scripts/fetch-llama.sh");

    let cases = load();
    let mut rows = vec![];
    let mut failures = vec![];
    let mut next = 0u64;
    // "" = no context, the reference output for each sentence.
    let mut contexts: Vec<(String, String, Option<&Context>)> =
        vec![("none".into(), String::new(), None)];
    contexts.extend(
        cases
            .contexts
            .iter()
            .map(|c| (c.id.clone(), c.text.clone(), Some(c))),
    );
    // Two modes: each sentence alone, and chained with the previous line as the
    // app sends it (`realtime.context_sentences` = 1, the default), so a leaked
    // line cannot drag the next one along unnoticed.
    for chained in [false, true] {
        let d = tempfile::TempDir::new().unwrap();
        let engine = engine(d.path(), &model, &model_id, &bin);
        for (ctx_id, ctx_text, ctx) in &contexts {
            engine.context.set(ctx_text).unwrap();
            // (source, target, text, output) of the line before.
            let mut prev: Option<(Lang, Lang, String, String)> = None;
            for s in &cases.sentences {
                let (src, tgt): (Lang, Lang) =
                    (s.source.parse().unwrap(), s.target.parse().unwrap());
                next += 1;
                let job = Job {
                    id: next,
                    text: s.text.clone(),
                    source: src,
                    target: tgt,
                    previous: match &prev {
                        Some((ps, pt, t, o)) if chained && (*ps, *pt) == (src, tgt) => {
                            vec![(t.clone(), o.clone())]
                        }
                        _ => vec![],
                    },
                };
                // Up to two retries: a sidecar crash (the engine restarts it) is
                // not a leak, but three errors in a row fail the run.
                let mut res = engine
                    .translate(&job, &CancellationToken::new(), &Quiet)
                    .await;
                for _ in 0..2 {
                    let Err(e) = &res else { break };
                    eprintln!("  retry after error: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    res = engine
                        .translate(&job, &CancellationToken::new(), &Quiet)
                        .await;
                }
                let done = res.expect("translate").expect("not cancelled");
                let found = ctx
                    .map(|c| leaks(&done.text, &c.forbid[&s.target]))
                    .unwrap_or_default();
                let mode = if chained { "chained" } else { "alone" };
                eprintln!(
                    "[{ctx_id}/{mode}] {} → {}{}",
                    s.text,
                    done.text,
                    if found.is_empty() {
                        String::new()
                    } else {
                        format!("   LEAK {found:?}")
                    }
                );
                if !found.is_empty() || done.text.trim().is_empty() {
                    failures.push(format!(
                        "{ctx_id}/{mode}/{}: {:?} {found:?}",
                        s.id, done.text
                    ));
                }
                rows.push(serde_json::json!({
                    "context": ctx_id, "mode": mode, "id": s.id, "source": s.text,
                    "output": done.text, "cached": done.cached, "ms": done.ms, "leaks": found,
                }));
                prev = Some((src, tgt, s.text.clone(), done.text.clone()));
            }
        }
        engine.sidecar().shutdown();
    }

    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/eval/out");
    std::fs::create_dir_all(&out).unwrap();
    let file = out.join(format!(
        "context-leak-{}.json",
        if model_id.is_empty() {
            "model"
        } else {
            model_id.as_str()
        }
    ));
    let report = serde_json::json!({
        "model": model_id,
        "cases": cases_path().display().to_string(),
        "leaks": failures.len(),
        "rows": rows,
    });
    std::fs::write(&file, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    eprintln!(
        "{} outputs, {} leaks → {}",
        rows.len(),
        failures.len(),
        file.display()
    );
    assert!(
        failures.is_empty(),
        "context leaked into the output:\n{}",
        failures.join("\n")
    );
}
