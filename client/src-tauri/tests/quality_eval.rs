//! SPEC-023 part A: the eval runner and its data, checked with fake backends
//! (no model, no network). The real run is `pnpm eval` (`examples/quality_eval.rs`).

mod eval_support;
mod ocr_support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eval_support::chrf;
use eval_support::data::{Data, FLORES_CODES};
use eval_support::real::EngineProvider;
use eval_support::report::{self, Machine, Report, Row, Status};
use eval_support::runner::{
    self, DIRS, Env, Fut, OcrCase, OcrEngineEntry, Options, Outcome, Provider, Session, dir_name,
};
use eval_support::unclean::{Unclean, classify};
use flashtrans_ai_lib::lang::Lang;
use serde_json::{Value, json};

// ---- fixtures ----------------------------------------------------------------

const SRC: [[&str; 3]; 5] = [
    [
        "Xin chào các bạn.",
        "Hello everyone.",
        "皆さん、こんにちは。",
    ],
    [
        "Hôm nay trời đẹp lắm.",
        "The weather is nice today.",
        "今日はとても良い天気です。",
    ],
    [
        "Tôi có 3 con mèo.",
        "I have 3 cats.",
        "私は猫を3匹飼っています。",
    ],
    [
        "Cảm ơn bạn rất nhiều.",
        "Thank you very much.",
        "どうもありがとうございます。",
    ],
    [
        "Hẹn gặp lại ngày mai.",
        "See you tomorrow.",
        "また明日お会いしましょう。",
    ],
];

fn data() -> Data {
    let mut d = Data::default();
    for (i, l) in [Lang::Vi, Lang::En, Lang::Ja].into_iter().enumerate() {
        d.flores
            .insert(l, SRC.iter().map(|r| r[i].to_string()).collect());
    }
    d
}

/// Reference translation of a FLORES source line.
fn reference(d: &Data, text: &str, s: Lang, t: Lang) -> String {
    let i = d.flores[&s].iter().position(|x| x == text).unwrap();
    d.flores[&t][i].clone()
}

type Behaviour = dyn Fn(&str, Lang, Lang, usize) -> Option<String> + Send + Sync;

struct Probe {
    opened: AtomicUsize,
    shutdowns: AtomicUsize,
    calls: AtomicUsize,
}

struct FakeSession {
    probe: Arc<Probe>,
    d: Arc<Data>,
    f: Arc<Behaviour>,
    delay: Duration,
    n: usize,
}

impl Session for FakeSession {
    fn translate<'a>(
        &'a mut self,
        text: &'a str,
        s: Lang,
        t: Lang,
    ) -> Fut<'a, Result<String, String>> {
        self.n += 1;
        self.probe.calls.fetch_add(1, Ordering::SeqCst);
        let out = (self.f)(text, s, t, self.n).unwrap_or_else(|| reference(&self.d, text, s, t));
        let delay = self.delay;
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            Ok(out)
        })
    }
    fn rss_mb(&self) -> Option<u64> {
        Some(1234)
    }
    fn sandbox(&self) -> Option<String> {
        Some("macos_seatbelt".into())
    }
    fn shutdown(&mut self) {
        self.probe.shutdowns.fetch_add(1, Ordering::SeqCst);
    }
}

struct FakeProvider {
    probe: Arc<Probe>,
    d: Arc<Data>,
    f: Arc<Behaviour>,
    delay: Duration,
}

impl Provider for FakeProvider {
    fn open(&self, _id: &str, _gguf: &Path, _llama: &Path) -> Result<Box<dyn Session>, String> {
        self.probe.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeSession {
            probe: self.probe.clone(),
            d: self.d.clone(),
            f: self.f.clone(),
            delay: self.delay,
            n: 0,
        }))
    }
}

struct World {
    env: Env,
    probe: Arc<Probe>,
    _dir: tempfile::TempDir,
}

fn catalog() -> Value {
    json!({"models": [
        {"id": "m1", "kind": "translate", "ram_required_mb": 100,
         "files": [{"path": "model.gguf", "size": 10, "sha256": "aa"}]},
        {"id": "m2", "kind": "translate", "ram_required_mb": 100,
         "files": [{"path": "model.gguf", "size": 10, "sha256": "bb"}]},
        {"id": "ocr1", "kind": "ocr", "ram_required_mb": 1, "files": []}
    ]})
}

fn dir_thresholds(v: f64) -> Value {
    let mut m = serde_json::Map::new();
    for (s, t) in DIRS {
        m.insert(dir_name(s, t), json!(v));
    }
    Value::Object(m)
}

fn thresholds() -> Value {
    json!({
        "ocr": {"fake": {"ja": 0.03, "en": 0.03}},
        "translate": {"chrf_min": {"m1": dir_thresholds(90.0), "m2": dir_thresholds(90.0)}}
    })
}

fn world(f: Arc<Behaviour>, delay: Duration) -> World {
    let dir = tempfile::TempDir::new().unwrap();
    for id in ["m1", "m2"] {
        std::fs::create_dir_all(dir.path().join(id)).unwrap();
        std::fs::write(dir.path().join(id).join("model.gguf"), b"0123456789").unwrap();
    }
    let d = Arc::new(data());
    let probe = Arc::new(Probe {
        opened: AtomicUsize::new(0),
        shutdowns: AtomicUsize::new(0),
        calls: AtomicUsize::new(0),
    });
    let cases = vec![
        OcrCase {
            name: "ja-a".into(),
            lang: Lang::Ja,
            truth: "今日はいい天気".into(),
        },
        OcrCase {
            name: "en-a".into(),
            lang: Lang::En,
            truth: "hello world".into(),
        },
    ];
    let truths: Vec<String> = cases.iter().map(|c| c.truth.clone()).collect();
    let env = Env {
        models_dir: dir.path().to_path_buf(),
        catalog: catalog(),
        thresholds: thresholds(),
        data: (*d).clone(),
        llama: Some(PathBuf::from("llama-server")),
        free_ram_mb: Box::new(|| 100_000),
        provider: Box::new(FakeProvider {
            probe: probe.clone(),
            d,
            f,
            delay,
        }),
        ocr: vec![OcrEngineEntry {
            engine: "fake".into(),
            unavailable: None,
            langs: vec![Lang::Ja, Lang::En],
            read: Box::new(move |i| Ok(truths[i].clone())),
        }],
        ocr_cases: cases,
        cer: ocr_support::cer,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    World {
        env,
        probe,
        _dir: dir,
    }
}

fn perfect() -> Arc<Behaviour> {
    Arc::new(|_, _, _, _| None)
}

fn code(o: &Outcome, opts: &Options) -> i32 {
    report::exit_for(&o.rows, o.cancelled, opts.limit.is_some(), opts.strict)
}

fn opts() -> Options {
    Options {
        timeout: Duration::from_secs(5),
        ..Options::default()
    }
}

fn rows_of<'a>(o: &'a Outcome, model: &str) -> Vec<&'a Row> {
    o.rows.iter().filter(|r| r.model == model).collect()
}

