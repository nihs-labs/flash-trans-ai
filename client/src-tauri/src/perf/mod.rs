//! Latency / RAM measurement harness (SPEC-021 §4.1).
//!
//! Pure logic only: the recorder, p50 / p95 statistics and the threshold check
//! run in `test:all` with a fake clock. Measuring a real model is
//! `tests/perf_real.rs` (`pnpm eval:perf`), which never runs in CI and writes
//! its report to a git-ignored folder on this machine — nothing is sent
//! anywhere (ADR-004).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

use crate::pipeline::runner::{Events, OcrEvent, PipelineState};
use crate::translate::engine::{Done, Job};

/// Milliseconds since an arbitrary start; a fake in tests.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// The 4 marks of one job (AC-021-01).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct JobMarks {
    pub job_id: u64,
    pub t_change: u64,
    pub t_ocr: u64,
    pub t_first_chunk: Option<u64>,
    pub t_done: Option<u64>,
}

#[derive(Default)]
struct Rec {
    pending_change: Option<u64>,
    jobs: BTreeMap<u64, JobMarks>,
}

/// Sits between the pipeline and its real [`Events`] and stamps every job.
pub struct LatencyRecorder {
    clock: Arc<dyn Clock>,
    inner: Option<Arc<dyn Events>>,
    rec: Mutex<Rec>,
}

