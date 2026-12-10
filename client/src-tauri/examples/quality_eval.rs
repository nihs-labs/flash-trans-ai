//! `pnpm eval` (SPEC-023): quality regression gate with real models.
//!
//!   cargo run -p flashtrans-ai --example quality_eval -- [options]
//!
//! Options: `--only ocr|translate`, `--model <id>` (repeatable), `--set flores200|short`,
//! `--direction ja-vi`, `--limit N`, `--require <id>` (repeatable), `--strict`,
//! `--timeout-s N`, `--no-latest` (do not touch `reports/latest.json`).
//! Environment: `FLASHTRANS_MODELS_DIR`, `FLASHTRANS_EVAL_THREADS`, `FLASHTRANS_LLAMA_SERVER`.
//! Exit codes: 0 ok, 1 below threshold, 2 error / nothing measured, 130 cancelled.

#[path = "../tests/eval_support/mod.rs"]
mod eval_support;
#[path = "../tests/ocr_support/mod.rs"]
mod ocr_support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eval_support::data::Data;
use eval_support::real::EngineProvider;
use eval_support::report::{self, Machine, ModelInfo, Report};
use eval_support::runner::{self, Env, OcrCase, OcrEngineEntry, Options};
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::translate::llama::{OsProcessHost, locate_binary, set_eval_seed};

fn parse_args() -> Result<(Options, bool), String> {
    let mut o = Options::default();
    let mut no_latest = false;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or(format!("{a} cần một giá trị"));
        match a.as_str() {
            "--only" => o.only = Some(val()?),
            "--model" | "--models" => o.models.extend(val()?.split(',').map(str::to_string)),
            "--set" => o.set = Some(val()?),
            "--direction" => o.direction = Some(val()?),
            "--limit" => o.limit = Some(val()?.parse().map_err(|_| "--limit cần số")?),
            "--require" => o.require.push(val()?),
            "--strict" => o.strict = true,
            "--timeout-s" => {
                o.timeout = Duration::from_secs(val()?.parse().map_err(|_| "--timeout-s cần số")?)
            }
            "--no-latest" => no_latest = true,
            other => return Err(format!("tham số không hợp lệ: {other}")),
        }
    }
    Ok((o, no_latest))
}

fn models_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FLASHTRANS_MODELS_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/io.github.nihs-labs.flashtransai/models")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or(home)
            .join("io.github.nihs-labs.flashtransai/models")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or(home.join(".local/share"))
            .join("io.github.nihs-labs.flashtransai/models")
    }
}

fn ocr_entries() -> (Vec<OcrCase>, Vec<OcrEngineEntry>) {
    let fx = Arc::new(ocr_support::fixtures());
    let cases = fx
        .iter()
        .map(|f| OcrCase {
            name: f.name.clone(),
            lang: f.lang,
            truth: f.truth.clone(),
        })
        .collect();
    let mut entries: Vec<OcrEngineEntry> = vec![];
    let native = if cfg!(target_os = "macos") {
        Some("vision")
    } else if cfg!(windows) {
        Some("windows")
    } else {
        None
    };
    for name in ["vision", "windows"] {
        if Some(name) == native {
            let svc = Arc::new(flashtrans_ai_lib::ocr::OcrService::new(
                Arc::new(ocr_support::FixedModel(None)),
                0,
            ));
            let fx = fx.clone();
            entries.push(OcrEngineEntry {
                engine: name.into(),
                unavailable: None,
                langs: Lang::ALL.to_vec(),
                read: Box::new(move |i| {
                    let f = &fx[i];
                    svc.read(&f.frame, Some(f.lang))
                        .map(|o| o.text)
                        .map_err(|e| e.to_string())
                }),
            });
        } else {
            entries.push(OcrEngineEntry {
                engine: name.into(),
                unavailable: Some("không hỗ trợ trên hệ điều hành này".into()),
                langs: vec![],
                read: Box::new(|_| Err("n/a".into())),
            });
        }
    }
    let paddle = ocr_support::paddle_model_dir().map(|d| {
        let threads = std::env::var("FLASHTRANS_OCR_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);
        Arc::new(ocr_support::paddle_service(d, threads))
    });
    let fxp = fx.clone();
    entries.push(OcrEngineEntry {
        engine: "paddleocr".into(),
        unavailable: paddle
            .is_none()
            .then(|| "chưa tải model PaddleOCR (Thư viện trong app)".into()),
        langs: vec![Lang::Ja, Lang::En],
        read: Box::new(move |i| {
            let f = &fxp[i];
            match &paddle {
                Some(s) => s
                    .read(&f.frame, Some(f.lang))
                    .map(|o| o.text)
                    .map_err(|e| e.to_string()),
                None => Err("n/a".into()),
            }
        }),
    });
    (cases, entries)
}

fn git_commit(root: &std::path::Path) -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn llama_version(root: &std::path::Path) -> String {
    std::fs::read_to_string(root.join("scripts/fetch-llama.sh"))
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                l.strip_prefix("VERSION=")
                    .map(|v| v.trim_matches('"').to_string())
            })
        })
        .unwrap_or_default()
}

