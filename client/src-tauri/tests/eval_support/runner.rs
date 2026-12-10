//! The eval runner (SPEC-023 §6.3). Backends are traits so tests can use fakes;
//! the real one (`real.rs`) drives the app's own `translate::engine::Engine`.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::time::Instant;

use flashtrans_ai_lib::lang::Lang;
use serde_json::Value;

use super::chrf;
use super::data::Data;
use super::report::{Row, Sentence, Status};
use super::unclean::{Unclean, classify};

pub const DIRS: [(Lang, Lang); 6] = [
    (Lang::Ja, Lang::Vi),
    (Lang::Vi, Lang::Ja),
    (Lang::En, Lang::Vi),
    (Lang::Vi, Lang::En),
    (Lang::Ja, Lang::En),
    (Lang::En, Lang::Ja),
];

pub fn dir_name(s: Lang, t: Lang) -> String {
    format!("{}-{}", s.code(), t.code())
}

pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One loaded model.
pub trait Session: Send {
    fn translate<'a>(
        &'a mut self,
        text: &'a str,
        s: Lang,
        t: Lang,
    ) -> Fut<'a, Result<String, String>>;
    fn rss_mb(&self) -> Option<u64>;
    fn shutdown(&mut self);
    /// How the sidecar of this session runs (AC-027-19): the sandbox mechanism
    /// or `off`. `None` for backends without a sidecar (mocks).
    fn sandbox(&self) -> Option<String> {
        None
    }
}

pub trait Provider: Send + Sync {
    /// Prepares a session for `gguf`. Must not touch the network.
    fn open(&self, model_id: &str, gguf: &Path, llama: &Path) -> Result<Box<dyn Session>, String>;
}

pub struct OcrCase {
    pub name: String,
    pub lang: Lang,
    pub truth: String,
}

pub struct OcrEngineEntry {
    pub engine: String,
    /// Why this engine cannot run on this machine (→ `SKIP`).
    pub unavailable: Option<String>,
    pub langs: Vec<Lang>,
    /// Text read from case number `i`.
    pub read: Box<dyn Fn(usize) -> Result<String, String> + Send + Sync>,
}

pub struct Env {
    pub models_dir: PathBuf,
    pub catalog: Value,
    pub thresholds: Value,
    pub data: Data,
    pub llama: Option<PathBuf>,
    pub free_ram_mb: Box<dyn Fn() -> u64 + Send + Sync>,
    pub provider: Box<dyn Provider>,
    pub ocr: Vec<OcrEngineEntry>,
    pub ocr_cases: Vec<OcrCase>,
    pub cer: fn(&str, &str) -> f64,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// `ocr` or `translate`.
    pub only: Option<String>,
    pub models: Vec<String>,
    pub set: Option<String>,
    pub direction: Option<String>,
    pub limit: Option<usize>,
    pub require: Vec<String>,
    pub strict: bool,
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            only: None,
            models: vec![],
            set: None,
            direction: None,
            limit: None,
            require: vec![],
            strict: false,
            timeout: Duration::from_secs(120),
        }
    }
}

pub struct Outcome {
    pub rows: Vec<Row>,
    pub cancelled: bool,
    /// (model id, sha256 from the catalog, size) of every model that was measured.
    pub models: Vec<(String, String, u64)>,
    /// Sandbox of the sidecar that measured the models (AC-027-19); `None` when no sidecar ran.
    pub sandbox: Option<String>,
}