fn report_of(o: &Outcome, partial: bool) -> Report {
    Report {
        schema: report::schema_for(&o.sandbox),
        generated_at: "2026-11-20T00:00:00Z".into(),
        commit: "abc".into(),
        machine: Machine {
            cpu: "cpu".into(),
            physical_cores: 8,
            ram_mb: 16_000,
            os: "os".into(),
        },
        llama_server: "b1".into(),
        sandbox: o.sandbox.clone(),
        models: vec![],
        inputs_sha256: Default::default(),
        partial,
        cancelled: o.cancelled,
        duration_s: 1.0,
        notes: vec![],
        rows: o.rows.clone(),
        pass: report::is_pass(&o.rows),
        rewrite: None,
    }
}

// ---- 4.1 command -------------------------------------------------------------

#[tokio::test]
async fn ac_023_02_perfect_backends_pass_with_exit_0() {
    let w = world(perfect(), Duration::ZERO);
    let o = runner::run(&w.env, &opts()).await;
    assert_eq!(code(&o, &opts()), 0);
    for m in ["m1", "m2"] {
        let rows: Vec<_> = rows_of(&o, m)
            .into_iter()
            .filter(|r| r.set == "flores200")
            .collect();
        assert_eq!(rows.len(), 6, "{m}");
        assert!(
            rows.iter()
                .all(|r| r.status == Status::Pass && r.value == Some(100.0))
        );
    }
    let ocr = rows_of(&o, "fake");
    assert_eq!(ocr.len(), 2);
    assert!(ocr.iter().all(|r| r.status == Status::Pass));
}

#[tokio::test]
async fn ac_023_03_one_direction_below_threshold_fails_with_details() {
    // Drops the last word of ja→vi outputs; the threshold sits 0.5 above the result.
    let d = data();
    let degrade = |t: &str| {
        t.rsplit_once(' ')
            .map_or(t.to_string(), |x| x.0.to_string())
    };
    let pairs: Vec<(String, String)> = d.flores[&Lang::Vi]
        .iter()
        .map(|r| (degrade(r), r.clone()))
        .collect();
    let measured = chrf::corpus(pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())));
    assert!(measured < 99.0);
    let f: Arc<Behaviour> = Arc::new(move |text, s, t, _| {
        (s == Lang::Ja && t == Lang::Vi).then(|| degrade(&reference(&data(), text, s, t)))
    });
    let mut w = world(f, Duration::ZERO);
    w.env.thresholds["translate"]["chrf_min"]["m1"]["ja-vi"] = json!(measured + 0.5);
    let o = runner::run(
        &w.env,
        &Options {
            models: vec!["m1".into()],
            only: Some("translate".into()),
            ..opts()
        },
    )
    .await;
    assert_eq!(code(&o, &opts()), 1);
    let fails: Vec<_> = o.rows.iter().filter(|r| r.status == Status::Fail).collect();
    assert_eq!(fails.len(), 1);
    let r = fails[0];
    assert_eq!(
        (r.model.as_str(), r.set.as_str(), r.dir.as_str()),
        ("m1", "flores200", "ja-vi")
    );
    assert!((r.delta.unwrap() + 0.5).abs() < 1e-6);
    let line = r.line();
    assert!(
        line.contains("m1")
            && line.contains("flores200")
            && line.contains("ja-vi")
            && line.contains("-0.5"),
        "{line}"
    );
}

#[tokio::test]
async fn ac_023_04_ocr_cer_above_threshold_fails() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.ocr[0].read = Box::new(|i| {
        Ok(if i == 0 {
            "全然違う文".into()
        } else {
            "hello world".into()
        })
    });
    let o = runner::run(
        &w.env,
        &Options {
            only: Some("ocr".into()),
            ..opts()
        },
    )
    .await;
    assert_eq!(code(&o, &opts()), 1);
    let r = o.rows.iter().find(|r| r.status == Status::Fail).unwrap();
    assert_eq!((r.model.as_str(), r.dir.as_str()), ("fake", "ja"));
    assert!(r.value.unwrap() > 3.0 && r.threshold == Some(3.0));
    assert!(r.note.contains('%'), "{}", r.note);
}

#[tokio::test]
async fn ac_023_05_missing_model_is_skipped_others_run() {
    let w = world(perfect(), Duration::ZERO);
    std::fs::remove_file(w.env.models_dir.join("m1/model.gguf")).unwrap();
    let o = runner::run(&w.env, &opts()).await;
    let r = rows_of(&o, "m1");
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].status, Status::Skip);
    assert!(
        r[0].note.contains("chưa tải")
            && r[0].note.contains("m1")
            && r[0].note.contains("Thư viện")
    );
    assert!(rows_of(&o, "m2").iter().any(|r| r.status == Status::Pass));
    assert_eq!(code(&o, &opts()), 0);
}

