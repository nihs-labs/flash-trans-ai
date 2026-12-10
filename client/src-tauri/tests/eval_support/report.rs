//! Report types, status rules, exit codes, inputs hash and the committed
//! `reports/latest.json` (SPEC-023 §4.3, §4.4, §6.2).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[serde(rename = "PASS")]
    Pass,
    #[serde(rename = "FAIL")]
    Fail,
    #[serde(rename = "SKIP")]
    Skip,
    #[serde(rename = "NO-THRESHOLD")]
    NoThreshold,
    #[serde(rename = "ERROR")]
    Error,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Skip => "SKIP",
            Status::NoThreshold => "NO-THRESHOLD",
            Status::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sentence {
    pub id: String,
    pub source: String,
    pub reference: String,
    pub output: String,
    pub chrf: f64,
    pub unclean: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Row {
    /// `translate` or `ocr`.
    pub kind: String,
    /// Model id (translate) or OCR engine.
    pub model: String,
    /// `flores200`, `short` or `ocr`; `*` for a whole model / engine.
    pub set: String,
    /// Direction `ja-vi`, language `ja` (OCR), `unclean` or `*`.
    pub dir: String,
    pub status: Status,
    /// `chrf`, `cer_pct` or `unclean_count`.
    pub metric: String,
    pub value: Option<f64>,
    pub threshold: Option<f64>,
    pub delta: Option<f64>,
    pub n: usize,
    pub unclean: BTreeMap<String, usize>,
    pub p50_ms: Option<u64>,
    pub p95_ms: Option<u64>,
    pub rss_peak_mb: Option<u64>,
    pub note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sentences: Vec<Sentence>,
}

impl Row {
    pub fn new(kind: &str, model: &str, set: &str, dir: &str, metric: &str) -> Row {
        Row {
            kind: kind.into(),
            model: model.into(),
            set: set.into(),
            dir: dir.into(),
            status: Status::Skip,
            metric: metric.into(),
            value: None,
            threshold: None,
            delta: None,
            n: 0,
            unclean: BTreeMap::new(),
            p50_ms: None,
            p95_ms: None,
            rss_peak_mb: None,
            note: String::new(),
            sentences: Vec::new(),
        }
    }

    pub fn with(mut self, status: Status, note: impl Into<String>) -> Row {
        self.status = status;
        self.note = note.into();
        self
    }

    /// One console / summary line.
    pub fn line(&self) -> String {
        let num = |v: Option<f64>| v.map_or("—".to_string(), |x| format!("{x:.1}"));
        let delta = self.delta.map_or(String::new(), |d| format!(" ({d:+.1})"));
        format!(
            "{:<12} {:<22} {:<9} {:<8} {:>7} / {:<7}{} {}",
            self.status.label(),
            self.model,
            self.set,
            self.dir,
            num(self.value),
            num(self.threshold),
            delta,
            self.note
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Machine {
    pub cpu: String,
    pub physical_cores: u32,
    pub ram_mb: u64,
    pub os: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    /// 2 = the report names the sandbox (AC-027-19); 1 = older report without it.
    pub schema: u32,
    pub generated_at: String,
    pub commit: String,
    pub machine: Machine,
    pub llama_server: String,
    /// Sandbox mechanism of the sidecar (`macos_seatbelt`, `windows_appcontainer`,
    /// `linux_seccomp_landlock`, `linux_seccomp`) or `off` (AC-027-19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    pub models: Vec<ModelInfo>,
    pub inputs_sha256: BTreeMap<String, String>,
    /// `--limit` run: thresholds are not compared.
    pub partial: bool,
    pub cancelled: bool,
    pub duration_s: f64,
    pub notes: Vec<String>,
    pub rows: Vec<Row>,
    pub pass: bool,
    /// SPEC-041: rows of `pnpm eval --only rewrite` per model, written by the
    /// Node runner. This runner never produces it, only keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite: Option<serde_json::Value>,
}

/// Report `sandbox` value from `SandboxStatus::mechanism` (`None` = off / unavailable).
pub fn sandbox_name(mechanism: Option<String>) -> String {
    mechanism.unwrap_or_else(|| "off".into())
}

/// `schema` for a report: 2 when it names the sandbox, 1 otherwise.
pub fn schema_for(sandbox: &Option<String>) -> u32 {
    if sandbox.is_some() { 2 } else { 1 }
}

/// A row that produced a number.
pub fn measured(r: &Row) -> bool {
    r.value.is_some()
}

/// 0 ok, 1 below threshold, 2 error / nothing measured, 130 cancelled (§6.2).
pub fn exit_for(rows: &[Row], cancelled: bool, partial: bool, strict: bool) -> i32 {
    if cancelled {
        return 130;
    }
    let has = |s: Status| rows.iter().any(|r| r.status == s);
    if has(Status::Fail) || (strict && !partial && has(Status::NoThreshold)) {
        return 1;
    }
    if has(Status::Error) || !rows.iter().any(measured) {
        return 2;
    }
    0
}

pub fn exit_code(rep: &Report, strict: bool) -> i32 {
    exit_for(&rep.rows, rep.cancelled, rep.partial, strict)
}

/// Appends the Markdown table to `path` (`GITHUB_STEP_SUMMARY`, AC-023-32).
pub fn append_summary(path: &Path, rep: &Report) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(markdown(rep).as_bytes())
}

pub fn is_pass(rows: &[Row]) -> bool {
    !rows
        .iter()
        .any(|r| matches!(r.status, Status::Fail | Status::Error))
}

/// Markdown table for `GITHUB_STEP_SUMMARY`; failures first (AC-023-32).
pub fn markdown(rep: &Report) -> String {
    let mut rows: Vec<&Row> = rep.rows.iter().collect();
    rows.sort_by_key(|r| r.status != Status::Fail);
    let mut s = String::from("## FlashTransAI eval\n\n");
    if rep.partial {
        s.push_str("_Chạy thử (--limit) — không so ngưỡng._\n\n");
    }
    s.push_str("| Trạng thái | Model / engine | Bộ | Chiều | Số đo | Ngưỡng | Chênh | Ghi chú |\n|---|---|---|---|---|---|---|---|\n");
    let num = |v: Option<f64>| v.map_or("—".to_string(), |x| format!("{x:.1}"));
    for r in rows {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
            r.status.label(),
            r.model,
            r.set,
            r.dir,
            num(r.value),
            num(r.threshold),
            r.delta.map_or("—".into(), |d| format!("{d:+.1}")),
            r.note.replace('|', "/")
        ));
    }
    s
}

// ---- inputs hash (AC-023-35) -------------------------------------------------

/// Files whose change invalidates the committed report, relative to the repo root.
pub const INPUT_FILES: [&str; 10] = [
    "src-tauri/src/translate/prompt.rs",
    "src-tauri/src/translate/postprocess.rs",
    "src-tauri/resources/model-catalog.json",
    "scripts/fetch-llama.sh",
    "tests/eval/translate/flores200/MANIFEST.json",
    "tests/eval/translate/flores200/vie_Latn.devtest.100.txt",
    "tests/eval/translate/flores200/eng_Latn.devtest.100.txt",
    "tests/eval/translate/flores200/jpn_Jpan.devtest.100.txt",
    "tests/eval/translate/short/short.jsonl",
    "tests/eval/translate/fixtures/chrf-sacrebleu.json",
];
pub const THRESHOLDS_KEY: &str = "tests/eval/thresholds.json#ocr+translate";

fn sha_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Compact JSON with sorted keys; mirrored by `scripts/check-eval-report.mjs`.
pub fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let body: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", Value::String((*k).clone()), canonical(&m[*k])))
                .collect();
            format!("{{{}}}", body.join(","))
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        // 57.0 and 57 must hash alike: Node prints whole numbers without ".0".
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        other => other.to_string(),
    }
}

