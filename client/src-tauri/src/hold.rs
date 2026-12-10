//! "Đóng băng bản dịch" glue (SPEC-039): what the windows do when the result is
//! frozen. The state itself lives in `pipeline::runner` (`Status::Held`); this
//! module decides about the reader window (`result-float` opened next to the
//! region in overlay mode) and what a region change means while frozen. It talks
//! to the window only through [`FloatHost`], so every rule is unit-tested with a fake.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::pipeline::runner::{PipelineState, Status};
use crate::region::geometry::PhysicalRegion;
use crate::settings::model::DisplayMode;

/// The reader never takes focus from the app under it (AC-039-42).
pub const READER_FOCUSED: bool = false;

/// Log code when the reader window cannot be created (AC-039-94): no text, no path.
pub const READER_CREATE_FAILED: &str = "reader_create_failed";

/// The floating result window as `HoldFlow` needs it.
pub trait FloatHost: Send + Sync {
    /// Shows the window next to the region without focusing it. `false` when it
    /// could not be created.
    fn show_reader(&self) -> bool;
    fn hide_reader(&self);
    /// Moves the window off the region (AC-005-13) when it covers it.
    fn push_out(&self);
    /// While held the window may be dragged over the region (AC-039-45).
    fn set_held(&self, held: bool);
}

/// What `after_hold` did with the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderOutcome {
    NotNeeded,
    Opened,
    CreateFailed,
}

impl ReaderOutcome {
    /// The one log line a failure writes (AC-039-94).
    pub fn log_code(self) -> Option<&'static str> {
        (self == ReaderOutcome::CreateFailed).then_some(READER_CREATE_FAILED)
    }
}

/// What a region change means for a frozen translation (AC-039-72, 73).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionAction {
    Keep,
    /// The region is gone or invalid: pause.
    Pause,
    /// Another region: stop holding and translate it.
    Release,
}

pub struct HoldFlow {
    float: Arc<dyn FloatHost>,
    /// Newest `(job_id, any block is cut)` the overlay page reported (AC-039-07).
    truncated: Mutex<(u64, bool)>,
    /// The reader was opened because of the freeze (AC-039-42, 44).
    opened: AtomicBool,
    was_held: AtomicBool,
    region: Mutex<Option<PhysicalRegion>>,
    /// Window work that `on_state` asks for runs on one worker thread, in order:
    /// `on_state` is called while the pipeline holds its state-order lock, and a
    /// window call waits for the main thread, which may itself wait for that lock
    /// (quit → pause). So `on_state` never touches a window itself.
    work: Mutex<std::sync::mpsc::Sender<Work>>,
}

enum Work {
    HideReader,
    /// Answers once everything queued before it has run (tests).
    Sync(std::sync::mpsc::Sender<()>),
}