#[tokio::test]
async fn ac_023_06_missing_model_is_never_downloaded() {
    let w = world(perfect(), Duration::ZERO);
    std::fs::remove_dir_all(w.env.models_dir.join("m1")).unwrap();
    std::fs::remove_dir_all(w.env.models_dir.join("m2")).unwrap();
    let o = runner::run(&w.env, &opts()).await;
    // The runner's only backend is the provider; it was not even asked to open.
    assert_eq!(w.probe.opened.load(Ordering::SeqCst), 0);
    assert!(!w.env.models_dir.join("m1").exists(), "nothing was created");
    assert!(o.rows.iter().any(|r| r.status == Status::Skip));
    for f in ["runner.rs", "real.rs", "report.rs", "data.rs"] {
        let src = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/eval_support")
                .join(f),
        )
        .unwrap();
        assert!(
            !src.contains("reqwest") && !src.contains("download"),
            "{f} must not use the network"
        );
    }
}

#[tokio::test]
async fn ac_023_07_size_mismatch_is_an_error_and_not_loaded() {
    let w = world(perfect(), Duration::ZERO);
    std::fs::write(w.env.models_dir.join("m1/model.gguf"), b"short").unwrap();
    let only = Options {
        models: vec!["m1".into()],
        only: Some("translate".into()),
        ..opts()
    };
    let o = runner::run(&w.env, &only).await;
    assert_eq!(o.rows[0].status, Status::Error);
    assert!(o.rows[0].note.contains("không khớp danh mục"));
    assert_eq!(w.probe.opened.load(Ordering::SeqCst), 0);
    assert_eq!(code(&o, &only), 2);
}

#[tokio::test]
async fn ac_023_08_missing_llama_server_skips_translation_but_runs_ocr() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.llama = None;
    let o = runner::run(&w.env, &opts()).await;
    assert!(rows_of(&o, "m1")[0].note.contains("fetch-llama.sh"));
    assert!(
        o.rows
            .iter()
            .filter(|r| r.kind == "translate")
            .all(|r| r.status == Status::Skip)
    );
    assert!(rows_of(&o, "fake").iter().all(|r| r.status == Status::Pass));
}

#[tokio::test]
async fn ac_023_09_nothing_measured_is_exit_2() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.llama = None;
    let only = Options {
        only: Some("translate".into()),
        ..opts()
    };
    let o = runner::run(&w.env, &only).await;
    assert!(o.rows.iter().all(|r| r.status == Status::Skip));
    assert_eq!(code(&o, &only), 2);
}

#[tokio::test]
async fn ac_023_10_required_model_missing_stops_everything() {
    let w = world(perfect(), Duration::ZERO);
    std::fs::remove_file(w.env.models_dir.join("m1/model.gguf")).unwrap();
    let o = runner::run(
        &w.env,
        &Options {
            require: vec!["m1".into()],
            ..opts()
        },
    )
    .await;
    assert_eq!(code(&o, &opts()), 2);
    assert_eq!(
        w.probe.opened.load(Ordering::SeqCst),
        0,
        "no other model is measured"
    );
    assert!(
        o.rows
            .iter()
            .all(|r| r.kind == "translate" && r.status == Status::Error)
    );
}

#[tokio::test]
async fn ac_023_11_not_enough_ram_skips_before_loading() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.free_ram_mb = Box::new(|| 50);
    let o = runner::run(
        &w.env,
        &Options {
            only: Some("translate".into()),
            ..opts()
        },
    )
    .await;
    assert_eq!(w.probe.opened.load(Ordering::SeqCst), 0);
    let r = rows_of(&o, "m1")[0];
    assert_eq!(r.status, Status::Skip);
    assert!(
        r.note.contains("không đủ RAM (cần 100 MB, trống 50 MB)"),
        "{}",
        r.note
    );
}

#[tokio::test]
async fn ac_023_12_missing_threshold_is_no_threshold_exit_0() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.thresholds["translate"]["chrf_min"]["m1"]
        .as_object_mut()
        .unwrap()
        .remove("en-ja");
    let o = runner::run(&w.env, &opts()).await;
    let r = o
        .rows
        .iter()
        .find(|r| r.model == "m1" && r.dir == "en-ja")
        .unwrap();
    assert_eq!(r.status, Status::NoThreshold);
    assert_eq!(r.value, Some(100.0));
    assert_eq!(code(&o, &opts()), 0);
}

#[tokio::test]
async fn ac_023_13_strict_turns_no_threshold_into_exit_1() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.thresholds["translate"]["chrf_min"]["m1"]
        .as_object_mut()
        .unwrap()
        .remove("en-ja");
    let strict = Options {
        strict: true,
        ..opts()
    };
    let o = runner::run(&w.env, &strict).await;
    assert_eq!(code(&o, &strict), 1);
}

#[tokio::test(start_paused = true)]
async fn ac_023_14_a_sentence_that_never_answers_times_out_and_the_run_goes_on() {
    let w = world(
        Arc::new(|_, _, _, n| (n == 2).then(|| "ignored".into())),
        Duration::ZERO,
    );
    // The second call sleeps beyond the timeout (virtual time).
    let slow: Arc<Behaviour> = Arc::new(|_, _, _, _| None);
    drop(slow);
    let mut w = w;
    struct Slow(FakeProvider);
    impl Provider for Slow {
        fn open(&self, a: &str, b: &Path, c: &Path) -> Result<Box<dyn Session>, String> {
            struct S(Box<dyn Session>, usize);
            impl Session for S {
                fn translate<'a>(
                    &'a mut self,
                    t: &'a str,
                    s: Lang,
                    d: Lang,
                ) -> Fut<'a, Result<String, String>> {
                    self.1 += 1;
                    if self.1 == 2 {
                        return Box::pin(async {
                            tokio::time::sleep(Duration::from_secs(3600)).await;
                            Ok(String::new())
                        });
                    }
                    self.0.translate(t, s, d)
                }
                fn rss_mb(&self) -> Option<u64> {
                    None
                }
                fn shutdown(&mut self) {
                    self.0.shutdown()
                }
            }
            Ok(Box::new(S(self.0.open(a, b, c)?, 0)))
        }
    }
    let inner = FakeProvider {
        probe: w.probe.clone(),
        d: Arc::new(data()),
        f: perfect(),
        delay: Duration::ZERO,
    };
    w.env.provider = Box::new(Slow(inner));
    let o = runner::run(
        &w.env,
        &Options {
            only: Some("translate".into()),
            models: vec!["m1".into()],
            direction: Some("ja-vi".into()),
            timeout: Duration::from_secs(120),
            ..opts()
        },
    )
    .await;
    let r = rows_of(&o, "m1")
        .into_iter()
        .find(|r| r.set == "flores200")
        .unwrap();
    assert_eq!(r.n, 5, "the other four sentences were still translated");
    assert_eq!(r.unclean.get("timeout"), Some(&1));
    assert_eq!(r.sentences[1].output, "");
    assert_eq!(r.sentences[1].unclean.as_deref(), Some("timeout"));
}