#[tokio::main]
async fn main() {
    let (opts, no_latest) = match parse_args() {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let root = eval_support::repo_root();
    let started = std::time::Instant::now();
    set_eval_seed(Some(42));
    let load = |p: &str| -> serde_json::Value {
        serde_json::from_str(
            &std::fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}")),
        )
        .unwrap_or_else(|e| panic!("{p}: {e}"))
    };
    let data = Data::load(&root.join("tests/eval")).unwrap_or_else(|e| {
        eprintln!("dữ liệu eval hỏng: {e}");
        std::process::exit(2);
    });
    let physical = sysinfo::System::physical_core_count().unwrap_or(2) as u32;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let c = cancel.clone();
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            eprintln!("\nbị huỷ (Ctrl+C), đang dừng llama-server…");
            c.store(true, Ordering::SeqCst);
        });
    }
    let (ocr_cases, ocr) = if opts.only.as_deref() == Some("translate") {
        (vec![], vec![])
    } else {
        ocr_entries()
    };
    let threads = std::env::var("FLASHTRANS_EVAL_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let env = Env {
        models_dir: models_dir(),
        catalog: load("src-tauri/resources/model-catalog.json"),
        thresholds: load("tests/eval/thresholds.json"),
        data,
        llama: locate_binary(),
        free_ram_mb: Box::new(|| {
            let Ok(mut s) = sysinfo::System::new() else {
                return u64::MAX;
            };
            s.refresh_memory();
            s.available_memory() / (1024 * 1024)
        }),
        provider: Box::new(EngineProvider {
            host: Arc::new(OsProcessHost::new()),
            threads_setting: threads,
            physical_cores: physical,
        }),
        ocr,
        ocr_cases,
        cer: ocr_support::cer,
        cancel,
    };
    let out = runner::run(&env, &opts).await;

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut sys = sysinfo::System::new().expect("sysinfo");
    sys.refresh_cpu_all();
    sys.refresh_memory();
    let inputs = report::compute_inputs(&root).unwrap_or_else(|e| {
        eprintln!("không tính được inputs_sha256: {e}");
        std::process::exit(2);
    });
    let mut notes = vec![];
    if opts.limit.is_some() {
        notes.push("chạy thử (--limit) — không so ngưỡng".to_string());
    }
    if env.data.short.is_empty() {
        notes.push(
            "bộ câu ngắn chưa có (khung, chờ người viết/duyệt): chưa đo, chưa có chrf_min_short"
                .into(),
        );
    }
    let mut rep = Report {
        schema: report::schema_for(&out.sandbox),
        generated_at: report::utc_stamp(secs).1,
        commit: git_commit(&root),
        machine: Machine {
            cpu: sys
                .cpus()
                .first()
                .map(|c| c.brand().to_string())
                .unwrap_or_default(),
            physical_cores: physical,
            ram_mb: sys.total_memory() / (1024 * 1024),
            os: format!(
                "{} {}",
                sysinfo::System::name().unwrap_or_default(),
                sysinfo::System::os_version().unwrap_or_default()
            ),
        },
        llama_server: llama_version(&root),
        sandbox: out.sandbox.clone(),
        models: out
            .models
            .iter()
            .map(|(id, sha, size)| ModelInfo {
                id: id.clone(),
                sha256: sha.clone(),
                size: *size,
            })
            .collect(),
        inputs_sha256: inputs,
        partial: opts.limit.is_some(),
        cancelled: out.cancelled,
        duration_s: started.elapsed().as_secs_f64(),
        notes,
        pass: report::is_pass(&out.rows),
        rewrite: None,
        rows: out.rows,
    };
    rep.pass = report::is_pass(&rep.rows);

    println!(
        "\n{:<12} {:<22} {:<9} {:<8} {:>7} / {:<7}",
        "status", "model", "set", "dir", "value", "min"
    );
    for r in &rep.rows {
        println!("{}", r.line());
    }
    for n in &rep.notes {
        println!("ghi chú: {n}");
    }
    let code = report::exit_code(&rep, opts.strict);
    if code == 2
        && !rep.rows.iter().any(report::measured)
        && !rep.rows.iter().any(|r| r.status == report::Status::Error)
    {
        eprintln!("không có gì để đánh giá (mọi dòng đều SKIP)");
    }
    match report::write_out(&root.join("tests/eval/out"), &rep, secs) {
        Ok(p) => println!("báo cáo: {}", p.display()),
        Err(e) => eprintln!("không ghi được báo cáo: {e}"),
    }
    if let Ok(p) = std::env::var("GITHUB_STEP_SUMMARY") {
        let _ = report::append_summary(std::path::Path::new(&p), &rep);
    }
    // Only a complete, uncancelled run may replace the committed report (AC-023-35).
    if !no_latest && !rep.partial && !rep.cancelled && code != 2 {
        let p = root.join("tests/eval/reports/latest.json");
        match report::write_latest(&p, &rep) {
            Ok(()) => println!("đã cập nhật {} — nhớ commit", p.display()),
            Err(e) => eprintln!("không ghi được latest.json: {e}"),
        }
    }
    std::process::exit(code);
}
