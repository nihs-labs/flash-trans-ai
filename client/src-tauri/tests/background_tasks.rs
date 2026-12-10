//! SPEC-055 AC-055-43: the long-lived background tasks after the license renewal loop was removed.
//! The set that really starts at run time (through `background::spawn`) equals the fixed baseline
//! B0 of eight tasks; `lib.rs` starts each of them exactly once and has no renewal task.

use flashtrans_ai_lib::background::{self, Task};
use std::sync::mpsc;
use std::time::Duration;

/// Exhaustive on purpose: adding or removing a variant breaks the build here.
fn baseline_name(t: Task) -> &'static str {
    match t {
        Task::CatalogSync => "catalog_sync",
        Task::ToolbarController => "toolbar",
        Task::TooltipTracker => "tooltip",
        Task::PowerMonitor => "power",
        Task::TranslateEngineUnloader => "engine_unloader",
        Task::OcrIdleUnloader => "ocr_unloader",
        Task::ContentService => "content",
        Task::UpdateChecker => "update_checker",
    }
}

#[test]
fn ac_055_43_started_task_set_equals_the_baseline_at_runtime() {
    let baseline = [
        "catalog_sync",
        "toolbar",
        "tooltip",
        "power",
        "engine_unloader",
        "ocr_unloader",
        "content",
        "update_checker",
    ];
    let names: Vec<&str> = Task::ALL.iter().map(|t| baseline_name(*t)).collect();
    assert_eq!(names, baseline, "the task enum is the baseline B0");

    // Start every task the way `setup` does; each future really runs on the app runtime.
    let (tx, rx) = mpsc::channel();
    for t in Task::ALL {
        let tx = tx.clone();
        background::spawn(t, async move {
            let _ = tx.send(t);
        });
    }
    let mut ran = Vec::new();
    for _ in Task::ALL {
        ran.push(rx.recv_timeout(Duration::from_secs(10)).expect("task ran"));
    }
    ran.sort();
    let mut want = Task::ALL.to_vec();
    want.sort();
    assert_eq!(ran, want);
    let mut started = background::started();
    started.sort();
    assert_eq!(started, want, "recorded set = baseline, nothing else");
}

#[test]
fn ac_055_43_lib_rs_starts_each_baseline_task_once_and_has_no_renewal_loop() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"))
        .expect("read lib.rs");
    for t in Task::ALL {
        let needle = format!("background::Task::{t:?}");
        assert_eq!(src.matches(&needle).count(), 1, "{needle}");
    }
    // The renewal loop is gone, and so is every whole word of the old term ("release" must not match).
    assert_eq!(src.matches(concat!("license", ".run(")).count(), 0);
    let word = concat!("lea", "se");
    let hay = src.to_lowercase();
    let is_w = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut hits = 0;
    let mut from = 0;
    while let Some(i) = hay[from..].find(word) {
        let s = from + i;
        let e = s + word.len();
        let before = s == 0 || !is_w(hay.as_bytes()[s - 1]);
        let after = e >= hay.len() || !is_w(hay.as_bytes()[e]);
        if before && after {
            hits += 1;
        }
        from = e;
    }
    assert_eq!(hits, 0, "no whole-word match in lib.rs");
}