#[tokio::test]
async fn ac_023_15_cancel_stops_the_backend_and_exits_130() {
    let w = world(perfect(), Duration::from_millis(20));
    let flag = w.env.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        flag.store(true, Ordering::SeqCst); // what Ctrl+C does
    });
    let t0 = std::time::Instant::now();
    let o = runner::run(&w.env, &opts()).await;
    assert!(o.cancelled);
    assert_eq!(code(&o, &opts()), 130);
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert!(
        w.probe.shutdowns.load(Ordering::SeqCst) >= 1,
        "the backend (llama-server) was stopped"
    );
}

#[test]
fn ac_023_17_unclean_classes_are_labelled_correctly() {
    use Unclean::*;
    let cases: [(&str, &str, bool, Option<Unclean>); 24] = [
        ("今日は晴れです。", "Hôm nay trời nắng.", false, None),
        ("Hello world.", "Xin chào thế giới.", false, None),
        ("Hello world.", "", false, Some(Empty)),
        ("Hello world.", "   \n ", false, Some(Empty)),
        ("Hello", "", true, Some(Timeout)),
        ("Hello", "partial", true, Some(Timeout)),
        ("Hello world.", "Hello world.", false, Some(Echo)),
        ("こんにちは", "こんにちは", false, Some(Echo)),
        (
            "Hello world.",
            "Translation: Xin chào",
            false,
            Some(Explanation),
        ),
        (
            "Hello world.",
            "Bản dịch: Xin chào",
            false,
            Some(Explanation),
        ),
        (
            "Hello world.",
            "Xin chào.\n\nGhi chú: dịch sát nghĩa.",
            false,
            Some(Explanation),
        ),
        (
            "Hello world.",
            "Xin chào.\nNote: informal",
            false,
            Some(Explanation),
        ),
        ("こんにちは", "翻訳: Xin chào", false, Some(Explanation)),
        (
            "Hello",
            "<think>hmm</think> Xin chào",
            false,
            Some(Explanation),
        ),
        (
            "I have 3 cats.",
            "Tôi có ba con mèo.",
            false,
            Some(DigitsLost),
        ),
        (
            "Room 204, floor 12",
            "Phòng 204, tầng mười hai",
            false,
            Some(DigitsLost),
        ),
        ("私は3匹の猫", "Tôi có 3 con mèo", false, None),
        ("Room 204", "Phòng 204", false, None),
        ("Line one\nLine two", "Dòng một\nDòng hai", false, None),
        ("Hello world.", "Xin chào Translation", false, None),
        ("v2.10 released", "Bản v2.10 đã phát hành", false, None),
        ("100%", "100%", false, Some(Echo)),
        ("Chapter 7", "Chương", false, Some(DigitsLost)),
        ("OK", "Được", false, None),
    ];
    for (src, out, timed, want) in cases {
        assert_eq!(classify(src, out, timed), want, "{src:?} → {out:?}");
    }
    assert_eq!(
        Unclean::ALL.map(|u| u.key()),
        ["empty", "explanation", "echo", "digits_lost", "timeout"]
    );
}

#[tokio::test]
async fn ac_023_18_too_many_unclean_sentences_fail_with_counts() {
    let mut w = world(
        Arc::new(|text, s, t, _| {
            (s == Lang::En && t == Lang::Vi && text.starts_with('H')).then(String::new)
        }),
        Duration::ZERO,
    );
    w.env.thresholds["translate"]["unclean_max"] = json!({"m1": 0});
    let o = runner::run(
        &w.env,
        &Options {
            models: vec!["m1".into()],
            only: Some("translate".into()),
            ..opts()
        },
    )
    .await;
    assert_eq!(code(&o, &opts()), 1);
    let r = o.rows.iter().find(|r| r.dir == "unclean").unwrap();
    assert_eq!(r.status, Status::Fail);
    assert_eq!(
        r.unclean.get("empty"),
        Some(&1),
        "only 'Hello everyone.' is an English source starting with H"
    );
}

#[tokio::test]
async fn ac_023_19_limit_runs_a_few_sentences_and_does_not_compare() {
    let w = world(perfect(), Duration::ZERO);
    let lim = Options {
        limit: Some(2),
        only: Some("translate".into()),
        ..opts()
    };
    let o = runner::run(&w.env, &lim).await;
    assert_eq!(code(&o, &lim), 0);
    let flores: Vec<_> = o.rows.iter().filter(|r| r.set == "flores200").collect();
    assert!(flores.iter().all(|r| r.n == 2
        && r.status == Status::NoThreshold
        && r.note.contains("không so ngưỡng")));
    let rep = report_of(&o, true);
    assert!(report::markdown(&rep).contains("không so ngưỡng"));
}

// ---- 4.2 data and metrics -------------------------------------------------------

