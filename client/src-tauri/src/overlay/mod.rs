//! Overlay mode (SPEC-007): a transparent, click-through window over the region that
//! draws each block's translation on top of the original text. Window technique:
//! ADR-003. The real window lives in [`tauri_host`]; everything here is testable with
//! a fake [`OverlayHost`].

pub mod geometry;
pub mod tauri_host;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;

use crate::ocr::Frame;
use crate::pipeline::capture::Capturer;
use crate::region::geometry::PhysicalRegion;

pub const OVERLAY_LABEL: &str = "region-overlay";

/// How the overlay is kept out of the app's own screen captures (AC-007-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureStrategy {
    /// The OS leaves the window out of captures (macOS `sharingType = none`,
    /// Windows `WDA_EXCLUDEFROMCAPTURE`).
    Exclude,
    /// Hide the window around each capture (may flicker, AC-007-08).
    HideWhileCapturing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Windows,
    Linux,
}

/// First Windows build with `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004).
pub const WDA_EXCLUDE_MIN_BUILD: u32 = 19041;

/// ADR-003 §2.
pub fn capture_strategy(os: Os, windows_build: Option<u32>) -> CaptureStrategy {
    match os {
        Os::MacOs => CaptureStrategy::Exclude,
        Os::Windows if windows_build.is_some_and(|b| b >= WDA_EXCLUDE_MIN_BUILD) => {
            CaptureStrategy::Exclude
        }
        Os::Windows | Os::Linux => CaptureStrategy::HideWhileCapturing,
    }
}

/// Strategy for the machine the app runs on.
pub fn current_strategy() -> CaptureStrategy {
    if cfg!(target_os = "macos") {
        capture_strategy(Os::MacOs, None)
    } else if cfg!(windows) {
        // sysinfo reports the Windows build number as the kernel version, e.g. "22631".
        let build = sysinfo::System::kernel_version()
            .ok()
            .and_then(|v| v.split('.').next_back().and_then(|b| b.trim().parse().ok()));
        capture_strategy(Os::Windows, build)
    } else {
        capture_strategy(Os::Linux, None)
    }
}

/// Everything the host needs to create / place the overlay window (AC-007-01).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayWindowSpec {
    pub label: &'static str,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub focused: bool,
    pub ignore_cursor_events: bool,
    pub content_protected: bool,
    /// Physical position / size = the region itself (the overlay covers it exactly).
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

pub fn overlay_window_spec(r: &PhysicalRegion) -> OverlayWindowSpec {
    OverlayWindowSpec {
        label: OVERLAY_LABEL,
        decorations: false,
        transparent: true,
        always_on_top: true,
        skip_taskbar: true,
        focused: false,
        ignore_cursor_events: true,
        content_protected: true,
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
        scale_factor: r.scale_factor,
    }
}

/// The real window (Tauri) or a test fake.
pub trait OverlayHost: Send + Sync {
    /// Creates the window if needed, places it per `spec` and shows it.
    fn show(&self, spec: &OverlayWindowSpec);
    /// Hides the window (its content is cleared by the page on the next show).
    fn hide(&self);
    /// Temporarily hides / re-shows the window around a capture (AC-007-04 fallback).
    fn set_capture_hidden(&self, hidden: bool);
}

#[derive(Default)]
struct State {
    /// Region the overlay is shown over; `None` = hidden.
    shown: Option<PhysicalRegion>,
}

/// Shows / hides the overlay as the pipeline and the region change (AC-007-01, 06).
///
/// The state lock is never held while calling the host: creating / showing a Tauri
/// window waits for the main thread, which may itself be calling into this
/// controller (same rule as `region::controller`).
pub struct OverlayController {
    host: Arc<dyn OverlayHost>,
    strategy: CaptureStrategy,
    state: Mutex<State>,
}