fn pct(sorted: &[u64], p: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    // nearest rank
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn cancelled(env: &Env) -> bool {
    env.cancel.load(Ordering::SeqCst)
}

async fn wait_cancel(flag: Arc<AtomicBool>) {
    while !flag.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
}

fn translate_models(catalog: &Value) -> Vec<&Value> {
    catalog["models"]
        .as_array()
        .map(|a| a.iter().filter(|m| m["kind"] == "translate").collect())
        .unwrap_or_default()
}

fn gguf_of(m: &Value) -> Option<(String, u64, String)> {
    let f = m["files"]
        .as_array()?
        .iter()
        .find(|f| f["path"].as_str().is_some_and(|p| p.ends_with(".gguf")))?;
    Some((
        f["path"].as_str()?.to_string(),
        f["size"].as_u64()?,
        f["sha256"].as_str()?.to_string(),
    ))
}

pub fn model_path(env: &Env, id: &str, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(env.models_dir.join(id), |p, s| p.join(s))
}

pub async fn run(env: &Env, opts: &Options) -> Outcome {
    let mut out = Outcome {
        rows: vec![],
        cancelled: false,
        models: vec![],
        sandbox: None,
    };
    let want_translate = opts.only.as_deref() != Some("ocr");
    let want_ocr = opts.only.as_deref() != Some("translate");
    let models: Vec<&Value> = translate_models(&env.catalog)
        .into_iter()
        .filter(|m| {
            opts.models.is_empty()
                || opts
                    .models
                    .iter()
                    .any(|x| Some(x.as_str()) == m["id"].as_str())
        })
        .collect();

    // AC-023-10: a required model that is missing stops everything.
    if want_translate {
        for id in &opts.require {
            let have = translate_models(&env.catalog)
                .into_iter()
                .find(|m| m["id"] == id.as_str())
                .and_then(gguf_of)
                .is_some_and(|(rel, _, _)| model_path(env, id, &rel).is_file());
            if !have {
                out.rows
                    .push(Row::new("translate", id, "*", "*", "chrf").with(
                        Status::Error,
                        format!(
                            "model bắt buộc (--require) chưa tải: {}",
                            model_path(env, id, "model.gguf").display()
                        ),
                    ));
                return out;
            }
        }
    }

    if want_ocr {
        run_ocr(env, &mut out);
    }
    if want_translate {
        for m in models {
            if cancelled(env) {
                break;
            }
            run_model(env, opts, m, &mut out).await;
        }
    }
    out.cancelled = cancelled(env);
    out
}

fn run_ocr(env: &Env, out: &mut Outcome) {
    for e in &env.ocr {
        if let Some(why) = &e.unavailable {
            out.rows.push(
                Row::new("ocr", &e.engine, "ocr", "*", "cer_pct").with(Status::Skip, why.clone()),
            );
            continue;
        }
        for lang in &e.langs {
            let mut cers = vec![];
            let mut err = None;
            for (i, c) in env
                .ocr_cases
                .iter()
                .enumerate()
                .filter(|(_, c)| c.lang == *lang)
            {
                match (e.read)(i) {
                    Ok(text) => cers.push((env.cer)(&c.truth, &text)),
                    Err(x) => {
                        err = Some(format!("{}: {x}", c.name));
                        break;
                    }
                }
            }
            let mut row = Row::new("ocr", &e.engine, "ocr", lang.code(), "cer_pct");
            if let Some(x) = err {
                out.rows.push(row.with(Status::Error, x));
                continue;
            }
            if cers.is_empty() {
                out.rows.push(row.with(Status::Skip, "không có ảnh mẫu"));
                continue;
            }
            let mean = cers.iter().sum::<f64>() / cers.len() as f64 * 100.0;
            row.value = Some(mean);
            row.n = cers.len();
            match num(&env.thresholds["ocr"][&e.engine][lang.code()]) {
                Some(max) => {
                    let max = max * 100.0;
                    row.threshold = Some(max);
                    row.delta = Some(mean - max);
                    row.status = if mean <= max {
                        Status::Pass
                    } else {
                        Status::Fail
                    };
                    row.note = format!("CER trung bình {mean:.2}% (tối đa {max:.2}%)");
                }
                None => {
                    row.status = Status::NoThreshold;
                    row.note = "chưa có ngưỡng ocr.<engine>.<lang>".into();
                }
            }
            out.rows.push(row);
        }
    }
}

struct Pair {
    id: String,
    source: String,
    reference: String,
}

fn pairs(env: &Env, set: &str, s: Lang, t: Lang, limit: Option<usize>) -> Vec<Pair> {
    let take = limit.unwrap_or(usize::MAX);
    match set {
        "flores200" => {
            let (src, tgt) = (&env.data.flores[&s], &env.data.flores[&t]);
            src.iter()
                .zip(tgt)
                .take(take)
                .enumerate()
                .map(|(i, (a, b))| Pair {
                    id: format!("flores200:{}:{i}", dir_name(s, t)),
                    source: a.clone(),
                    reference: b.clone(),
                })
                .collect()
        }
        _ => env
            .data
            .short
            .iter()
            .take(take)
            .map(|it| Pair {
                id: format!("short:{}:{}", dir_name(s, t), it.id),
                source: it.text[&s].clone(),
                reference: it.text[&t].clone(),
            })
            .collect(),
    }
}

async fn run_model(env: &Env, opts: &Options, m: &Value, out: &mut Outcome) {
    let id = m["id"].as_str().unwrap_or_default().to_string();
    let skip = |out: &mut Outcome, st: Status, why: String| {
        out.rows
            .push(Row::new("translate", &id, "*", "*", "chrf").with(st, why));
    };
    let Some((rel, size, sha)) = gguf_of(m) else {
        return skip(out, Status::Error, "danh mục không có file .gguf".into());
    };
    let path = model_path(env, &id, &rel);
    let Ok(meta) = std::fs::metadata(&path) else {
        return skip(
            out,
            Status::Skip,
            format!(
                "chưa tải (đã tìm {}). Tải bằng Thư viện trong app.",
                path.display()
            ),
        );
    };
    if meta.len() != size {
        return skip(
            out,
            Status::Error,
            format!(
                "file model không khớp danh mục ({} byte, cần {size})",
                meta.len()
            ),
        );
    }
    let Some(llama) = &env.llama else {
        return skip(
            out,
            Status::Skip,
            "không tìm thấy llama-server; chạy scripts/fetch-llama.sh".into(),
        );
    };
    let need = m["ram_required_mb"].as_u64().unwrap_or(0);
    let free = (env.free_ram_mb)();
    if free < need {
        return skip(
            out,
            Status::Skip,
            format!("không đủ RAM (cần {need} MB, trống {free} MB)"),
        );
    }
    let mut session = match env.provider.open(&id, &path, llama) {
        Ok(s) => s,
        Err(e) => return skip(out, Status::Error, format!("không nạp được model: {e}")),
    };
    out.models.push((id.clone(), sha, size));
    if out.sandbox.is_none() {
        out.sandbox = session.sandbox();
    }

    let sets: Vec<&str> = ["flores200", "short"]
        .into_iter()
        .filter(|s| opts.set.as_deref().is_none_or(|x| x == *s))
        .collect();
    let mut total_unclean: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut counted = false;
    'sets: for set in sets {
        if set == "short" && env.data.short.is_empty() {
            out.rows
                .push(Row::new("translate", &id, "short", "*", "chrf").with(
                    Status::Skip,
                    "bộ câu ngắn chưa có (khung, chờ người viết / duyệt)",
                ));
            continue;
        }
        let key = if set == "short" {
            "chrf_min_short"
        } else {
            "chrf_min"
        };
        for (s, t) in DIRS {
            let dname = dir_name(s, t);
            if opts.direction.as_deref().is_some_and(|d| d != dname) {
                continue;
            }
            let ps = pairs(env, set, s, t, opts.limit);
            let mut row = Row::new("translate", &id, set, &dname, "chrf");
            let mut stats = chrf::Stats::default();
            let (mut lat, mut sentences) = (vec![], vec![]);
            let mut rss = 0u64;
            for p in &ps {
                if cancelled(env) {
                    session.shutdown();
                    return;
                }
                let t0 = Instant::now();
                let fut = tokio::time::timeout(opts.timeout, session.translate(&p.source, s, t));
                let res = tokio::select! {
                    r = fut => r,
                    _ = wait_cancel(env.cancel.clone()) => {
                        session.shutdown();
                        return;
                    }
                };
                lat.push(t0.elapsed().as_millis() as u64);
                let (text, timed_out) = match res {
                    Ok(Ok(x)) => (x, false),
                    Ok(Err(e)) => {
                        session.shutdown();
                        out.rows
                            .push(row.with(Status::Error, format!("{}: {e}", p.id)));
                        return;
                    }
                    Err(_) => (String::new(), true),
                };
                let u = classify(&p.source, &text, timed_out);
                if let Some(u) = u {
                    *row.unclean.entry(u.key().into()).or_insert(0) += 1;
                    *total_unclean.entry(u.key()).or_insert(0) += 1;
                }
                let sc = chrf::sentence(&text, &p.reference);
                stats.add(&chrf::Stats::of(&text, &p.reference));
                sentences.push(Sentence {
                    id: p.id.clone(),
                    source: p.source.clone(),
                    reference: p.reference.clone(),
                    output: text,
                    chrf: sc,
                    unclean: u.map(|u| u.key().to_string()),
                });
                rss = rss.max(session.rss_mb().unwrap_or(0));
            }
            let score = stats.score();
            lat.sort_unstable();
            row.value = Some(score);
            row.n = ps.len();
            row.p50_ms = Some(pct(&lat, 50));
            row.p95_ms = Some(pct(&lat, 95));
            row.rss_peak_mb = (rss > 0).then_some(rss);
            row.sentences = sentences;
            let min = num(&env.thresholds["translate"][key][&id][&dname]);
            if opts.limit.is_some() {
                row.status = Status::NoThreshold;
                row.note = "chạy thử (--limit) — không so ngưỡng".into();
            } else if let Some(min) = min {
                row.threshold = Some(min);
                row.delta = Some(score - min);
                row.status = if score >= min {
                    Status::Pass
                } else {
                    Status::Fail
                };
                row.note = format!("chrF {score:.1} (tối thiểu {min:.1})");
            } else {
                row.status = Status::NoThreshold;
                row.note = format!("chưa có ngưỡng translate.{key}.{id}.{dname}");
            }
            out.rows.push(row);
            counted = true;
            if cancelled(env) {
                session.shutdown();
                break 'sets;
            }
        }
    }
    if counted && opts.limit.is_none() {
        // AC-023-18: optional ceiling on unclean sentences.
        if let Some(max) = num(&env.thresholds["translate"]["unclean_max"][&id]) {
            let total: usize = total_unclean.values().sum();
            let mut row = Row::new("translate", &id, "*", "unclean", "unclean_count");
            row.value = Some(total as f64);
            row.threshold = Some(max);
            row.delta = Some(total as f64 - max);
            row.status = if (total as f64) <= max {
                Status::Pass
            } else {
                Status::Fail
            };
            row.unclean = total_unclean
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect();
            row.note = format!("{total} câu không sạch (tối đa {max}): {:?}", row.unclean);
            out.rows.push(row);
        }
    }
    session.shutdown();
    let _ = Unclean::ALL;
}