fn eval_dir() -> PathBuf {
    eval_support::repo_root().join("tests/eval")
}

fn sha(p: &Path) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(std::fs::read(p).unwrap()))
}

#[test]
fn ac_023_20_flores_files_have_100_clean_lines_and_match_the_manifest() {
    use unicode_normalization::is_nfc;
    let dir = eval_dir().join("translate/flores200");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("MANIFEST.json")).unwrap()).unwrap();
    for (_, code) in FLORES_CODES {
        let name = format!("{code}.devtest.100.txt");
        let text = std::fs::read_to_string(dir.join(&name)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 100, "{name}");
        assert!(
            lines.iter().all(|l| !l.trim().is_empty()),
            "{name} has an empty line"
        );
        assert!(is_nfc(&text), "{name} is not NFC");
        assert_eq!(
            manifest["files"][&name].as_str(),
            Some(sha(&dir.join(&name)).as_str()),
            "{name} changed"
        );
    }
}

#[test]
fn ac_023_21_flores_readme_credits_the_dataset() {
    let dir = eval_dir().join("translate/flores200");
    let r = std::fs::read_to_string(dir.join("README.md")).unwrap();
    for needle in [
        "FLORES-200",
        "NLLB Team",
        "Meta AI",
        "CC BY-SA 4.0",
        "https://creativecommons.org/licenses/by-sa/4.0/",
        "No Language Left Behind",
        "Flores-101",
        "Goyal",
        "2022",
        "b8b0b76783024b85797e5cc75064eb83fc5288b41e9654dabc7be6ae944011f6",
        "100 câu đầu của tập devtest, không chỉnh sửa",
    ] {
        assert!(r.contains(needle), "README.md lacks {needle:?}");
    }
    let l = std::fs::read_to_string(dir.join("LICENSE")).unwrap();
    assert!(l.contains("Attribution-ShareAlike 4.0 International"));
}

#[test]
fn ac_023_22_eval_data_is_not_bundled_into_the_installer() {
    let conf =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json"))
            .unwrap();
    let v: Value = serde_json::from_str(&conf).unwrap();
    let res = v["bundle"]["resources"].to_string();
    assert!(!res.contains("tests/eval"), "{res}");
    assert!(!conf.contains("tests/eval"));
}

#[test]
fn ac_023_23_short_set_is_valid_when_reviewed_and_an_honest_skeleton_otherwise() {
    use unicode_normalization::is_nfc;
    let dir = eval_dir().join("translate/short");
    let readme = std::fs::read_to_string(dir.join("README.md")).unwrap();
    let d = Data::load(&eval_dir()).unwrap();
    let status = readme
        .lines()
        .find(|l| l.starts_with("**status:"))
        .unwrap_or_default();
    let reviewed = status == "**status: reviewed**";
    if !reviewed {
        assert!(status.starts_with("**status: skeleton**"), "{status}");
        assert!(
            d.short.is_empty(),
            "entries need a reviewer before status: reviewed"
        );
    } else {
        assert!(d.short.len() >= 60);
        for g in ["subtitle", "game", "ui", "tech"] {
            assert!(
                d.short.iter().filter(|i| i.group == g).count() >= 12,
                "group {g}"
            );
        }
        assert!(
            d.short
                .iter()
                .filter(|i| i
                    .text
                    .values()
                    .any(|t| t.chars().any(|c| c.is_ascii_digit())))
                .count()
                >= 10
        );
        let mut ids: Vec<_> = d.short.iter().map(|i| i.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), d.short.len(), "duplicate ids");
    }
    for it in &d.short {
        for l in Lang::ALL {
            let t = &it.text[&l];
            assert!(!t.trim().is_empty() && is_nfc(t), "{} {l}", it.id);
        }
        let words = it.text[&Lang::En].split_whitespace().count();
        assert!((2..=15).contains(&words), "{}: {words} words", it.id);
    }
}

#[test]
fn ac_023_25_thresholds_cover_every_translate_model_and_have_no_orphans() {
    let cat: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/model-catalog.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let th: Value =
        serde_json::from_str(&std::fs::read_to_string(eval_dir().join("thresholds.json")).unwrap())
            .unwrap();
    let ids: Vec<&str> = cat["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == "translate")
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(!ids.is_empty());
    // SPEC-026 AC-026-32: only measured (`evaluated: true`) models carry floors.
    let measured: Vec<&str> = cat["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == "translate" && m["evaluated"] == true)
        .filter_map(|m| m["id"].as_str())
        .collect();
    for id in &measured {
        for (s, t) in DIRS {
            let d = dir_name(s, t);
            let v = th["translate"]["chrf_min"][id][&d]
                .as_f64()
                .unwrap_or_else(|| panic!("chrf_min.{id}.{d} missing"));
            assert!(v > 0.0 && v <= 100.0, "{id}.{d} = {v}");
        }
    }
    for section in ["chrf_min", "chrf_min_short", "unclean_max"] {
        if let Some(m) = th["translate"][section].as_object() {
            for k in m.keys() {
                assert!(
                    ids.contains(&k.as_str()),
                    "orphan threshold translate.{section}.{k}"
                );
            }
        }
    }
}

#[test]
fn ac_023_28_chrf_matches_sacrebleu() {
    let fx: Value = serde_json::from_str(
        &std::fs::read_to_string(eval_dir().join("translate/fixtures/chrf-sacrebleu.json"))
            .unwrap(),
    )
    .unwrap();
    let mut n = 0;
    for l in ["vi", "en", "ja"] {
        let pairs = fx["langs"][l]["pairs"].as_array().unwrap();
        assert!(pairs.len() >= 20 / 3, "{l}");
        for p in pairs {
            let got = chrf::sentence(p["hyp"].as_str().unwrap(), p["ref"].as_str().unwrap());
            let want = p["chrf"].as_f64().unwrap();
            assert!((got - want).abs() <= 0.1, "{l}: {got} vs {want} for {p}");
            n += 1;
        }
        let corpus = chrf::corpus(
            pairs
                .iter()
                .map(|p| (p["hyp"].as_str().unwrap(), p["ref"].as_str().unwrap())),
        );
        let want = fx["langs"][l]["corpus"].as_f64().unwrap();
        assert!(
            (corpus - want).abs() <= 0.1,
            "{l} corpus {corpus} vs {want}"
        );
    }
    assert!(n >= 20);
}

#[test]
fn ac_023_29_ocr_uses_the_shared_cer_and_skips_unsupported_engines() {
    // The metric is the one of AC-003-04 (`ocr_support::cer`), not a copy.
    let src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/quality_eval.rs"),
    )
    .unwrap();
    assert!(src.contains("cer: ocr_support::cer"));
    assert!(
        !std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/eval_support/runner.rs")
        )
        .unwrap()
        .contains("fn cer")
    );
    let mut w = world(perfect(), Duration::ZERO);
    w.env.ocr.push(OcrEngineEntry {
        engine: "vision".into(),
        unavailable: Some("không hỗ trợ trên hệ điều hành này".into()),
        langs: vec![],
        read: Box::new(|_| Err("n/a".into())),
    });
    let o = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(runner::run(
            &w.env,
            &Options {
                only: Some("ocr".into()),
                ..opts()
            },
        ));
    let v = rows_of(&o, "vision");
    assert_eq!(v[0].status, Status::Skip);
    assert!(v[0].note.contains("không hỗ trợ trên hệ điều hành này"));
}