impl OverlayController {
    pub fn new(host: Arc<dyn OverlayHost>, strategy: CaptureStrategy) -> Arc<Self> {
        Arc::new(Self {
            host,
            strategy,
            state: Mutex::new(State::default()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn strategy(&self) -> CaptureStrategy {
        self.strategy
    }

    pub fn is_shown(&self) -> bool {
        self.lock().shown.is_some()
    }

    /// Opens the overlay over `region` (AC-007-01).
    pub fn show(&self, region: &PhysicalRegion) {
        self.lock().shown = Some(region.clone());
        self.host.show(&overlay_window_spec(region));
    }

    /// Hides the overlay at once (AC-007-06).
    pub fn hide(&self) {
        let was = self.lock().shown.take();
        if was.is_some() {
            self.host.hide();
        }
    }

    /// Pipeline state changed: any stop (pause, region removed, error, update gate)
    /// hides the overlay (AC-007-06). A frozen translation keeps it on screen
    /// (SPEC-039 AC-039-40); the window stays click-through (AC-039-06).
    pub fn on_pipeline_state(&self, s: &crate::pipeline::runner::PipelineState) {
        if !s.running && s.status != crate::pipeline::runner::Status::Held {
            self.hide();
        }
    }

    /// Region changed while shown: follow it, or hide when it was removed.
    pub fn refresh(&self, region: Option<&PhysicalRegion>) {
        // Decide and record under one lock, so a concurrent `hide` (pause) is never
        // undone by a stale "was shown" read.
        let action = {
            let mut g = self.lock();
            match (g.shown.clone(), region) {
                (Some(old), Some(new)) if &old != new => {
                    g.shown = Some(new.clone());
                    Some(Some(new.clone()))
                }
                (Some(_), None) => {
                    g.shown = None;
                    Some(None)
                }
                _ => None,
            }
        };
        match action {
            Some(Some(r)) => self.host.show(&overlay_window_spec(&r)),
            Some(None) => self.host.hide(),
            None => {}
        }
    }

    /// Runs `capture` with the overlay out of the picture (AC-007-04).
    pub fn around_capture<T>(&self, settle: Duration, capture: impl FnOnce() -> T) -> T {
        if self.strategy == CaptureStrategy::Exclude || !self.is_shown() {
            return capture();
        }
        self.host.set_capture_hidden(true);
        if !settle.is_zero() {
            std::thread::sleep(settle);
        }
        let out = capture();
        // Re-show only if nobody hid the overlay meanwhile (pause during capture).
        if self.is_shown() {
            self.host.set_capture_hidden(false);
        }
        out
    }
}

/// What the overlay page needs when it opens after the event it should have seen
/// (window created lazily, static screen → no new OCR): the last blocks and the
/// translations finished so far (AC-007-02).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OverlaySnapshot {
    pub job_id: u64,
    pub blocks: Vec<crate::pipeline::runner::OverlayBlock>,
    pub translations: Vec<Option<String>>,
    /// Blocks kept as is (already in the target language): not drawn (SPEC-036).
    pub kept: Vec<bool>,
}

#[derive(Default)]
pub struct SnapshotStore(Mutex<Option<OverlaySnapshot>>);

impl SnapshotStore {
    fn lock(&self) -> MutexGuard<'_, Option<OverlaySnapshot>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// An OCR result: new blocks replace the snapshot, empty text clears it.
    pub fn ocr(&self, e: &crate::pipeline::runner::OcrEvent) {
        *self.lock() = (!e.text.is_empty() && !e.blocks.is_empty()).then(|| OverlaySnapshot {
            job_id: e.job_id,
            blocks: e.blocks.clone(),
            translations: vec![None; e.blocks.len()],
            kept: vec![false; e.blocks.len()],
        });
    }
    pub fn block_done(&self, job_id: u64, index: usize, text: &str, kept: bool) {
        if let Some(s) = self.lock().as_mut()
            && s.job_id == job_id
            && let Some(slot) = s.translations.get_mut(index)
        {
            *slot = Some(text.to_string());
            if let Some(k) = s.kept.get_mut(index) {
                *k = kept;
            }
        }
    }
    pub fn clear(&self) {
        *self.lock() = None;
    }
    pub fn get(&self) -> Option<OverlaySnapshot> {
        self.lock().clone()
    }
}

/// One frame at 60Hz: time for the compositor to drop the hidden window.
pub const CAPTURE_SETTLE: Duration = Duration::from_millis(16);

/// Wraps the real capturer so the overlay never ends up in a frame (AC-007-04).
pub struct OverlayAwareCapturer {
    pub inner: Arc<dyn Capturer>,
    pub overlay: Arc<OverlayController>,
    pub settle: Duration,
}

impl Capturer for OverlayAwareCapturer {
    fn capture(&self, r: &PhysicalRegion) -> Result<Frame, String> {
        self.overlay
            .around_capture(self.settle, || self.inner.capture(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::runner::Status;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn region(x: i32) -> PhysicalRegion {
        PhysicalRegion {
            x,
            y: 700,
            width: 1600,
            height: 240,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: 2.0,
        }
    }

    #[derive(Default)]
    struct FakeHost {
        log: Mutex<Vec<String>>,
    }
    impl FakeHost {
        fn push(&self, s: impl Into<String>) {
            self.log.lock().unwrap().push(s.into());
        }
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }
    impl OverlayHost for FakeHost {
        fn show(&self, spec: &OverlayWindowSpec) {
            self.push(format!("show {}", spec.x));
        }
        fn hide(&self) {
            self.push("hide");
        }
        fn set_capture_hidden(&self, hidden: bool) {
            self.push(if hidden {
                "capture-hide"
            } else {
                "capture-show"
            });
        }
    }

    struct LoggingCapturer(Arc<FakeHost>);
    impl Capturer for LoggingCapturer {
        fn capture(&self, _r: &PhysicalRegion) -> Result<Frame, String> {
            self.0.push("capture");
            Ok(Frame {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            })
        }
    }

    fn setup(strategy: CaptureStrategy) -> (Arc<FakeHost>, Arc<OverlayController>) {
        let host = Arc::new(FakeHost::default());
        let ctl = OverlayController::new(host.clone(), strategy);
        (host, ctl)
    }

    #[test]
    fn ac_007_01_overlay_window_is_borderless_transparent_on_top_and_click_through() {
        let r = region(100);
        let s = overlay_window_spec(&r);
        assert_eq!(s.label, "region-overlay");
        assert!(!s.decorations && s.transparent && s.always_on_top && s.skip_taskbar);
        assert!(!s.focused, "must not steal focus from the game / player");
        assert!(s.ignore_cursor_events, "clicks go to the app below");
        assert!(
            s.content_protected,
            "excluded from captures where the OS can"
        );
        // Covers the region exactly (placement converts with the monitor scale, SPEC-001).
        assert_eq!((s.x, s.y, s.width, s.height), (100, 700, 1600, 240));
        assert_eq!(s.scale_factor, 2.0);
    }

    #[test]
    fn ac_007_01_controller_shows_over_region_and_follows_region_changes() {
        let (host, ctl) = setup(CaptureStrategy::Exclude);
        ctl.show(&region(100));
        assert!(ctl.is_shown());
        ctl.refresh(Some(&region(100))); // same region: nothing to do
        ctl.refresh(Some(&region(400)));
        assert_eq!(host.log(), vec!["show 100", "show 400"]);
    }

    #[test]
    fn ac_007_04_strategy_per_os() {
        use CaptureStrategy::*;
        assert_eq!(capture_strategy(Os::MacOs, None), Exclude);
        assert_eq!(capture_strategy(Os::Windows, Some(22631)), Exclude);
        assert_eq!(capture_strategy(Os::Windows, Some(19041)), Exclude);
        assert_eq!(
            capture_strategy(Os::Windows, Some(18363)),
            HideWhileCapturing
        );
        assert_eq!(capture_strategy(Os::Windows, None), HideWhileCapturing);
        assert_eq!(capture_strategy(Os::Linux, None), HideWhileCapturing);
    }

    #[test]
    fn ac_007_04_hide_strategy_hides_before_capture_and_shows_after() {
        let (host, ctl) = setup(CaptureStrategy::HideWhileCapturing);
        ctl.show(&region(0));
        let cap = OverlayAwareCapturer {
            inner: Arc::new(LoggingCapturer(host.clone())),
            overlay: ctl.clone(),
            settle: Duration::ZERO,
        };
        cap.capture(&region(0)).unwrap();
        assert_eq!(
            host.log(),
            vec!["show 0", "capture-hide", "capture", "capture-show"]
        );
    }

    #[test]
    fn ac_007_04_exclude_strategy_and_hidden_overlay_capture_without_toggling() {
        let (host, ctl) = setup(CaptureStrategy::Exclude);
        ctl.show(&region(0));
        let cap = OverlayAwareCapturer {
            inner: Arc::new(LoggingCapturer(host.clone())),
            overlay: ctl.clone(),
            settle: Duration::ZERO,
        };
        cap.capture(&region(0)).unwrap();
        assert_eq!(host.log(), vec!["show 0", "capture"]);

        // Hide strategy but overlay not shown: plain capture, no flicker.
        let (host, ctl) = setup(CaptureStrategy::HideWhileCapturing);
        let cap = OverlayAwareCapturer {
            inner: Arc::new(LoggingCapturer(host.clone())),
            overlay: ctl,
            settle: Duration::ZERO,
        };
        cap.capture(&region(0)).unwrap();
        assert_eq!(host.log(), vec!["capture"]);
    }

    #[test]
    fn ac_007_06_hide_is_immediate_and_region_removal_hides() {
        let (host, ctl) = setup(CaptureStrategy::Exclude);
        ctl.show(&region(0));
        ctl.hide();
        assert!(!ctl.is_shown());
        ctl.hide(); // already hidden: no extra call
        ctl.show(&region(0));
        ctl.refresh(None);
        assert!(!ctl.is_shown());
        assert_eq!(host.log(), vec!["show 0", "hide", "show 0", "hide"]);
    }

    #[test]
    fn ac_007_06_pipeline_stop_hides_overlay() {
        let (host, ctl) = setup(CaptureStrategy::Exclude);
        ctl.show(&region(0));
        ctl.on_pipeline_state(&pstate(Status::Watching, true));
        assert!(ctl.is_shown());
        // pause / error / region removed / update gate
        ctl.on_pipeline_state(&pstate(Status::Paused, false));
        assert!(!ctl.is_shown());
        assert_eq!(host.log(), vec!["show 0", "hide"]);
    }

    fn pstate(status: Status, running: bool) -> crate::pipeline::runner::PipelineState {
        crate::pipeline::runner::PipelineState {
            status,
            reason: None,
            message: None,
            last_change_ms: None,
            running,
        }
    }

    /// AC-039-40: a frozen translation keeps the overlay, `hide` is never called.
    #[test]
    fn ac_039_40_held_keeps_the_overlay_shown() {
        let (host, ctl) = setup(CaptureStrategy::Exclude);
        ctl.show(&region(0));
        ctl.on_pipeline_state(&pstate(Status::Held, false));
        assert!(ctl.is_shown());
        assert_eq!(host.log(), vec!["show 0"], "hide is never called");
        // Pause from held hides it as usual (AC-039-84).
        ctl.on_pipeline_state(&pstate(Status::Paused, false));
        assert!(!ctl.is_shown());
    }

    /// AC-039-06: whatever the pipeline status, the window spec is click-through,
    /// unfocusable and hidden from captures (ADR-003 unchanged).
    #[test]
    fn ac_039_06_overlay_is_click_through_in_every_status() {
        let (_host, ctl) = setup(CaptureStrategy::Exclude);
        for st in [
            Status::Watching,
            Status::Ocr,
            Status::Translating,
            Status::Held,
        ] {
            ctl.show(&region(0));
            ctl.on_pipeline_state(&pstate(st, st != Status::Held));
            let spec = overlay_window_spec(&region(0));
            assert!(spec.ignore_cursor_events, "{st:?}");
            assert!(!spec.focused, "{st:?}");
            assert!(spec.content_protected, "{st:?}");
        }
    }

    /// A host that calls back into the controller (as the main thread can while a
    /// window is being created) must not deadlock.
    struct ReentrantHost(Mutex<Option<Arc<OverlayController>>>, AtomicUsize);
    impl OverlayHost for ReentrantHost {
        fn show(&self, _s: &OverlayWindowSpec) {
            if self.1.fetch_add(1, Ordering::SeqCst) == 0
                && let Some(c) = self.0.lock().unwrap().clone()
            {
                let _ = c.is_shown();
                c.hide();
            }
        }
        fn hide(&self) {}
        fn set_capture_hidden(&self, _h: bool) {
            if let Some(c) = self.0.lock().unwrap().clone() {
                let _ = c.is_shown();
            }
        }
    }

    #[test]
    fn ac_007_04_host_calls_do_not_hold_the_controller_lock() {
        let host = Arc::new(ReentrantHost(Mutex::new(None), AtomicUsize::new(0)));
        let ctl = OverlayController::new(host.clone(), CaptureStrategy::HideWhileCapturing);
        *host.0.lock().unwrap() = Some(ctl.clone());
        ctl.show(&region(0)); // host hides from inside show: no deadlock
        assert!(!ctl.is_shown());
        ctl.show(&region(0));
        assert_eq!(ctl.around_capture(Duration::ZERO, || 7), 7);
        ctl.refresh(Some(&region(5)));
        ctl.refresh(None);
        assert!(!ctl.is_shown());
    }

    #[test]
    fn ac_007_04_pause_during_capture_does_not_reshow() {
        let (host, ctl) = setup(CaptureStrategy::HideWhileCapturing);
        ctl.show(&region(0));
        ctl.around_capture(Duration::ZERO, || ctl.hide());
        assert_eq!(host.log(), vec!["show 0", "capture-hide", "hide"]);
    }

    #[test]
    fn ac_007_02_snapshot_keeps_last_blocks_and_finished_translations() {
        use crate::lang::Lang;
        use crate::overlay::geometry::LogicalRect;
        use crate::pipeline::runner::{OcrEvent, OverlayBlock};
        let rect = LogicalRect {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        };
        let ev = |id: u64, text: &str, n: usize| OcrEvent {
            job_id: id,
            text: text.into(),
            source: Some(Lang::Ja),
            target: Lang::Vi,
            ms: 1,
            blocks: (0..n)
                .map(|i| OverlayBlock {
                    text: format!("b{i}"),
                    rect,
                })
                .collect(),
            ocr_only: false,
            original: None,
        };
        let store = SnapshotStore::default();
        store.ocr(&ev(1, "b0\nb1", 2));
        store.block_done(1, 1, "dịch", false);
        store.block_done(9, 0, "job cũ", false);
        let s = store.get().unwrap();
        assert_eq!(s.translations, vec![None, Some("dịch".to_string())]);
        store.ocr(&ev(2, "", 0)); // text gone
        assert_eq!(store.get(), None);
        store.ocr(&ev(3, "x", 0)); // panel-mode event: nothing to draw
        assert_eq!(store.get(), None);
    }
}