impl HoldFlow {
    pub fn new(float: Arc<dyn FloatHost>) -> Arc<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<Work>();
        let worker = float.clone();
        std::thread::spawn(move || {
            while let Ok(w) = rx.recv() {
                match w {
                    Work::HideReader => worker.hide_reader(),
                    Work::Sync(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        Arc::new(Self {
            work: Mutex::new(tx),
            float,
            truncated: Mutex::new((0, false)),
            opened: AtomicBool::new(false),
            was_held: AtomicBool::new(false),
            region: Mutex::new(None),
        })
    }

    fn queue(&self, w: Work) {
        let _ = self.work.lock().unwrap_or_else(|p| p.into_inner()).send(w);
    }

    /// Waits until the window work queued so far has run.
    pub fn drain(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.queue(Work::Sync(tx));
        let _ = rx.recv();
    }

    fn trunc(&self) -> MutexGuard<'_, (u64, bool)> {
        self.truncated.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The overlay page tells whether any block of job `job_id` is cut. An older
    /// job never overrides a newer one.
    pub fn on_truncated(&self, job_id: u64, any: bool) {
        let mut g = self.trunc();
        if job_id >= g.0 {
            *g = (job_id, any);
        }
    }

    /// A job announced its blocks: nothing is cut yet (the page reports a cut
    /// later, AC-039-07).
    pub fn on_ocr(&self, job_id: u64) {
        let mut g = self.trunc();
        if job_id >= g.0 {
            *g = (job_id, false);
        }
    }

    pub fn any_truncated(&self) -> bool {
        self.trunc().1
    }

    /// The freeze just succeeded over `region`: remember it and, in overlay mode
    /// with a cut block, open the reader (AC-039-42).
    pub fn after_hold(
        &self,
        display: DisplayMode,
        region: Option<PhysicalRegion>,
    ) -> ReaderOutcome {
        *self.region.lock().unwrap_or_else(|p| p.into_inner()) = region;
        if display != DisplayMode::Overlay || !self.any_truncated() {
            return ReaderOutcome::NotNeeded;
        }
        self.open_reader()
    }

    fn open_reader(&self) -> ReaderOutcome {
        if self.float.show_reader() {
            self.opened.store(true, Ordering::SeqCst);
            ReaderOutcome::Opened
        } else {
            ReaderOutcome::CreateFailed
        }
    }

    /// `float_show` / tray "Hiện cửa sổ nổi": overlay mode normally opens no
    /// floating window (AC-007-01), but while frozen it does (AC-039-44).
    /// Returns whether the window was shown.
    pub fn float_show(&self, display: DisplayMode, held: bool) -> bool {
        if display == DisplayMode::Overlay && !held {
            return false;
        }
        if display == DisplayMode::Overlay {
            return self.open_reader() == ReaderOutcome::Opened;
        }
        self.float.show_reader()
    }

    /// Every pipeline state change (AC-039-45, 83). Runs under the pipeline's
    /// state-order lock, so it only flips flags and queues window work.
    pub fn on_state(&self, s: &PipelineState) {
        let held = s.status == Status::Held;
        self.float.set_held(held); // an atomic store, no window call
        if held {
            self.was_held.store(true, Ordering::SeqCst);
            return;
        }
        self.was_held.store(false, Ordering::SeqCst);
        if self.opened.swap(false, Ordering::SeqCst) {
            self.queue(Work::HideReader);
        }
    }

    /// "Dịch tiếp" is about to start capturing again: a window left over the region
    /// is moved off it first (AC-039-83). Called by the command, before the loop.
    pub fn before_resume(&self) {
        self.float.push_out();
    }

    /// The region as it is now (`None` = removed or not valid) while held.
    pub fn region_action(&self, now: Option<&PhysicalRegion>) -> RegionAction {
        let held = self.region.lock().unwrap_or_else(|p| p.into_inner());
        match (held.as_ref(), now) {
            (_, None) => RegionAction::Pause,
            (Some(a), Some(b)) if a == b => RegionAction::Keep,
            (None, Some(_)) => RegionAction::Keep,
            (Some(_), Some(_)) => RegionAction::Release,
        }
    }
}

/// Where a dragged floating window ends up (AC-005-13, AC-039-45): while held
/// nothing captures the screen, so it may stay over the region.
pub fn drag_result(
    here: crate::region::float_geometry::Rect,
    region: &PhysicalRegion,
    monitor: &crate::region::geometry::MonitorInfo,
    held: bool,
) -> crate::region::float_geometry::Rect {
    if held {
        here
    } else {
        crate::region::float_geometry::push_out(here, region, monitor)
    }
}

/// What the `hold_translation` shortcut and the tray item do (AC-039-58).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldAction {
    Hold,
    Resume,
    /// Nothing to freeze: no window, no notification.
    Nothing,
}

pub fn hold_action(held: bool, can_hold: bool) -> HoldAction {
    if held {
        HoldAction::Resume
    } else if can_hold {
        HoldAction::Hold
    } else {
        HoldAction::Nothing
    }
}

/// Payload of nothing but flags: what the overlay page reports (AC-039-07, 90).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TruncatedReport {
    pub job_id: u64,
    pub any: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::float_geometry::Rect;
    use crate::region::geometry::MonitorInfo;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct FakeFloat {
        shows: AtomicUsize,
        hides: AtomicUsize,
        pushes: AtomicUsize,
        held: AtomicBool,
        fail: AtomicBool,
        /// Main window shown by anything here (must stay 0).
        main_shows: AtomicUsize,
    }
    impl FloatHost for FakeFloat {
        fn show_reader(&self) -> bool {
            if self.fail.load(Ordering::SeqCst) {
                return false;
            }
            self.shows.fetch_add(1, Ordering::SeqCst);
            true
        }
        fn hide_reader(&self) {
            self.hides.fetch_add(1, Ordering::SeqCst);
        }
        fn push_out(&self) {
            self.pushes.fetch_add(1, Ordering::SeqCst);
        }
        fn set_held(&self, held: bool) {
            self.held.store(held, Ordering::SeqCst);
        }
    }

    fn region(x: i32) -> PhysicalRegion {
        PhysicalRegion {
            x,
            y: 100,
            width: 800,
            height: 100,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: 1.5,
        }
    }

    fn state(status: Status, running: bool) -> PipelineState {
        PipelineState {
            status,
            reason: None,
            message: None,
            last_change_ms: None,
            running,
        }
    }

    fn flow() -> (Arc<HoldFlow>, Arc<FakeFloat>) {
        let f = Arc::new(FakeFloat::default());
        (HoldFlow::new(f.clone()), f)
    }

    #[test]
    fn ac_039_42_reader_opens_once_only_in_overlay_mode_with_a_cut_block() {
        let (h, f) = flow();
        h.on_truncated(7, true);
        assert_eq!(
            h.after_hold(DisplayMode::Overlay, Some(region(0))),
            ReaderOutcome::Opened
        );
        assert_eq!(f.shows.load(Ordering::SeqCst), 1);
        assert_eq!(f.main_shows.load(Ordering::SeqCst), 0, "main window stays");
        const { assert!(!READER_FOCUSED, "the reader never takes focus") };
        // No cut block: no reader.
        let (h, f) = flow();
        h.on_truncated(7, false);
        assert_eq!(
            h.after_hold(DisplayMode::Overlay, Some(region(0))),
            ReaderOutcome::NotNeeded
        );
        assert_eq!(f.shows.load(Ordering::SeqCst), 0);
        // Panel mode already shows the result window: nothing extra.
        let (h, f) = flow();
        h.on_truncated(7, true);
        assert_eq!(
            h.after_hold(DisplayMode::Panel, Some(region(0))),
            ReaderOutcome::NotNeeded
        );
        assert_eq!(f.shows.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn ac_039_07_an_older_job_never_overrides_a_newer_cut_flag() {
        let (h, _) = flow();
        h.on_truncated(9, true);
        h.on_truncated(8, false);
        assert!(h.any_truncated());
        h.on_truncated(10, false);
        assert!(!h.any_truncated());
    }

    #[test]
    fn ac_039_07_a_new_job_starts_not_cut() {
        let (h, _) = flow();
        h.on_ocr(4);
        h.on_truncated(4, true);
        assert!(h.any_truncated());
        h.on_ocr(5);
        assert!(!h.any_truncated(), "the next job is not cut until reported");
    }

    #[test]
    fn ac_039_44_float_show_in_overlay_mode_needs_a_freeze() {
        let (h, f) = flow();
        assert!(!h.float_show(DisplayMode::Overlay, false));
        assert_eq!(f.shows.load(Ordering::SeqCst), 0, "AC-007-01 still holds");
        assert!(h.float_show(DisplayMode::Overlay, true));
        assert_eq!(f.shows.load(Ordering::SeqCst), 1);
        assert!(h.float_show(DisplayMode::Panel, false));
        assert_eq!(f.shows.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn ac_039_83_resume_hides_the_reader_that_the_freeze_opened() {
        let (h, f) = flow();
        h.on_truncated(1, true);
        h.after_hold(DisplayMode::Overlay, Some(region(0)));
        h.on_state(&state(Status::Held, false));
        h.drain();
        assert!(f.held.load(Ordering::SeqCst));
        h.on_state(&state(Status::Watching, true));
        h.drain();
        assert_eq!(f.hides.load(Ordering::SeqCst), 1);
        assert_eq!(f.pushes.load(Ordering::SeqCst), 0);
        assert!(!f.held.load(Ordering::SeqCst));
        // Later states do not hide it again.
        h.on_state(&state(Status::Ocr, true));
        h.drain();
        assert_eq!(f.hides.load(Ordering::SeqCst), 1);
    }

    /// `on_state` runs under the pipeline's lock: it must return even while a window
    /// call is stuck (the main thread waiting on that same lock during quit).
    #[test]
    fn ac_039_83_on_state_never_waits_for_a_window_call() {
        struct Stuck(Mutex<()>, AtomicUsize);
        impl FloatHost for Stuck {
            fn show_reader(&self) -> bool {
                true
            }
            fn hide_reader(&self) {
                let _g = self.0.lock().unwrap(); // blocks while the test holds it
                self.1.fetch_add(1, Ordering::SeqCst);
            }
            fn push_out(&self) {
                let _g = self.0.lock().unwrap();
            }
            fn set_held(&self, _h: bool) {}
        }
        let host = Arc::new(Stuck(Mutex::new(()), AtomicUsize::new(0)));
        let h = HoldFlow::new(host.clone());
        h.on_truncated(1, true);
        h.after_hold(DisplayMode::Overlay, Some(region(0)));
        let gate = host.0.lock().unwrap(); // "the main thread is busy"
        h.on_state(&state(Status::Held, false));
        h.on_state(&state(Status::Watching, true)); // returns although hide_reader is stuck
        assert_eq!(host.1.load(Ordering::SeqCst), 0);
        drop(gate);
        h.drain();
        assert_eq!(
            host.1.load(Ordering::SeqCst),
            1,
            "the hide ran afterwards, once"
        );
    }

    #[test]
    fn ac_039_83_resume_in_panel_mode_pushes_the_window_off_the_region_first() {
        let (h, f) = flow();
        h.after_hold(DisplayMode::Panel, Some(region(0)));
        h.on_state(&state(Status::Held, false));
        h.before_resume(); // the command, before the loop starts
        h.on_state(&state(Status::Watching, true));
        h.drain();
        assert_eq!(f.hides.load(Ordering::SeqCst), 0, "the window stays");
        assert_eq!(f.pushes.load(Ordering::SeqCst), 1, "moved off once, before");
    }

    #[test]
    fn ac_039_72_73_region_change_while_held_is_a_table() {
        let (h, _) = flow();
        h.after_hold(DisplayMode::Panel, Some(region(0)));
        // Same region (frame hidden / selector cancelled, AC-039-74): keep.
        assert_eq!(h.region_action(Some(&region(0))), RegionAction::Keep);
        // Confirmed another region / pinned switch: release.
        assert_eq!(h.region_action(Some(&region(50))), RegionAction::Release);
        // Cleared / invalid: pause.
        assert_eq!(h.region_action(None), RegionAction::Pause);
    }

    #[test]
    fn ac_039_72_a_released_hold_hides_the_reader_it_opened() {
        let (h, f) = flow();
        h.on_truncated(1, true);
        h.after_hold(DisplayMode::Overlay, Some(region(0)));
        h.on_state(&state(Status::Held, false));
        h.drain();
        h.on_state(&state(Status::Watching, true));
        h.drain();
        assert_eq!(f.hides.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ac_039_73_pause_while_held_hides_the_reader_it_opened() {
        let (h, f) = flow();
        h.on_truncated(1, true);
        h.after_hold(DisplayMode::Overlay, Some(region(0)));
        h.on_state(&state(Status::Held, false));
        h.drain();
        h.on_state(&state(Status::Paused, false));
        h.drain();
        assert_eq!(f.hides.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ac_039_94_a_reader_that_cannot_be_created_is_one_log_code_and_no_panic() {
        let (h, f) = flow();
        f.fail.store(true, Ordering::SeqCst);
        h.on_truncated(1, true);
        let out = h.after_hold(DisplayMode::Overlay, Some(region(0)));
        assert_eq!(out, ReaderOutcome::CreateFailed);
        assert_eq!(out.log_code(), Some("reader_create_failed"));
        assert_eq!(ReaderOutcome::Opened.log_code(), None);
        // The state stays held and nothing is hidden later for a window never opened.
        h.on_state(&state(Status::Held, false));
        h.drain();
        h.on_state(&state(Status::Paused, false));
        h.drain();
        assert_eq!(f.hides.load(Ordering::SeqCst), 0);
    }

    fn monitor() -> MonitorInfo {
        MonitorInfo {
            id: "m".into(),
            name: "M".into(),
            x: 0,
            y: 0,
            width: 2000,
            height: 1200,
            scale_factor: 1.0,
        }
    }

    #[test]
    fn ac_039_45_a_dragged_window_stays_over_the_region_only_while_held() {
        let r = PhysicalRegion {
            x: 300,
            y: 300,
            width: 600,
            height: 200,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: 1.0,
        };
        let here = Rect {
            x: 320,
            y: 320,
            width: 400,
            height: 132,
        };
        assert_eq!(drag_result(here, &r, &monitor(), true), here);
        let pushed = drag_result(here, &r, &monitor(), false);
        assert_ne!(pushed, here, "AC-005-13 still pushes it out when not held");
        assert!(!pushed.overlaps(&Rect {
            x: 300,
            y: 300,
            width: 600,
            height: 200
        }));
    }

    #[test]
    fn ac_039_58_the_shortcut_freezes_resumes_or_does_nothing() {
        assert_eq!(hold_action(false, true), HoldAction::Hold);
        assert_eq!(hold_action(true, false), HoldAction::Resume);
        assert_eq!(hold_action(true, true), HoldAction::Resume);
        assert_eq!(hold_action(false, false), HoldAction::Nothing);
    }

    #[test]
    fn ac_039_90_report_and_log_carry_flags_only() {
        let report = TruncatedReport {
            job_id: 3,
            any: true,
        };
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(json, r#"{"job_id":3,"any":true}"#);
        let canary = "GIU_BAN_DICH_MOI_日本語_839";
        assert!(!json.contains(canary));
        assert!(!READER_CREATE_FAILED.contains(canary));
    }
}