// ---- 4.3 / 4.4 reports ---------------------------------------------------------

/// Minimal JSON-Schema check: type, enum, required, properties, items, additionalProperties.
fn validate(schema: &Value, v: &Value, path: &str) -> Result<(), String> {
    let ty_ok = |t: &str| match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => true,
    };
    match &schema["type"] {
        Value::String(t) if !ty_ok(t) => return Err(format!("{path}: expected {t}, got {v}")),
        Value::Array(ts) if !ts.iter().any(|t| ty_ok(t.as_str().unwrap())) => {
            return Err(format!("{path}: type {ts:?}, got {v}"));
        }
        _ => {}
    }
    if let Some(e) = schema["enum"].as_array()
        && !e.contains(v)
    {
        return Err(format!("{path}: {v} not in {e:?}"));
    }
    if let Some(obj) = v.as_object() {
        for k in schema["required"].as_array().into_iter().flatten() {
            if !obj.contains_key(k.as_str().unwrap()) {
                return Err(format!("{path}: missing {k}"));
            }
        }
        for (k, x) in obj {
            if let Some(s) = schema["properties"].get(k) {
                validate(s, x, &format!("{path}.{k}"))?;
            } else if schema["additionalProperties"].is_object() {
                validate(&schema["additionalProperties"], x, &format!("{path}.{k}"))?;
            }
        }
    }
    if let (Some(a), true) = (v.as_array(), schema["items"].is_object()) {
        for (i, x) in a.iter().enumerate() {
            validate(&schema["items"], x, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn ac_023_30_report_file_follows_the_schema_and_ac_023_31_has_every_sentence() {
    let w = world(perfect(), Duration::ZERO);
    let o = runner::run(&w.env, &opts()).await;
    let mut rep = report_of(&o, false);
    rep.models = vec![report::ModelInfo {
        id: "m1".into(),
        sha256: "aa".into(),
        size: 10,
    }];
    rep.inputs_sha256 = report::compute_inputs(&eval_support::repo_root()).unwrap();
    let d = tempfile::TempDir::new().unwrap();
    let p = report::write_out(d.path(), &rep, 1_795_000_000).unwrap();
    let name = p.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("eval-") && name.ends_with("Z.json"),
        "{name}"
    );
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(eval_dir().join("report.schema.json")).unwrap(),
    )
    .unwrap();
    validate(&schema, &v, "$").unwrap();
    let row = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["model"] == "m1" && r["dir"] == "ja-vi")
        .unwrap();
    assert_eq!(row["sentences"].as_array().unwrap().len(), 5);
    let s = &row["sentences"][0];
    for k in ["id", "source", "reference", "output", "chrf", "unclean"] {
        assert!(s.get(k).is_some(), "sentence lacks {k}");
    }
    assert_eq!(row["rss_peak_mb"], 1234);
    assert!(row["p50_ms"].is_u64() && row["p95_ms"].is_u64());
    let (stamp, iso) = report::utc_stamp(1_795_000_000);
    assert_eq!((stamp.len(), iso.len()), (15, 20));
}

#[tokio::test]
async fn ac_027_19_report_names_the_sandbox_of_the_sidecar() {
    let w = world(perfect(), Duration::ZERO);
    let o = runner::run(&w.env, &opts()).await;
    assert_eq!(o.sandbox.as_deref(), Some("macos_seatbelt"));
    let rep = report_of(&o, false);
    assert_eq!(rep.schema, 2);
    let d = tempfile::TempDir::new().unwrap();
    let p = report::write_out(d.path(), &rep, 1_795_000_000).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert_eq!(v["sandbox"], "macos_seatbelt");
    assert_eq!(v["schema"], 2);
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(eval_dir().join("report.schema.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        schema["properties"]["sandbox"]["enum"],
        json!([
            "macos_seatbelt",
            "windows_appcontainer",
            "linux_seccomp_landlock",
            "linux_seccomp",
            "off"
        ])
    );
    // No mechanism (sandbox off / unavailable) is written as `off`.
    assert_eq!(report::sandbox_name(None), "off");
    assert_eq!(
        report::sandbox_name(Some("linux_seccomp".into())),
        "linux_seccomp"
    );
    // A run without a sidecar (OCR only) keeps the sandbox of the models already in latest.json.
    let latest = d.path().join("latest.json");
    report::write_latest(&latest, &rep).unwrap();
    let mut ocr_only = report_of(&o, false);
    ocr_only.sandbox = None;
    ocr_only.schema = report::schema_for(&None);
    report::write_latest(&latest, &ocr_only).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&latest).unwrap()).unwrap();
    assert_eq!(v["sandbox"], "macos_seatbelt");
    assert_eq!(v["schema"], 2);
}