impl LatencyRecorder {
    pub fn new(clock: Arc<dyn Clock>, inner: Option<Arc<dyn Events>>) -> Self {
        Self {
            clock,
            inner,
            rec: Mutex::new(Rec::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Rec> {
        self.rec.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The source image just changed (T0 of the next job).
    pub fn mark_change(&self) {
        let now = self.clock.now_ms();
        self.lock().pending_change = Some(now);
    }

    pub fn jobs(&self) -> Vec<JobMarks> {
        self.lock().jobs.values().cloned().collect()
    }

    /// p50 / p95 over finished jobs; jobs that never finished although a newer
    /// one exists were superseded (AC-002-07) and are only counted
    /// (AC-021-02).
    pub fn stats(&self) -> Stats {
        let g = self.lock();
        let newest = g.jobs.keys().next_back().copied();
        let (mut ocr, mut first, mut done) = (vec![], vec![], vec![]);
        let mut cancelled = 0;
        for j in g.jobs.values() {
            match j.t_done {
                Some(d) => {
                    ocr.push(j.t_ocr - j.t_change);
                    first.push(j.t_first_chunk.unwrap_or(d) - j.t_change);
                    done.push(d - j.t_change);
                }
                None if Some(j.job_id) != newest => cancelled += 1,
                None => {}
            }
        }
        Stats {
            finished: done.len(),
            cancelled,
            ocr: Percentiles::of(&mut ocr),
            first_chunk: Percentiles::of(&mut first),
            done: Percentiles::of(&mut done),
        }
    }
}

impl Events for LatencyRecorder {
    fn state(&self, s: &PipelineState) {
        if let Some(i) = &self.inner {
            i.state(s);
        }
    }
    fn ocr(&self, e: &OcrEvent) {
        let now = self.clock.now_ms();
        {
            let mut g = self.lock();
            let t_change = g.pending_change.take().unwrap_or(now);
            g.jobs.insert(
                e.job_id,
                JobMarks {
                    job_id: e.job_id,
                    t_change,
                    t_ocr: now,
                    ..Default::default()
                },
            );
        }
        if let Some(i) = &self.inner {
            i.ocr(e);
        }
    }
    fn chunk(&self, job_id: u64, text_so_far: &str) {
        let now = self.clock.now_ms();
        if let Some(j) = self.lock().jobs.get_mut(&job_id) {
            j.t_first_chunk.get_or_insert(now);
        }
        if let Some(i) = &self.inner {
            i.chunk(job_id, text_so_far);
        }
    }
    fn done(&self, d: &Done) {
        let now = self.clock.now_ms();
        if let Some(j) = self.lock().jobs.get_mut(&d.job_id) {
            j.t_done = Some(now);
        }
        if let Some(i) = &self.inner {
            i.done(d);
        }
    }
    fn job_error(&self, job_id: u64, message: &str) {
        if let Some(i) = &self.inner {
            i.job_error(job_id, message);
        }
    }
    fn finished(&self, job: &Job, done: &Done) {
        if let Some(i) = &self.inner {
            i.finished(job, done);
        }
    }
    fn block_done(&self, job_id: u64, index: usize, text: &str, kept: bool) {
        if let Some(i) = &self.inner {
            i.block_done(job_id, index, text, kept);
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Percentiles {
    pub p50: u64,
    pub p95: u64,
}

impl Percentiles {
    /// Nearest-rank percentiles; empty → 0.
    pub fn of(v: &mut [u64]) -> Self {
        v.sort_unstable();
        let at = |p: f64| {
            if v.is_empty() {
                0
            } else {
                v[((p * v.len() as f64).ceil() as usize).clamp(1, v.len()) - 1]
            }
        };
        Self {
            p50: at(0.50),
            p95: at(0.95),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub finished: usize,
    /// Superseded jobs, reported apart (AC-021-02).
    pub cancelled: usize,
    pub ocr: Percentiles,
    pub first_chunk: Percentiles,
    pub done: Percentiles,
}

impl Stats {
    /// Flat metric names shared with `thresholds.json` → `perf.<model_id>`.
    pub fn metrics(&self) -> BTreeMap<String, f64> {
        let mut m = BTreeMap::new();
        for (name, p) in [
            ("ocr", self.ocr),
            ("first_chunk", self.first_chunk),
            ("done", self.done),
        ] {
            m.insert(format!("{name}_p50_ms"), p.p50 as f64);
            m.insert(format!("{name}_p95_ms"), p.p95 as f64);
        }
        m
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Violation {
    pub metric: String,
    pub value: f64,
    pub limit: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcome {
    pub violations: Vec<Violation>,
    pub warnings: Vec<String>,
}

impl Outcome {
    /// Non-zero when any metric is over its limit (AC-021-03).
    pub fn exit_code(&self) -> i32 {
        i32::from(!self.violations.is_empty())
    }
}

/// Compares `metrics` with `thresholds["perf"][model_id]` (a map metric →
/// maximum). A model without an entry is not a failure (AC-021-04). The limits
/// are for the device the entry names (`device`, default `auto`).
pub fn check_thresholds(
    metrics: &BTreeMap<String, f64>,
    thresholds: &Value,
    model_id: &str,
) -> Outcome {
    check_thresholds_on(metrics, thresholds, model_id, "auto", "auto")
}

/// [`check_thresholds`] for a run asked for `compute_setting` that ended on
/// `compute_device`: a report with another setting than the one in
/// `perf.<model_id>.device` only warns, and so does a run that was asked for
/// `cpu` / `gpu` but ran on something else, e.g. after a fall back (SPEC-044
/// AC-044-55).
pub fn check_thresholds_on(
    metrics: &BTreeMap<String, f64>,
    thresholds: &Value,
    model_id: &str,
    compute_setting: &str,
    compute_device: &str,
) -> Outcome {
    let mut out = Outcome::default();
    let Some(limits) = thresholds["perf"][model_id].as_object() else {
        out.warnings.push(format!("no threshold for {model_id}"));
        return out;
    };
    let wanted = limits
        .get("device")
        .and_then(Value::as_str)
        .unwrap_or("auto");
    if wanted != compute_setting {
        out.warnings.push(format!(
            "limits of {model_id} are for device `{wanted}`, this run was set to `{compute_setting}`: not compared"
        ));
        return out;
    }
    if matches!(compute_setting, "cpu" | "gpu") && compute_device != compute_setting {
        out.warnings.push(format!(
            "the effective device `{compute_device}` differs from the setting `{compute_setting}`: not compared"
        ));
        return out;
    }
    for (metric, limit) in limits {
        let (Some(limit), Some(value)) = (limit.as_f64(), metrics.get(metric)) else {
            continue; // `_comment…` keys and metrics this run did not measure
        };
        if *value > limit {
            out.violations.push(Violation {
                metric: metric.clone(),
                value: *value,
                limit,
            });
        }
    }
    out
}

/// What `pnpm eval:perf` writes (AC-021-05).
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub model_id: String,
    pub sentences: usize,
    pub stats: Stats,
    /// Peak resident memory of `llama-server` (MB), sampled every 100 ms.
    pub rss_peak_mb: f64,
    /// Time to load the model until `/health` is OK (ms).
    pub load_ms: u64,
    /// Second pass over the same sentences (served from the cache).
    pub cached_done_p95_ms: u64,
    pub outcome: Outcome,
    /// Device the run used: `cpu`, `gpu` or `hybrid` (SPEC-044 AC-044-54).
    pub compute_device: String,
    /// The setting the run was asked for: `auto`, `cpu`, `gpu` or `hybrid`;
    /// the limits are compared by this one (AC-044-55).
    pub compute_setting: String,
    /// `metal`, `vulkan` or `cpu`.
    pub backend: String,
    /// Layers on the GPU.
    pub gpu_layers: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fake(AtomicU64);
    impl Clock for Fake {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }
    impl Fake {
        fn set(&self, v: u64) {
            self.0.store(v, Ordering::SeqCst);
        }
    }

    fn ocr_ev(id: u64) -> OcrEvent {
        OcrEvent {
            job_id: id,
            text: "x".into(),
            source: None,
            target: crate::lang::Lang::Vi,
            ms: 0,
            blocks: vec![],
            ocr_only: false,
            original: None,
        }
    }
    fn done_ev(id: u64) -> Done {
        Done {
            job_id: id,
            text: "y".into(),
            ms: 0,
            cached: false,
            suspicious: false,
            note: None,
            kept: Default::default(),
        }
    }

    fn run_job(r: &LatencyRecorder, c: &Fake, id: u64, t0: u64, ocr: u64, first: u64, done: u64) {
        c.set(t0);
        r.mark_change();
        c.set(ocr);
        r.ocr(&ocr_ev(id));
        c.set(first);
        r.chunk(id, "a");
        r.chunk(id, "ab"); // only the first chunk counts
        c.set(done);
        r.done(&done_ev(id));
    }

    #[test]
    fn ac_021_01_recorder_stamps_four_marks_per_job() {
        let c = Arc::new(Fake(AtomicU64::new(0)));
        let r = LatencyRecorder::new(c.clone(), None);
        run_job(&r, &c, 7, 1000, 1150, 1600, 2300);
        assert_eq!(
            r.jobs(),
            [JobMarks {
                job_id: 7,
                t_change: 1000,
                t_ocr: 1150,
                t_first_chunk: Some(1600),
                t_done: Some(2300),
            }]
        );
    }

    #[test]
    fn ac_021_02_cancelled_jobs_are_counted_apart_from_percentiles() {
        let c = Arc::new(Fake(AtomicU64::new(0)));
        let r = LatencyRecorder::new(c.clone(), None);
        run_job(&r, &c, 1, 0, 10, 100, 1000);
        // Jobs 2 and 3: OCR done, then superseded (no chunk / done ever).
        for id in [2, 3] {
            c.set(id * 1000);
            r.mark_change();
            r.ocr(&ocr_ev(id));
        }
        run_job(&r, &c, 4, 4000, 4010, 4100, 6000);
        run_job(&r, &c, 5, 7000, 7010, 7100, 7500);
        let s = r.stats();
        assert_eq!((s.finished, s.cancelled), (3, 2));
        // Done latencies: 1000, 2000, 500 → p50 = 1000, p95 = 2000.
        assert_eq!(
            s.done,
            Percentiles {
                p50: 1000,
                p95: 2000
            }
        );
        assert_eq!(s.first_chunk.p50, 100);
        // The newest job still in flight is not "cancelled".
        c.set(8000);
        r.mark_change();
        r.ocr(&ocr_ev(6));
        assert_eq!(r.stats().cancelled, 2);
    }

    #[test]
    fn ac_021_01_recorder_forwards_every_event_to_the_real_sink() {
        #[derive(Default)]
        struct Sink(Mutex<Vec<&'static str>>);
        impl Events for Sink {
            fn state(&self, _: &PipelineState) {
                self.0.lock().unwrap().push("state");
            }
            fn ocr(&self, _: &OcrEvent) {
                self.0.lock().unwrap().push("ocr");
            }
            fn chunk(&self, _: u64, _: &str) {
                self.0.lock().unwrap().push("chunk");
            }
            fn done(&self, _: &Done) {
                self.0.lock().unwrap().push("done");
            }
            fn job_error(&self, _: u64, _: &str) {
                self.0.lock().unwrap().push("error");
            }
        }
        let sink = Arc::new(Sink::default());
        let c = Arc::new(Fake(AtomicU64::new(0)));
        let r = LatencyRecorder::new(c.clone(), Some(sink.clone()));
        run_job(&r, &c, 1, 0, 1, 2, 3);
        r.job_error(1, "x");
        assert_eq!(
            *sink.0.lock().unwrap(),
            ["ocr", "chunk", "chunk", "done", "error"]
        );
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let mut v: Vec<u64> = (1..=100).collect();
        assert_eq!(Percentiles::of(&mut v), Percentiles { p50: 50, p95: 95 });
        assert_eq!(Percentiles::of(&mut []), Percentiles::default());
        assert_eq!(Percentiles::of(&mut [7]), Percentiles { p50: 7, p95: 7 });
    }

    fn metrics(done_p95: f64, rss: f64) -> BTreeMap<String, f64> {
        BTreeMap::from([
            ("done_p95_ms".to_string(), done_p95),
            ("rss_peak_mb".to_string(), rss),
        ])
    }

    #[test]
    fn ac_021_03_metrics_over_their_limit_are_listed_and_fail_the_run() {
        let th = serde_json::json!({"perf": {"m1": {
            "_comment": "text", "done_p95_ms": 2500, "rss_peak_mb": 1600, "unmeasured_ms": 1
        }}});
        let ok = check_thresholds(&metrics(2400.0, 1500.0), &th, "m1");
        assert!(ok.violations.is_empty() && ok.warnings.is_empty());
        assert_eq!(ok.exit_code(), 0);
        let bad = check_thresholds(&metrics(3000.0, 1700.0), &th, "m1");
        assert_eq!(
            bad.violations,
            [
                Violation {
                    metric: "done_p95_ms".into(),
                    value: 3000.0,
                    limit: 2500.0
                },
                Violation {
                    metric: "rss_peak_mb".into(),
                    value: 1700.0,
                    limit: 1600.0
                },
            ]
        );
        assert_eq!(bad.exit_code(), 1);
    }

    #[test]
    fn ac_021_04_model_without_thresholds_warns_but_passes() {
        let th = serde_json::json!({"ocr": {}});
        let o = check_thresholds(&metrics(99999.0, 99999.0), &th, "translategemma-4b-q4km");
        assert_eq!(o.exit_code(), 0);
        assert_eq!(o.warnings, ["no threshold for translategemma-4b-q4km"]);
        let th = serde_json::json!({"perf": {"other": {"done_p95_ms": 1}}});
        assert_eq!(
            check_thresholds(&metrics(5.0, 5.0), &th, "m").exit_code(),
            0
        );
    }

    #[test]
    fn ac_044_55_limits_are_only_compared_with_a_report_of_the_same_device() {
        let th = serde_json::json!({"perf": {
            "m1": {"done_p95_ms": 2500},
            "m2": {"device": "cpu", "done_p95_ms": 2500}
        }});
        let slow = metrics(9000.0, 1.0);
        // Same device (default `auto`): compared.
        assert_eq!(
            check_thresholds_on(&slow, &th, "m1", "auto", "gpu").exit_code(),
            1
        );
        // Another device: a warning, never a failure.
        let o = check_thresholds_on(&slow, &th, "m1", "cpu", "cpu");
        assert_eq!(o.exit_code(), 0);
        assert_eq!(o.warnings.len(), 1);
        // The entry names `cpu`.
        assert_eq!(
            check_thresholds_on(&slow, &th, "m2", "cpu", "cpu").exit_code(),
            1
        );
        let o = check_thresholds_on(&slow, &th, "m2", "auto", "cpu");
        assert_eq!((o.exit_code(), o.warnings.len()), (0, 1));
    }

    #[test]
    fn ac_044_55_a_run_that_fell_back_is_not_compared_with_the_limits_of_its_setting() {
        let th = serde_json::json!({"perf": {"m": {"device": "gpu", "done_p95_ms": 2500}}});
        let slow = metrics(9000.0, 1.0);
        // Asked for the GPU and got it: compared.
        assert_eq!(
            check_thresholds_on(&slow, &th, "m", "gpu", "gpu").exit_code(),
            1
        );
        // Asked for the GPU, fell back to the CPU: a warning only.
        let o = check_thresholds_on(&slow, &th, "m", "gpu", "cpu");
        assert_eq!(o.exit_code(), 0);
        assert!(o.warnings[0].contains("differs"));
    }
}