/// Only the `ocr` and `translate` sections: the `perf` ceilings belong to
/// SPEC-021 and must not invalidate the quality report.
pub fn thresholds_hash(thresholds: &Value) -> String {
    let sub = serde_json::json!({"ocr": thresholds["ocr"], "translate": thresholds["translate"]});
    sha_hex(canonical(&sub).as_bytes())
}

pub fn compute_inputs(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut m = BTreeMap::new();
    for f in INPUT_FILES {
        let b = std::fs::read(root.join(f)).map_err(|e| format!("{f}: {e}"))?;
        m.insert(f.to_string(), sha_hex(&b));
    }
    let t = std::fs::read_to_string(root.join("tests/eval/thresholds.json"))
        .map_err(|e| format!("thresholds.json: {e}"))?;
    let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
    m.insert(THRESHOLDS_KEY.to_string(), thresholds_hash(&v));
    Ok(m)
}

// ---- files ---------------------------------------------------------------------

/// `YYYYMMDD-HHMMSS` and ISO timestamp from a unix time (UTC).
pub fn utc_stamp(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, mi, s) = (rem / 3600, rem % 3600 / 60, rem % 60);
    // civil_from_days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        format!("{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}"),
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z"),
    )
}

pub fn write_out(dir: &Path, rep: &Report, secs: u64) -> std::io::Result<std::path::PathBuf> {
    std::fs::create_dir_all(dir)?;
    let p = dir.join(format!("eval-{}Z.json", utc_stamp(secs).0));
    std::fs::write(&p, serde_json::to_string_pretty(rep).unwrap() + "\n")?;
    Ok(p)
}