#[tokio::test]
async fn ac_023_32_summary_table_lists_failures_first() {
    let mut w = world(perfect(), Duration::ZERO);
    w.env.thresholds["translate"]["chrf_min"]["m2"]["vi-en"] = json!(101.0);
    let o = runner::run(&w.env, &opts()).await;
    let rep = report_of(&o, false);
    let d = tempfile::TempDir::new().unwrap();
    let f = d.path().join("summary.md");
    report::append_summary(&f, &rep).unwrap();
    let md = std::fs::read_to_string(&f).unwrap();
    let body: Vec<&str> = md
        .lines()
        .skip_while(|l| !l.starts_with("|---"))
        .skip(1)
        .collect();
    assert!(body[0].starts_with("| FAIL |"), "{}", body[0]);
    for st in ["PASS", "FAIL"] {
        assert!(md.contains(&format!("| {st} |")));
    }
}

#[test]
fn ac_023_33_eval_output_folder_is_git_ignored() {
    let gi = std::fs::read_to_string(eval_support::repo_root().join(".gitignore")).unwrap();
    assert!(gi.lines().any(|l| l.trim() == "tests/eval/out/"));
}

#[tokio::test(start_paused = true)]
async fn ac_023_34_latency_and_ram_never_fail_the_run() {
    let w = world(perfect(), Duration::from_secs(30));
    let only = Options {
        only: Some("translate".into()),
        models: vec!["m1".into()],
        timeout: Duration::from_secs(120),
        ..opts()
    };
    let o = runner::run(&w.env, &only).await;
    assert_eq!(code(&o, &only), 0);
    let r = rows_of(&o, "m1")
        .into_iter()
        .find(|r| r.set == "flores200")
        .unwrap();
    assert_eq!(r.p95_ms, Some(30_000));
    assert!(r.rss_peak_mb.is_some());
}

#[tokio::test]
async fn ac_023_35_latest_report_records_inputs_and_keeps_other_models() {
    let root = eval_support::repo_root();
    let inputs = report::compute_inputs(&root).unwrap();
    for f in report::INPUT_FILES {
        assert!(inputs.contains_key(f), "{f}");
    }
    assert!(inputs.contains_key(report::THRESHOLDS_KEY));
    let w = world(perfect(), Duration::ZERO);
    let d = tempfile::TempDir::new().unwrap();
    let path = d.path().join("reports/latest.json");
    let run_one = |m: &str| Options {
        models: vec![m.into()],
        ..opts()
    };
    let o = runner::run(&w.env, &run_one("m1")).await;
    let mut r1 = report_of(&o, false);
    r1.inputs_sha256 = inputs.clone();
    report::write_latest(&path, &r1).unwrap();
    let o = runner::run(
        &w.env,
        &Options {
            only: Some("translate".into()),
            ..run_one("m2")
        },
    )
    .await;
    let mut r2 = report_of(&o, false);
    r2.inputs_sha256 = inputs.clone();
    report::write_latest(&path, &r2).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let models: std::collections::BTreeSet<_> = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["model"].as_str().unwrap().to_string())
        .collect();
    assert!(
        models.contains("m1") && models.contains("m2") && models.contains("fake"),
        "{models:?}"
    );
    assert_eq!(v["inputs_sha256"], json!(inputs));
    assert_eq!(v["pass"], true);
    for k in ["generated_at", "machine", "llama_server", "rows"] {
        assert!(v.get(k).is_some());
    }
    assert!(
        v["rows"][0].get("sentences").is_none(),
        "per-sentence output stays out of the committed report"
    );
    // Different inputs: the old rows are not trusted any more.
    let mut r3 = r2.clone();
    r3.inputs_sha256.insert("x".into(), "y".into());
    r3.rows.retain(|r| r.model == "m2");
    report::write_latest(&path, &r3).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["model"] == "m2")
    );
}

#[tokio::test]
async fn ac_041_60_a_new_translation_report_keeps_the_rewrite_rows() {
    let w = world(perfect(), Duration::ZERO);
    let d = tempfile::TempDir::new().unwrap();
    let path = d.path().join("reports/latest.json");
    let o = runner::run(&w.env, &opts()).await;
    let first = report_of(&o, false);
    report::write_latest(&path, &first).unwrap();
    // The Node runner of SPEC-041 adds its rows under `rewrite`.
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    v["rewrite"] = json!({ "m": { "rows": [{ "lang": "vi", "register": "chat" }] } });
    std::fs::write(&path, serde_json::to_string(&v).unwrap()).unwrap();
    // Same inputs and changed inputs: either way the next run keeps them.
    let mut again = report_of(&o, false);
    report::write_latest(&path, &again).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["rewrite"]["m"]["rows"][0]["register"], "chat");
    again.inputs_sha256.insert("x".into(), "y".into());
    report::write_latest(&path, &again).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["rewrite"]["m"]["rows"][0]["register"], "chat");
}

// ---- AC-023-16: the request is the app's own ---------------------------------------

mod fake_llama {
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use flashtrans_ai_lib::error::Result;
    use flashtrans_ai_lib::translate::llama::{ChildProc, ProcessHost};

    pub struct Host {
        pub bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }

    struct Child(tokio::task::JoinHandle<()>, u32);
    impl ChildProc for Child {
        fn pid(&self) -> u32 {
            self.1
        }
        fn alive(&mut self) -> bool {
            !self.0.is_finished()
        }
        fn kill(&mut self) {
            self.0.abort();
        }
    }

    #[derive(Clone)]
    struct App {
        key: String,
        bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }

    /// The GPU probe of SPEC-044: this fake has no GPU, the probe just fails.
    struct NoProbe;
    impl ChildProc for NoProbe {
        fn pid(&self) -> u32 {
            1
        }
        fn alive(&mut self) -> bool {
            false
        }
        fn kill(&mut self) {}
        fn exit_code(&mut self) -> Option<i32> {
            Some(1)
        }
    }

    impl ProcessHost for Host {
        fn spawn(
            &self,
            _p: &Path,
            args: &[String],
            _policy: &flashtrans_ai_lib::sandbox::SandboxPolicy,
        ) -> Result<Box<dyn ChildProc>> {
            use axum::http::{HeaderMap, StatusCode};
            if args == ["--list-devices"] {
                return Ok(Box::new(NoProbe));
            }
            let arg = |n: &str| args[args.iter().position(|a| a == n).unwrap() + 1].clone();
            let port: u16 = arg("--port").parse().unwrap();
            let app = App {
                key: arg("--api-key"),
                bodies: self.bodies.clone(),
            };
            let router = axum::Router::new()
                .route(
                    "/health",
                    axum::routing::get(|axum::extract::State(a): axum::extract::State<App>, h: HeaderMap| async move {
                        if h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {}", a.key)) {
                            StatusCode::OK
                        } else {
                            StatusCode::UNAUTHORIZED
                        }
                    }),
                )
                .route(
                    "/v1/chat/completions",
                    axum::routing::post(|axum::extract::State(a): axum::extract::State<App>, axum::Json(b): axum::Json<serde_json::Value>| async move {
                        a.bodies.lock().unwrap().push(b);
                        let ev = serde_json::json!({"choices":[{"delta":{"content":"Hôm nay trời đẹp."},"finish_reason":null}]});
                        let end = serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}]});
                        axum::response::Response::builder()
                            .header("content-type", "text/event-stream")
                            .body(axum::body::Body::from(format!("data: {ev}\n\ndata: {end}\n\ndata: [DONE]\n\n")))
                            .unwrap()
                    }),
                )
                .with_state(app);
            let l = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
            l.set_nonblocking(true).unwrap();
            let h = tokio::spawn(async move {
                let _ = axum::serve(tokio::net::TcpListener::from_std(l).unwrap(), router).await;
            });
            Ok(Box::new(Child(h, 50_000 + u32::from(port))))
        }
        fn kill_stale(&self, _pid: u32, _name: &str) {}
    }
}

#[tokio::test]
async fn ac_023_16_runner_request_is_the_apps_own_engine_request() {
    use flashtrans_ai_lib::translate::context::ContextStore;
    use flashtrans_ai_lib::translate::engine::{ChunkSink, ConfigSource, Engine, Job};
    use flashtrans_ai_lib::translate::glossary::GlossaryStore;
    use flashtrans_ai_lib::translate::llama::{Sidecar, SidecarConfig, set_eval_seed};
    use tokio_util::sync::CancellationToken;

    struct Cfg(SidecarConfig);
    impl ConfigSource for Cfg {
        fn sidecar_config(&self) -> flashtrans_ai_lib::error::Result<SidecarConfig> {
            Ok(self.0.clone())
        }
    }
    struct Quiet;
    impl ChunkSink for Quiet {
        fn chunk(&self, _: u64, _: &str) {}
    }

    set_eval_seed(Some(42));
    let d = tempfile::TempDir::new().unwrap();
    let gguf = d.path().join("model.gguf");
    std::fs::write(&gguf, b"x").unwrap();
    let text = "今日はいい天気ですね。";

    // 1. through the runner's backend
    let bodies = Arc::new(Mutex::new(vec![]));
    let provider = EngineProvider {
        host: Arc::new(fake_llama::Host {
            bodies: bodies.clone(),
        }),
        threads_setting: 2,
        physical_cores: 4,
    };
    let mut s = provider
        .open("qwen3-1.7b-q4km", &gguf, Path::new("llama-server"))
        .unwrap();
    assert_eq!(
        s.translate(text, Lang::Ja, Lang::Vi).await.unwrap(),
        "Hôm nay trời đẹp."
    );
    s.shutdown();

    // 2. the app's Engine used directly
    let bodies2 = Arc::new(Mutex::new(vec![]));
    let cfg = SidecarConfig {
        model_id: "qwen3-1.7b-q4km".into(),
        prompt_family: None,
        model_path: gguf.clone(),
        threads: 1,
        threads_setting: 2,
        ctx_size: flashtrans_ai_lib::pipeline_commands::CTX_SIZE,
        compute: flashtrans_ai_lib::compute::ComputeDevice::Cpu,
    };
    let engine = Engine::new(
        Sidecar::new(
            Arc::new(fake_llama::Host {
                bodies: bodies2.clone(),
            }),
            PathBuf::from("llama-server"),
            d.path().join("p.pid"),
        ),
        Arc::new(Cfg(cfg)),
        Arc::new(ContextStore::open(d.path().join("c.json"))),
        Arc::new(GlossaryStore::open(d.path().join("g.json"))),
    );
    let job = Job {
        id: 1,
        text: text.into(),
        source: Lang::Ja,
        target: Lang::Vi,
        previous: vec![],
    };
    engine
        .translate(&job, &CancellationToken::new(), &Quiet)
        .await
        .unwrap();
    engine.sidecar().shutdown();
    set_eval_seed(None);

    let (a, b) = (
        bodies.lock().unwrap()[0].clone(),
        bodies2.lock().unwrap()[0].clone(),
    );
    assert_eq!(a, b, "identical request body");
    assert_eq!(a["seed"], 42, "the eval pins the sampling seed");
    assert!(a["messages"].to_string().contains(text));
    // No private copy of the prompt in the eval code (AC-023-16).
    for f in ["runner.rs", "real.rs", "mod.rs"] {
        let src = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/eval_support")
                .join(f),
        )
        .unwrap();
        assert!(
            !src.contains("professional translator") && !src.contains("Text to translate"),
            "{f}"
        );
    }
    let _: HashMap<(), ()> = HashMap::new();
}