/// `reports/latest.json`: per-sentence output removed; rows of models that were
/// not measured in this run are kept when the old report used the same inputs
/// and measured them (so `--model X` does not erase the others).
pub fn write_latest(path: &Path, rep: &Report) -> std::io::Result<()> {
    let mut latest = rep.clone();
    for r in &mut latest.rows {
        r.sentences.clear();
    }
    if let Ok(old) = std::fs::read_to_string(path)
        && let Ok(old) = serde_json::from_str::<Report>(&old)
    {
        // The rewrite results do not depend on the inputs of this runner.
        latest.rewrite = old.rewrite.clone();
        // An OCR-only run starts no sidecar: keep the sandbox the models were measured with.
        if latest.sandbox.is_none() {
            latest.sandbox = old.sandbox.clone();
            latest.schema = schema_for(&latest.sandbox);
        }
        if old.inputs_sha256 != rep.inputs_sha256 {
            latest.pass = is_pass(&latest.rows);
            return write_json(path, &latest);
        }
        let key = |r: &Row| {
            (
                r.kind.clone(),
                r.model.clone(),
                r.set.clone(),
                r.dir.clone(),
            )
        };
        let fresh: std::collections::BTreeSet<_> = latest
            .rows
            .iter()
            .filter(|r| measured(r))
            .map(key)
            .collect();
        for r in old.rows {
            if measured(&r) && !fresh.contains(&key(&r)) {
                latest.rows.push(r);
            }
        }
        for m in old.models {
            if !latest.models.iter().any(|x| x.id == m.id) {
                latest.models.push(m);
            }
        }
        // A SKIP / ERROR row of this run must not sit next to numbers kept from before.
        let with_numbers: std::collections::BTreeSet<_> = latest
            .rows
            .iter()
            .filter(|r| measured(r))
            .map(|r| (r.kind.clone(), r.model.clone()))
            .collect();
        latest
            .rows
            .retain(|r| measured(r) || !with_numbers.contains(&(r.kind.clone(), r.model.clone())));
    }
    latest.pass = is_pass(&latest.rows);
    write_json(path, &latest)
}

fn write_json(path: &Path, rep: &Report) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(rep).unwrap() + "\n")
}
