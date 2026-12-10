//! Region selection flow (SPEC-001 AC-05..12) behind a `WindowHost` so it can
//! be tested without real windows.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::focus::FocusToken;
use super::geometry::{
    LogicalRect, MIN_SIZE, MonitorInfo, PhysicalRegion, edges_within, to_logical, to_physical,
};

/// An unchanged edit keeps the saved region when every edge moved by less than
/// this many logical px (AC-001-32).
const KEEP_TOLERANCE: f64 = 0.5;

/// Window operations the controller needs. Tauri implementation: `tauri_host.rs`.
pub trait WindowHost: Send + Sync {
    fn monitors(&self) -> Vec<MonitorInfo>;
    fn open_selectors(&self, monitors: &[MonitorInfo]) -> Result<(), String>;
    fn close_selectors(&self);
    fn hide_main(&self);
    fn show_main(&self);
    /// Main window is shown and not minimised (AC-001-38..41).
    fn main_visible(&self) -> bool;
    /// App that has the OS focus right now; empty when it is us.
    fn remember_foreground(&self) -> FocusToken {
        FocusToken::default()
    }
    /// Gives the focus back to the app of `token`.
    fn restore_foreground(&self, _token: FocusToken) {}
    fn show_frame(&self, region: &PhysicalRegion);
    fn hide_frame(&self);
    /// Main window shows the page at `path` (e.g. "/" = Translate page).
    fn navigate_main(&self, _path: &str) {}
    /// Error toast in the main window (SPEC-025); `message` is a fixed string.
    fn toast_error(&self, _message: &str) {}
}

/// Shown when the selector overlay could not be opened (AC-001-67, AC-001-69).
/// Toast code (`toast.open_failed`): opening the selector / popup failed.
pub const OPEN_FAILED_TOAST: &str = "open_failed";

pub trait RegionSink: Send + Sync {
    fn changed(&self, state: &RegionState);
    /// A region was just chosen in the selector (confirm), after `changed`
    /// (SPEC-001 AC-001-45 / 51: the control bar auto-shows only then).
    fn selected(&self, _state: &RegionState) {}
}

/// Forwards every notification to several sinks.
pub struct FanoutSink(pub Vec<Arc<dyn RegionSink>>);

impl RegionSink for FanoutSink {
    fn changed(&self, state: &RegionState) {
        self.0.iter().for_each(|s| s.changed(state));
    }
    fn selected(&self, state: &RegionState) {
        self.0.iter().for_each(|s| s.selected(state));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionStatus {
    None,
    Valid,
    /// Saved region is not on any connected monitor (AC-001-10).
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegionState {
    pub region: Option<PhysicalRegion>,
    pub status: RegionStatus,
    pub frame_visible: bool,
    pub selecting: bool,
}

#[derive(Debug, Clone, Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum RegionError {
    #[error("monitor not found: {id}")]
    MonitorNotFound { id: String },
    #[error("selection too small")]
    TooSmall,
    #[error("not selecting")]
    NotSelecting,
    /// Nothing to edit: no region, or its monitor is gone (AC-001-29).
    #[error("no valid region to edit")]
    NoRegion,
    #[error("blocked: an update is required")]
    Blocked,
    #[error("could not open selector: {message}")]
    Window { message: String },
    #[error("I/O error: {message}")]
    Io { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    region: PhysicalRegion,
    frame_visible: bool,
}

/// "Chỉnh vùng" in progress (AC-001-28): the region the selector starts from.
struct EditSession {
    initial: LogicalRect,
    region: PhysicalRegion,
}

/// What a selector window asks for when it opens (`region_selector_init`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SelectorInit {
    /// Region to start adjusting from; `None` = draw a new one.
    pub edit: Option<LogicalRect>,
}

struct Inner {
    region: Option<PhysicalRegion>,
    status: RegionStatus,
    frame_visible: bool,
    selecting: bool,
    /// Selector windows are being closed: `selecting` stays true until they
    /// are gone so the capture loop never sees the overlay (AC-001-35).
    closing: bool,
    monitors: Vec<MonitorInfo>,
    blocked: bool,
    edit: Option<EditSession>,
    /// The frame was hidden while selecting and must come back at the old
    /// place if the selection is cancelled (AC-001-34).
    frame_hidden: bool,
    /// The main window was visible when selection started; only then is it
    /// shown again after a cancel without a valid region (AC-001-65 / 66).
    main_was_visible: bool,
    /// App that had the focus before the selector opened.
    prev_focus: FocusToken,
}

pub struct RegionController {
    path: PathBuf,
    host: Arc<dyn WindowHost>,
    sink: Arc<dyn RegionSink>,
    inner: Mutex<Inner>,
}

impl RegionController {
    /// Loads the saved region and validates it against connected monitors (AC-001-09/10).
    pub fn open(
        path: impl Into<PathBuf>,
        host: Arc<dyn WindowHost>,
        sink: Arc<dyn RegionSink>,
    ) -> Self {
        let path = path.into();
        let saved: Option<Saved> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let monitors = host.monitors();
        let (region, status, frame_visible) = match saved {
            None => (None, RegionStatus::None, true),
            Some(s) => {
                let ok = monitors
                    .iter()
                    .any(|m| m.id == s.region.monitor_id && m.contains(&s.region));
                let status = if ok {
                    RegionStatus::Valid
                } else {
                    RegionStatus::Invalid
                };
                (Some(s.region), status, s.frame_visible)
            }
        };
        if let (Some(r), RegionStatus::Valid, true) = (&region, status, frame_visible) {
            host.show_frame(r);
        }
        Self {
            path,
            host,
            sink,
            inner: Mutex::new(Inner {
                region,
                status,
                frame_visible,
                selecting: false,
                closing: false,
                monitors,
                blocked: false,
                edit: None,
                frame_hidden: false,
                main_was_visible: false,
                prev_focus: FocusToken::default(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn snapshot(g: &Inner) -> RegionState {
        RegionState {
            region: g.region.clone(),
            status: g.status,
            frame_visible: g.frame_visible,
            selecting: g.selecting,
        }
    }

    /// A valid region and no selection going on (what the drawn tooltip needs, AC-001-50 /
    /// 94). Read every 100 ms: same as `state()` but without cloning the region.
    pub fn tooltip_active(&self) -> bool {
        let g = self.lock();
        g.region.is_some() && g.status == RegionStatus::Valid && !g.selecting
    }

    pub fn state(&self) -> RegionState {
        Self::snapshot(&self.lock())
    }

    /// Monitor id of the selector window opened for `index` (`selector-<index>`).
    pub fn monitor_id_at(&self, index: usize) -> Option<String> {
        self.lock().monitors.get(index).map(|m| m.id.clone())
    }

    // Locking rule: the `Inner` mutex is never held while calling the
    // `WindowHost`. Host calls hop to the main thread, and a sync command
    // running there may be waiting for this mutex (review fix: deadlock).

    /// While an update is required (SPEC-013 AC-05) selection is disabled.
    /// The main window is always shown then: the update notice lives there.
    pub fn set_blocked(&self, blocked: bool) {
        let (was_selecting, st, restore) = {
            let mut g = self.lock();
            g.blocked = blocked;
            let was = blocked && g.selecting;
            let mut restore = None;
            if was {
                g.selecting = false;
                restore = Self::frame_to_restore(&mut g);
            }
            (was, Self::snapshot(&g), restore)
        };
        if was_selecting {
            self.host.close_selectors();
            if let Some(r) = restore {
                self.host.show_frame(&r);
            }
            self.host.show_main();
            self.sink.changed(&st);
        }
    }

    /// Ends the selection session; the region whose frame must be shown again
    /// when it was hidden for an edit (AC-001-34).
    fn frame_to_restore(g: &mut Inner) -> Option<PhysicalRegion> {
        g.edit = None;
        let hidden = std::mem::take(&mut g.frame_hidden);
        (hidden && g.frame_visible && g.status == RegionStatus::Valid)
            .then(|| g.region.clone())
            .flatten()
    }

    /// Opens a selector overlay on every monitor and hides the main window
    /// (AC-001-05). Calling it again re-opens the overlays, so a selector that
    /// was closed from outside the app never leaves it stuck.
    pub fn start(&self) -> Result<(), RegionError> {
        let monitors = self.host.monitors();
        self.open_overlays(monitors, None)
    }

    /// "Chỉnh vùng": opens the overlay only on the monitor holding the current
    /// region, already in the adjusting state (AC-001-28). Refused while an
    /// update is required (AC-001-30).
    pub fn edit_start(&self) -> Result<(), RegionError> {
        let (region, valid) = {
            let g = self.lock();
            if g.blocked {
                return Err(RegionError::Blocked);
            }
            (g.region.clone(), g.status == RegionStatus::Valid)
        };
        let region = region.filter(|_| valid).ok_or(RegionError::NoRegion)?;
        let monitors = self.host.monitors();
        let monitor = monitors
            .into_iter()
            .find(|m| m.id == region.monitor_id)
            .ok_or_else(|| RegionError::MonitorNotFound {
                id: region.monitor_id.clone(),
            })?;
        let initial = to_logical(&region, &monitor);
        self.open_overlays(vec![monitor], Some(EditSession { initial, region }))
    }

    fn open_overlays(
        &self,
        monitors: Vec<MonitorInfo>,
        edit: Option<EditSession>,
    ) -> Result<(), RegionError> {
        // Read before taking the lock; a re-open keeps the earlier answer
        // because by then it is *us* who hid the window.
        let visible_now = self.host.main_visible();
        // Before anything of ours activates the app.
        let focus_now = self.host.remember_foreground();
        let (reopening, hide_frame) = {
            let mut g = self.lock();
            if g.blocked {
                return Err(RegionError::Blocked);
            }
            let reopening = std::mem::replace(&mut g.selecting, true);
            if !reopening {
                g.main_was_visible = visible_now;
                g.prev_focus = focus_now;
            }
            let hide_frame = edit.is_some()
                && !g.frame_hidden
                && g.frame_visible
                && g.status == RegionStatus::Valid;
            g.frame_hidden |= hide_frame;
            g.edit = edit;
            // Set before the windows exist: a selector asks for its monitor on load.
            g.monitors = monitors.clone();
            (reopening, hide_frame)
        };
        if reopening {
            self.host.close_selectors();
        }
        if hide_frame {
            self.host.hide_frame(); // AC-001-34
        }
        self.host.hide_main();
        let opened = self.host.open_selectors(&monitors);
        let (st, restore) = {
            let mut g = self.lock();
            let mut restore = None;
            if opened.is_err() {
                g.selecting = false;
                g.prev_focus = FocusToken::default();
                restore = Self::frame_to_restore(&mut g);
            }
            (Self::snapshot(&g), restore)
        };
        if let Err(message) = opened {
            self.host.close_selectors();
            if let Some(r) = restore {
                self.host.show_frame(&r);
            }
            // AC-001-67 / 69: whatever the window was doing, the user needs
            // to see why nothing happened.
            self.host.show_main();
            self.host.navigate_main("/");
            self.host.toast_error(OPEN_FAILED_TOAST);
            self.sink.changed(&st);
            return Err(RegionError::Window { message });
        }
        self.sink.changed(&st);
        Ok(())
    }

    /// What a freshly opened selector window starts from (AC-001-28).
    pub fn selector_init(&self) -> SelectorInit {
        SelectorInit {
            edit: self.lock().edit.as_ref().map(|e| e.initial),
        }
    }

    /// Selector windows are gone: the capture loop may run again (AC-001-35).
    fn finish_selecting(&self) {
        let mut g = self.lock();
        g.selecting = false;
        g.closing = false;
    }

    /// Esc / right click / a selector window closed: closes overlays and keeps
    /// the previous region (AC-001-06). No-op when not selecting.
    pub fn cancel(&self) {
        let (st, restore, show_main, prev_focus) = {
            let mut g = self.lock();
            if !g.selecting || g.closing {
                return;
            }
            g.closing = true;
            let restore = Self::frame_to_restore(&mut g);
            let mut st = Self::snapshot(&g);
            st.selecting = false;
            // AC-001-65 / 66: with a valid region the frame + control bar tell
            // the user where the app is; only otherwise bring the window back.
            let show_main = g.main_was_visible && g.status != RegionStatus::Valid;
            (st, restore, show_main, std::mem::take(&mut g.prev_focus))
        };
        self.host.close_selectors();
        self.finish_selecting();
        if let Some(r) = restore {
            self.host.show_frame(&r); // back at the old place (AC-001-34)
        }
        if show_main {
            self.host.show_main(); // the user needs our window: keep the focus
        } else {
            self.host.restore_foreground(prev_focus);
        }
        self.sink.changed(&st);
    }

    /// Enter / ✓ on a valid selection (AC-001-07, AC-001-24).
    pub fn confirm(&self, monitor_id: &str, rect: LogicalRect) -> Result<RegionState, RegionError> {
        let (st, region, frame_visible, prev_focus) = {
            let mut g = self.lock();
            if !g.selecting || g.closing {
                return Err(RegionError::NotSelecting);
            }
            if rect.width < MIN_SIZE || rect.height < MIN_SIZE {
                return Err(RegionError::TooSmall);
            }
            let monitor = g
                .monitors
                .iter()
                .find(|m| m.id == monitor_id)
                .cloned()
                .ok_or_else(|| RegionError::MonitorNotFound {
                    id: monitor_id.into(),
                })?;
            // Unchanged edit: keep the saved pixels, no rounding drift (AC-001-32).
            let kept = g.edit.as_ref().and_then(|e| {
                (e.region.monitor_id == monitor.id
                    && edges_within(&rect, &e.initial, KEEP_TOLERANCE))
                .then(|| PhysicalRegion {
                    scale_factor: monitor.scale_factor,
                    monitor_name: monitor.name.clone(),
                    ..e.region.clone()
                })
            });
            let region = kept.unwrap_or_else(|| to_physical(&rect, &monitor));
            self.save(&Saved {
                region: region.clone(),
                frame_visible: g.frame_visible,
            })?;
            g.region = Some(region.clone());
            g.status = RegionStatus::Valid;
            g.closing = true;
            g.edit = None;
            g.frame_hidden = false;
            let mut st = Self::snapshot(&g);
            st.selecting = false;
            (
                st,
                region,
                g.frame_visible,
                std::mem::take(&mut g.prev_focus),
            )
        };
        self.host.close_selectors();
        self.finish_selecting();
        self.host.restore_foreground(prev_focus);
        // AC-001-62..64: the main window is never shown again on confirm; the
        // frame and the control bar are the feedback.
        if frame_visible {
            self.host.show_frame(&region);
        }
        self.sink.changed(&st);
        self.sink.selected(&st);
        Ok(st)
    }

    /// Forgets the region and closes the frame (AC-001-12).
    pub fn clear(&self) -> Result<RegionState, RegionError> {
        let st = {
            let mut g = self.lock();
            match std::fs::remove_file(&self.path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(RegionError::Io {
                        message: e.to_string(),
                    });
                }
            }
            g.region = None;
            g.status = RegionStatus::None;
            Self::snapshot(&g)
        };
        self.host.hide_frame();
        self.sink.changed(&st);
        Ok(st)
    }

    /// Shows / hides the on-screen frame (AC-001-11).
    pub fn set_frame_visible(&self, visible: bool) -> Result<RegionState, RegionError> {
        self.apply_frame_visible(|_| Some(visible))
    }

    /// Decides the new visibility and applies it in one critical section, so
    /// two toggles never read the same old value. `decide` returns `None` to
    /// change nothing. Host calls happen after the lock is released.
    fn apply_frame_visible(
        &self,
        decide: impl FnOnce(&Inner) -> Option<bool>,
    ) -> Result<RegionState, RegionError> {
        let (st, show) = {
            let mut g = self.lock();
            let Some(visible) = decide(&g) else {
                return Ok(Self::snapshot(&g));
            };
            g.frame_visible = visible;
            let mut show = None;
            if let Some(r) = g.region.clone() {
                self.save(&Saved {
                    region: r.clone(),
                    frame_visible: visible,
                })?;
                let editing = g.selecting && g.frame_hidden;
                show = Some((visible && g.status == RegionStatus::Valid && !editing).then_some(r));
            }
            (Self::snapshot(&g), show)
        };
        match show {
            Some(Some(r)) => self.host.show_frame(&r),
            Some(None) => self.host.hide_frame(),
            None => {}
        }
        self.sink.changed(&st);
        Ok(st)
    }

    /// Hides / shows the frame, whichever it is now: the one handler behind the
    /// tray item and the `toggle_frame` shortcut (SPEC-020 AC-020-20, SPEC-008
    /// AC-008-15). Does nothing without a `valid` region or while selecting.
    pub fn toggle_frame(&self) -> Result<RegionState, RegionError> {
        self.apply_frame_visible(|g| {
            (g.status == RegionStatus::Valid && !g.selecting).then_some(!g.frame_visible)
        })
    }

    /// Clears the region (valid or invalid) without asking: the one handler
    /// behind the tray item and the `clear_region` shortcut (SPEC-020
    /// AC-020-22, SPEC-008 AC-008-16). Does nothing without a region or while
    /// selecting.
    pub fn clear_if_set(&self) -> Result<RegionState, RegionError> {
        let st = self.state();
        if st.status == RegionStatus::None || st.selecting {
            return Ok(st);
        }
        self.clear()
    }

    /// Makes a saved region (a pinned one, SPEC-009 AC-009-08) the current
    /// region. Refused without any change when its monitor is no longer
    /// connected (AC-009-09). The running pipeline reads the region on every
    /// tick, so it follows at once (AC-002-10).
    pub fn apply(&self, mut region: PhysicalRegion) -> Result<RegionState, RegionError> {
        if self.lock().blocked {
            return Err(RegionError::Blocked);
        }
        let monitors = self.host.monitors();
        let Some(monitor) = monitors
            .iter()
            .find(|m| m.id == region.monitor_id && m.contains(&region))
        else {
            return Err(RegionError::MonitorNotFound {
                id: region.monitor_id,
            });
        };
        // The monitor's scale / name may have changed since it was pinned.
        region.scale_factor = monitor.scale_factor;
        region.monitor_name = monitor.name.clone();
        self.cancel();
        let (st, frame_visible) = {
            let mut g = self.lock();
            if g.blocked {
                return Err(RegionError::Blocked);
            }
            self.save(&Saved {
                region: region.clone(),
                frame_visible: g.frame_visible,
            })?;
            g.monitors = monitors;
            g.region = Some(region.clone());
            g.status = RegionStatus::Valid;
            (Self::snapshot(&g), g.frame_visible)
        };
        if frame_visible {
            self.host.show_frame(&region);
        }
        self.sink.changed(&st);
        Ok(st)
    }

    fn save(&self, s: &Saved) -> Result<(), RegionError> {
        let io = |e: std::io::Error| RegionError::Io {
            message: e.to_string(),
        };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let json = serde_json::to_vec_pretty(s).map_err(|e| RegionError::Io {
            message: e.to_string(),
        })?;
        let mut tmp = self.path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, json).map_err(io)?;
        std::fs::rename(&tmp, &self.path).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeHost {
        monitors: Mutex<Vec<MonitorInfo>>,
        log: Mutex<Vec<String>>,
        fail_open: bool,
        /// Main window is hidden (runs in the background, SPEC-020).
        main_hidden: bool,
        /// Foreground app the fake OS reports.
        foreground: Option<i64>,
        restored: Mutex<Vec<Option<i64>>>,
    }

    impl FakeHost {
        fn with(monitors: Vec<MonitorInfo>) -> Self {
            Self {
                monitors: Mutex::new(monitors),
                ..Default::default()
            }
        }
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
        fn push(&self, s: impl Into<String>) {
            self.log.lock().unwrap().push(s.into());
        }
    }

    impl WindowHost for FakeHost {
        fn monitors(&self) -> Vec<MonitorInfo> {
            self.monitors.lock().unwrap().clone()
        }
        fn open_selectors(&self, m: &[MonitorInfo]) -> Result<(), String> {
            self.push(format!("open_selectors:{}", m.len()));
            if self.fail_open {
                Err("boom".into())
            } else {
                Ok(())
            }
        }
        fn close_selectors(&self) {
            self.push("close_selectors");
        }
        fn hide_main(&self) {
            self.push("hide_main");
        }
        fn show_main(&self) {
            self.push("show_main");
        }
        fn main_visible(&self) -> bool {
            !self.main_hidden
        }
        fn remember_foreground(&self) -> FocusToken {
            FocusToken(self.foreground)
        }
        fn restore_foreground(&self, t: FocusToken) {
            self.restored.lock().unwrap().push(t.0);
        }
        fn show_frame(&self, r: &PhysicalRegion) {
            self.push(format!("show_frame:{}x{}", r.width, r.height));
        }
        fn hide_frame(&self) {
            self.push("hide_frame");
        }
        fn navigate_main(&self, path: &str) {
            self.push(format!("navigate:{path}"));
        }
        fn toast_error(&self, message: &str) {
            self.push(format!("toast_error:{message}"));
        }
    }

    #[derive(Default)]
    struct Events(Mutex<Vec<RegionState>>);
    impl RegionSink for Events {
        fn changed(&self, s: &RegionState) {
            self.0.lock().unwrap().push(s.clone());
        }
    }

    fn monitors() -> Vec<MonitorInfo> {
        vec![
            MonitorInfo {
                id: "built-in".into(),
                name: "Màn hình chính".into(),
                x: 0,
                y: 0,
                width: 3024,
                height: 1964,
                scale_factor: 2.0,
            },
            MonitorInfo {
                id: "external".into(),
                name: "DELL U2720Q".into(),
                x: 3024,
                y: 0,
                width: 2560,
                height: 1440,
                scale_factor: 1.0,
            },
        ]
    }

    fn rect() -> LogicalRect {
        LogicalRect {
            x: 100.0,
            y: 400.0,
            width: 560.0,
            height: 60.0,
        }
    }

    fn setup(dir: &std::path::Path) -> (RegionController, Arc<FakeHost>, Arc<Events>) {
        let host = Arc::new(FakeHost::with(monitors()));
        let ev = Arc::new(Events::default());
        let c = RegionController::open(dir.join("region.json"), host.clone(), ev.clone());
        (c, host, ev)
    }

    #[test]
    fn ac_001_05_start_opens_one_selector_per_monitor_and_hides_main() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, ev) = setup(d.path());
        c.start().unwrap();
        assert_eq!(host.log(), vec!["hide_main", "open_selectors:2"]);
        assert!(c.state().selecting);
        assert!(ev.0.lock().unwrap().last().unwrap().selecting);
        // A second trigger re-opens the overlays (a selector may have been
        // closed from outside the app) instead of getting stuck.
        c.start().unwrap();
        assert_eq!(
            host.log(),
            vec![
                "hide_main",
                "open_selectors:2",
                "close_selectors",
                "hide_main",
                "open_selectors:2"
            ]
        );
    }

    #[test]
    fn ac_001_05_failed_overlay_restores_main_window() {
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(FakeHost {
            fail_open: true,
            ..FakeHost::with(monitors())
        });
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        assert!(matches!(c.start(), Err(RegionError::Window { .. })));
        assert_eq!(count(&host, "show_main"), 1);
        assert!(!c.state().selecting);
    }

    #[test]
    fn ac_001_06_cancel_keeps_previous_region() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        let before = c.state().region;
        c.start().unwrap();
        c.cancel();
        assert_eq!(c.state().region, before);
        assert!(!c.state().selecting);
        // AC-001-65: valid region before -> the main window is not shown.
        assert_eq!(count(&host, "show_main"), 0);
    }

    #[test]
    fn ac_001_06_cancel_is_idempotent_for_window_close_events() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.cancel();
        assert!(host.log().is_empty(), "not selecting: nothing to do");
        c.start().unwrap();
        c.cancel();
        c.cancel(); // the Destroyed event of the window we just closed
        assert_eq!(host.log().iter().filter(|l| *l == "show_main").count(), 1);
    }

    /// Host calls must happen without the controller lock (deadlock fix):
    /// the fake host calls back into the controller from inside a host call.
    #[test]
    fn ac_001_05_host_calls_do_not_hold_the_controller_lock() {
        struct Reentrant(Mutex<Option<Arc<RegionController>>>);
        impl WindowHost for Reentrant {
            fn monitors(&self) -> Vec<MonitorInfo> {
                if let Some(c) = self.0.lock().unwrap().as_ref() {
                    let _ = c.state(); // would deadlock if the lock were held
                }
                monitors()
            }
            fn open_selectors(&self, _: &[MonitorInfo]) -> Result<(), String> {
                if let Some(c) = self.0.lock().unwrap().as_ref() {
                    let _ = c.state();
                }
                Ok(())
            }
            fn close_selectors(&self) {}
            fn hide_main(&self) {}
            fn show_main(&self) {}
            fn main_visible(&self) -> bool {
                true
            }
            fn show_frame(&self, _: &PhysicalRegion) {}
            fn hide_frame(&self) {}
        }
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(Reentrant(Mutex::new(None)));
        let c = Arc::new(RegionController::open(
            d.path().join("r.json"),
            host.clone(),
            Arc::new(Events::default()),
        ));
        *host.0.lock().unwrap() = Some(c.clone());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        *host.0.lock().unwrap() = None;
    }

    #[test]
    fn ac_001_07_confirm_saves_region_emits_and_closes_overlays() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, ev) = setup(d.path());
        c.start().unwrap();
        let st = c.confirm("built-in", rect()).unwrap();
        let r = st.region.unwrap();
        assert_eq!((r.x, r.y, r.width, r.height), (200, 800, 1120, 120));
        assert_eq!(st.status, RegionStatus::Valid);
        assert!(d.path().join("region.json").exists());
        assert!(host.log().contains(&"close_selectors".to_string()));
        assert!(host.log().contains(&"show_frame:1120x120".to_string()));
        assert_eq!(
            ev.0.lock()
                .unwrap()
                .last()
                .unwrap()
                .region
                .as_ref()
                .unwrap()
                .width,
            1120
        );
    }

    #[test]
    fn ac_001_02_backend_rejects_tiny_selection() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, _, _) = setup(d.path());
        c.start().unwrap();
        let tiny = LogicalRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 40.0,
        };
        assert_eq!(c.confirm("built-in", tiny), Err(RegionError::TooSmall));
        assert!(c.state().selecting, "overlay stays open");
    }

    #[test]
    fn ac_001_09_region_reloaded_after_restart() {
        let d = tempfile::TempDir::new().unwrap();
        {
            let (c, _, _) = setup(d.path());
            c.start().unwrap();
            c.confirm("external", rect()).unwrap();
        }
        let (c, host, _) = setup(d.path());
        let st = c.state();
        assert_eq!(st.status, RegionStatus::Valid);
        assert_eq!(st.region.unwrap().monitor_id, "external");
        assert_eq!(host.log(), vec!["show_frame:560x60"]);
    }

    #[test]
    fn ac_001_10_region_on_disconnected_monitor_is_invalid() {
        let d = tempfile::TempDir::new().unwrap();
        {
            let (c, _, _) = setup(d.path());
            c.start().unwrap();
            c.confirm("external", rect()).unwrap();
        }
        let host = Arc::new(FakeHost::with(vec![monitors()[0].clone()]));
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        assert_eq!(c.state().status, RegionStatus::Invalid);
        assert!(host.log().is_empty(), "no frame for an invalid region");
    }

    #[test]
    fn ac_001_11_frame_can_be_hidden_and_shown() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert!(!c.set_frame_visible(false).unwrap().frame_visible);
        assert_eq!(host.log().last().map(String::as_str), Some("hide_frame"));
        c.set_frame_visible(true).unwrap();
        assert_eq!(
            host.log().last().map(String::as_str),
            Some("show_frame:1120x120")
        );
        // persisted
        let (c2, _, _) = setup(d.path());
        assert!(c2.state().frame_visible);
    }

    #[test]
    fn ac_001_12_clear_removes_region_and_frame() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        let st = c.clear().unwrap();
        assert_eq!(st.region, None);
        assert_eq!(st.status, RegionStatus::None);
        assert!(!d.path().join("region.json").exists());
        assert_eq!(host.log().last().map(String::as_str), Some("hide_frame"));
    }

    fn hidden_main_setup(dir: &std::path::Path) -> (RegionController, Arc<FakeHost>) {
        let host = Arc::new(FakeHost {
            main_hidden: true,
            ..FakeHost::with(monitors())
        });
        let c = RegionController::open(
            dir.join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        (c, host)
    }

    fn count(host: &FakeHost, what: &str) -> usize {
        host.log().iter().filter(|l| *l == what).count()
    }

    #[test]
    fn ac_001_62_confirm_new_region_with_main_visible_never_shows_main() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, ev) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert_eq!(count(&host, "show_main"), 0);
        // The frame appears once, at the new region.
        assert_eq!(
            host.log()
                .iter()
                .filter(|l| l.starts_with("show_frame:"))
                .count(),
            1
        );
        assert!(ev.0.lock().unwrap().last().unwrap().frame_visible);
    }

    #[test]
    fn ac_001_62_hidden_frame_stays_hidden_after_confirm() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        c.set_frame_visible(false).unwrap();
        host.log.lock().unwrap().clear();
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert_eq!(count(&host, "show_main"), 0);
        assert!(!host.log().iter().any(|l| l.starts_with("show_frame:")));
    }

    #[test]
    fn ac_001_63_edit_and_confirm_with_main_visible_never_shows_main() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = with_region(d.path());
        host.log.lock().unwrap().clear();
        c.edit_start().unwrap();
        let mut r = rect();
        r.x += 40.0;
        c.confirm("external", r).unwrap();
        assert_eq!(count(&host, "show_main"), 0);
        assert!(host.log().iter().any(|l| l.starts_with("show_frame:")));
    }

    #[test]
    fn ac_001_64_confirm_and_start_path_never_shows_main_in_the_controller() {
        // The start itself goes through `start_or_route` (shows the window
        // only on failure); the controller's `confirm` adds no show_main.
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert_eq!(count(&host, "show_main"), 0);
    }

    #[test]
    fn ac_001_65_cancel_with_valid_region_does_not_show_main_and_frame_returns() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = with_region(d.path());
        host.log.lock().unwrap().clear();
        c.edit_start().unwrap();
        c.cancel();
        c.cancel();
        assert_eq!(count(&host, "show_main"), 0);
        // Hidden for the edit, back at the old place.
        let log = host.log();
        assert!(log.iter().any(|l| l == "hide_frame"));
        assert!(log.iter().any(|l| l.starts_with("show_frame:")));
    }

    fn focus_setup(dir: &std::path::Path, visible: bool) -> (RegionController, Arc<FakeHost>) {
        let host = Arc::new(FakeHost {
            main_hidden: !visible,
            foreground: Some(4242),
            ..FakeHost::with(monitors())
        });
        let c = RegionController::open(
            dir.join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        (c, host)
    }

    #[test]
    fn ac_001_65_confirm_gives_the_focus_back_to_the_previous_app_even_when_main_was_visible() {
        for visible in [true, false] {
            let d = tempfile::TempDir::new().unwrap();
            let (c, host) = focus_setup(d.path(), visible);
            c.start().unwrap();
            c.confirm("built-in", rect()).unwrap();
            assert_eq!(*host.restored.lock().unwrap(), vec![Some(4242)]);
        }
    }

    #[test]
    fn ac_001_66_cancel_without_region_shows_main_and_does_not_restore_focus() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host) = focus_setup(d.path(), true);
        c.start().unwrap();
        c.cancel();
        c.cancel();
        // No valid region + main was visible: the window comes back, no restore.
        assert_eq!(count(&host, "show_main"), 1);
        assert!(host.restored.lock().unwrap().is_empty());
    }

    #[test]
    fn ac_001_39_cancel_with_main_hidden_and_no_region_restores_focus_once() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host) = focus_setup(d.path(), false);
        c.start().unwrap();
        c.cancel();
        c.cancel();
        assert_eq!(count(&host, "show_main"), 0);
        assert_eq!(*host.restored.lock().unwrap(), vec![Some(4242)]);
    }

    #[test]
    fn ac_001_67_open_failure_clears_the_remembered_focus() {
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(FakeHost {
            fail_open: true,
            foreground: Some(4242),
            ..FakeHost::with(monitors())
        });
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        assert!(c.start().is_err());
        assert_eq!(c.lock().prev_focus, FocusToken::default());
        c.cancel();
        assert!(host.restored.lock().unwrap().is_empty());
    }

    #[test]
    fn ac_001_65_cancel_with_a_valid_region_gives_the_focus_back_once() {
        // With a valid region the previous app gets the focus, exactly once.
        let d2 = tempfile::TempDir::new().unwrap();
        let (c2, h2) = focus_setup(d2.path(), true);
        c2.start().unwrap();
        c2.confirm("built-in", rect()).unwrap();
        h2.restored.lock().unwrap().clear();
        c2.edit_start().unwrap();
        c2.cancel();
        c2.cancel();
        assert_eq!(*h2.restored.lock().unwrap(), vec![Some(4242)]);
    }

    #[test]
    fn ac_001_05_focus_is_remembered_before_the_main_window_is_hidden() {
        struct Order(Mutex<Vec<&'static str>>);
        impl WindowHost for Order {
            fn monitors(&self) -> Vec<MonitorInfo> {
                monitors()
            }
            fn open_selectors(&self, _: &[MonitorInfo]) -> Result<(), String> {
                self.0.lock().unwrap().push("open");
                Ok(())
            }
            fn close_selectors(&self) {}
            fn hide_main(&self) {
                self.0.lock().unwrap().push("hide_main");
            }
            fn show_main(&self) {}
            fn main_visible(&self) -> bool {
                true
            }
            fn remember_foreground(&self) -> FocusToken {
                self.0.lock().unwrap().push("remember");
                FocusToken(Some(1))
            }
            fn show_frame(&self, _: &PhysicalRegion) {}
            fn hide_frame(&self) {}
        }
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(Order(Mutex::new(vec![])));
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        c.start().unwrap();
        assert_eq!(
            *host.0.lock().unwrap(),
            vec!["remember", "hide_main", "open"]
        );
    }

    #[test]
    fn ac_001_66_cancel_without_valid_region_shows_main_exactly_once() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.cancel();
        c.cancel();
        assert_eq!(count(&host, "show_main"), 1);
        // Invalid region (monitor gone) counts as no region.
        let invalid_dir = tempfile::TempDir::new().unwrap();
        let (c2, _, _) = setup(invalid_dir.path());
        c2.start().unwrap();
        c2.confirm("external", rect()).unwrap();
        let host3 = Arc::new(FakeHost::with(vec![monitors().remove(0)]));
        let c3 = RegionController::open(
            invalid_dir.path().join("region.json"),
            host3.clone(),
            Arc::new(Events::default()),
        );
        assert_eq!(c3.state().status, RegionStatus::Invalid);
        c3.start().unwrap();
        c3.cancel();
        assert_eq!(count(&host3, "show_main"), 1);
    }

    #[test]
    fn ac_001_67_open_failure_with_main_visible_shows_main_navigates_and_toasts() {
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(FakeHost {
            fail_open: true,
            ..FakeHost::with(monitors())
        });
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        assert!(matches!(c.start(), Err(RegionError::Window { .. })));
        assert_eq!(count(&host, "show_main"), 1);
        assert_eq!(count(&host, "navigate:/"), 1);
        assert_eq!(count(&host, "toast_error:open_failed"), 1);
        assert!(!c.state().selecting);
    }

    #[test]
    fn ac_001_67_open_failure_restores_the_old_frame() {
        let d = tempfile::TempDir::new().unwrap();
        let (_c, _host, _) = with_region(d.path());
        let failing = Arc::new(FakeHost {
            fail_open: true,
            ..FakeHost::with(monitors())
        });
        let c2 = RegionController::open(
            d.path().join("region.json"),
            failing.clone(),
            Arc::new(Events::default()),
        );
        assert!(c2.edit_start().is_err());
        assert!(failing.log().iter().any(|l| l.starts_with("show_frame:")));
        assert_eq!(count(&failing, "show_main"), 1);
    }

    #[test]
    fn ac_001_69_open_failure_with_main_hidden_shows_main_on_translate_page() {
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(FakeHost {
            fail_open: true,
            main_hidden: true,
            ..FakeHost::with(monitors())
        });
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        assert!(matches!(c.start(), Err(RegionError::Window { .. })));
        assert_eq!(count(&host, "show_main"), 1);
        assert_eq!(count(&host, "navigate:/"), 1);
        assert_eq!(count(&host, "toast_error:open_failed"), 1);
    }

    #[test]
    fn ac_001_68_blocking_update_gate_while_selecting_shows_main_once_whatever_it_was() {
        for hidden in [false, true] {
            let d = tempfile::TempDir::new().unwrap();
            let host = Arc::new(FakeHost {
                main_hidden: hidden,
                ..FakeHost::with(monitors())
            });
            let c = RegionController::open(
                d.path().join("region.json"),
                host.clone(),
                Arc::new(Events::default()),
            );
            c.start().unwrap();
            c.set_blocked(true);
            assert_eq!(count(&host, "show_main"), 1, "hidden={hidden}");
            assert!(host.log().iter().any(|l| l == "close_selectors"));
        }
    }

    #[test]
    fn ac_001_38_hidden_main_window_stays_hidden_after_confirm() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host) = hidden_main_setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert_eq!(count(&host, "show_main"), 0);
    }

    #[test]
    fn ac_001_39_hidden_main_window_stays_hidden_after_cancel_and_outside_close() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host) = hidden_main_setup(d.path());
        c.start().unwrap();
        c.cancel(); // Esc / right click
        c.start().unwrap();
        c.start().unwrap(); // re-open must not "remember" our own hide
        c.cancel(); // window destroyed from outside
        c.cancel();
        assert_eq!(count(&host, "show_main"), 0);
        // Update gate while selecting: the notice must be seen, so shown anyway.
        c.start().unwrap();
        c.set_blocked(true);
        assert_eq!(count(&host, "show_main"), 1);
    }

    /// Fake of the macOS activation policy: only showing the main window from
    /// the tray flips `Accessory` to `Regular` (SPEC-020); the region flow has
    /// no way to do it, so with a hidden window the policy never changes.
    #[test]
    fn ac_001_41_hidden_main_window_keeps_accessory_policy() {
        struct Mac {
            inner: FakeHost,
            policy: Mutex<Vec<&'static str>>,
        }
        impl WindowHost for Mac {
            fn monitors(&self) -> Vec<MonitorInfo> {
                self.inner.monitors()
            }
            fn open_selectors(&self, m: &[MonitorInfo]) -> Result<(), String> {
                self.inner.open_selectors(m)
            }
            fn close_selectors(&self) {
                self.inner.close_selectors()
            }
            fn hide_main(&self) {
                self.inner.hide_main()
            }
            fn show_main(&self) {
                self.policy.lock().unwrap().push("regular");
                self.inner.show_main()
            }
            fn main_visible(&self) -> bool {
                false
            }
            fn show_frame(&self, r: &PhysicalRegion) {
                self.inner.show_frame(r)
            }
            fn hide_frame(&self) {
                self.inner.hide_frame()
            }
        }
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(Mac {
            inner: FakeHost::with(monitors()),
            policy: Mutex::new(Vec::new()),
        });
        let c = RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        );
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        c.start().unwrap();
        c.cancel();
        assert!(host.policy.lock().unwrap().is_empty(), "stays Accessory");
    }

    fn with_region(dir: &std::path::Path) -> (RegionController, Arc<FakeHost>, Arc<Events>) {
        let (c, host, ev) = setup(dir);
        c.start().unwrap();
        c.confirm("external", rect()).unwrap();
        (c, host, ev)
    }

    #[test]
    fn ac_001_28_edit_opens_only_the_monitor_holding_the_region_in_adjusting() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = with_region(d.path());
        host.log.lock().unwrap().clear();
        c.edit_start().unwrap();
        let log = host.log();
        assert!(log.contains(&"open_selectors:1".to_string()), "{log:?}");
        assert!(log.contains(&"hide_main".to_string()));
        assert!(c.state().selecting);
        // The selector (window `selector-<gen>-0`) is that monitor.
        assert_eq!(c.monitor_id_at(0).as_deref(), Some("external"));
        // And it starts from the current region, logical coordinates.
        let init = c.selector_init().edit.unwrap();
        assert_eq!(
            (init.x, init.y, init.width, init.height),
            (100.0, 400.0, 560.0, 60.0)
        );
    }

    #[test]
    fn ac_001_28_new_selection_has_no_initial_rect() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, _, _) = setup(d.path());
        c.start().unwrap();
        assert_eq!(c.selector_init().edit, None);
    }

    #[test]
    fn ac_001_28_edit_without_valid_region_is_refused() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        assert_eq!(c.edit_start(), Err(RegionError::NoRegion));
        assert!(host.log().is_empty());
    }

    #[test]
    fn ac_001_30_blocked_edit_is_refused_without_opening_overlays() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = with_region(d.path());
        host.log.lock().unwrap().clear();
        c.set_blocked(true);
        assert_eq!(c.edit_start(), Err(RegionError::Blocked));
        assert!(host.log().is_empty(), "{:?}", host.log());
        assert!(!c.state().selecting);
    }

    #[test]
    fn ac_001_31_edit_gives_the_overlay_the_inverse_of_the_physical_region() {
        for (scale, ox) in [(1.0, 0), (1.5, 3024), (2.0, -1920)] {
            let d = tempfile::TempDir::new().unwrap();
            let mons = vec![MonitorInfo {
                id: "m".into(),
                name: "M".into(),
                x: ox,
                y: 0,
                width: 3000,
                height: 2000,
                scale_factor: scale,
            }];
            let host = Arc::new(FakeHost::with(mons));
            let c = RegionController::open(
                d.path().join("region.json"),
                host.clone(),
                Arc::new(Events::default()),
            );
            c.start().unwrap();
            c.confirm("m", rect()).unwrap();
            let saved = c.state().region.unwrap();
            c.edit_start().unwrap();
            let init = c.selector_init().edit.unwrap();
            let frame_left = (saved.x - ox) as f64 / scale;
            assert!(
                (init.x - frame_left).abs() <= 1.0,
                "scale {scale}: {init:?}"
            );
            assert!((init.width - saved.width as f64 / scale).abs() <= 1.0);
            assert!((init.x - rect().x).abs() <= 1.0);
        }
    }

    #[test]
    fn ac_001_32_unchanged_edit_keeps_the_saved_region_exactly() {
        let d = tempfile::TempDir::new().unwrap();
        let mons = vec![MonitorInfo {
            id: "m".into(),
            name: "M".into(),
            x: 0,
            y: 0,
            width: 2880,
            height: 1620,
            scale_factor: 1.5,
        }];
        let host = Arc::new(FakeHost::with(mons));
        let c = RegionController::open(
            d.path().join("region.json"),
            host,
            Arc::new(Events::default()),
        );
        // A region whose pixels do not survive a logical round trip.
        c.start().unwrap();
        c.confirm(
            "m",
            LogicalRect {
                x: 10.3,
                y: 7.7,
                width: 20.2,
                height: 33.1,
            },
        )
        .unwrap();
        let before = c.state().region.unwrap();
        for _ in 0..3 {
            c.edit_start().unwrap();
            let init = c.selector_init().edit.unwrap();
            // Sub-half-pixel noise from the UI still counts as "no change".
            let noisy = LogicalRect {
                x: init.x + 0.2,
                width: init.width - 0.3,
                ..init
            };
            c.confirm("m", noisy).unwrap();
            assert_eq!(c.state().region.unwrap(), before);
        }
        let saved: Saved =
            serde_json::from_slice(&std::fs::read(d.path().join("region.json")).unwrap()).unwrap();
        assert_eq!(saved.region, before);
    }

    #[test]
    fn ac_001_32_a_real_change_is_saved() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, _, _) = with_region(d.path());
        c.edit_start().unwrap();
        let init = c.selector_init().edit.unwrap();
        let moved = LogicalRect {
            x: init.x + 1.0,
            ..init
        };
        c.confirm("external", moved).unwrap();
        assert_eq!(c.state().region.unwrap().x, 3024 + 101);
    }

    #[test]
    fn ac_001_34_frame_hides_for_edit_and_returns_at_new_or_old_place() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = with_region(d.path());
        // Confirm: hidden, then shown at the new place.
        host.log.lock().unwrap().clear();
        c.edit_start().unwrap();
        assert_eq!(host.log()[0], "hide_frame");
        let init = c.selector_init().edit.unwrap();
        c.confirm(
            "external",
            LogicalRect {
                width: init.width + 40.0,
                ..init
            },
        )
        .unwrap();
        assert_eq!(host.log().last().unwrap(), "show_frame:600x60");
        // Cancel: back at the old place.
        host.log.lock().unwrap().clear();
        c.edit_start().unwrap();
        c.cancel();
        let log = host.log();
        assert_eq!(log.first().unwrap(), "hide_frame");
        assert!(log.contains(&"show_frame:600x60".to_string()), "{log:?}");
        // The frame must never be shown while the overlay is open.
        assert_eq!(count(&host, "hide_frame"), 1);
    }

    #[test]
    fn ac_001_34_frame_the_user_hid_stays_hidden() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = with_region(d.path());
        c.set_frame_visible(false).unwrap();
        host.log.lock().unwrap().clear();
        c.edit_start().unwrap();
        c.cancel();
        c.edit_start().unwrap();
        let init = c.selector_init().edit.unwrap();
        c.confirm("external", init).unwrap();
        let log = host.log();
        assert!(!log.iter().any(|l| l.starts_with("show_frame")), "{log:?}");
        assert!(!log.contains(&"hide_frame".to_string()), "{log:?}");
    }

    #[test]
    fn ac_001_25_cancelled_edit_keeps_the_saved_region_byte_for_byte() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, _, _) = with_region(d.path());
        let path = d.path().join("region.json");
        let before = std::fs::read(&path).unwrap();
        c.edit_start().unwrap();
        c.cancel();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!c.state().selecting);
    }

    #[test]
    fn ac_001_24_confirm_twice_second_is_refused() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert_eq!(
            c.confirm("built-in", rect()),
            Err(RegionError::NotSelecting)
        );
        assert_eq!(count(&host, "close_selectors"), 1);
    }

    #[test]
    fn ac_013_05_blocked_controller_refuses_to_select() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, _, _) = setup(d.path());
        c.set_blocked(true);
        assert_eq!(c.start(), Err(RegionError::Blocked));
    }

    #[test]
    fn ac_008_15_toggle_frame_flips_visibility_only_for_a_valid_region() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        let before = host.log().len();
        assert_eq!(c.toggle_frame().unwrap().status, RegionStatus::None);
        assert_eq!(host.log().len(), before, "no region: nothing happens");
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert!(!c.toggle_frame().unwrap().frame_visible);
        assert_eq!(host.log().last().map(String::as_str), Some("hide_frame"));
        assert!(c.toggle_frame().unwrap().frame_visible);
        assert!(
            host.log()
                .last()
                .is_some_and(|l| l.starts_with("show_frame"))
        );
    }

    #[test]
    fn ac_020_20_concurrent_toggles_never_lose_a_flip() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, _host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        let c = Arc::new(c);
        let hs: Vec<_> = (0..8)
            .map(|_| {
                let c = c.clone();
                std::thread::spawn(move || {
                    for _ in 0..25 {
                        c.toggle_frame().unwrap();
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        // 200 flips from visible = even number: back to visible.
        assert!(c.state().frame_visible);
    }

    #[test]
    fn ac_001_35_selecting_stays_true_until_selectors_are_closed() {
        struct Probe {
            c: Mutex<Option<Arc<RegionController>>>,
            seen: Mutex<Vec<bool>>,
        }
        impl WindowHost for Probe {
            fn monitors(&self) -> Vec<MonitorInfo> {
                monitors()
            }
            fn open_selectors(&self, _: &[MonitorInfo]) -> Result<(), String> {
                Ok(())
            }
            fn close_selectors(&self) {
                if let Some(c) = self.c.lock().unwrap().as_ref() {
                    self.seen.lock().unwrap().push(c.state().selecting);
                    c.cancel(); // the Destroyed event: must be a no-op
                }
            }
            fn hide_main(&self) {}
            fn show_main(&self) {}
            fn main_visible(&self) -> bool {
                true
            }
            fn show_frame(&self, _: &PhysicalRegion) {}
            fn hide_frame(&self) {}
        }
        let d = tempfile::TempDir::new().unwrap();
        let host = Arc::new(Probe {
            c: Mutex::new(None),
            seen: Mutex::new(vec![]),
        });
        let c = Arc::new(RegionController::open(
            d.path().join("region.json"),
            host.clone(),
            Arc::new(Events::default()),
        ));
        *host.c.lock().unwrap() = Some(c.clone());
        c.start().unwrap();
        c.cancel();
        assert_eq!(
            *host.seen.lock().unwrap(),
            [true],
            "still selecting while closing"
        );
        assert!(!c.state().selecting);
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        assert_eq!(*host.seen.lock().unwrap(), [true, true]);
        assert!(!c.state().selecting);
    }

    #[test]
    fn ac_008_15_toggle_frame_ignores_an_invalid_region() {
        let d = tempfile::TempDir::new().unwrap();
        std::fs::write(
            d.path().join("region.json"),
            serde_json::to_vec(&Saved {
                region: PhysicalRegion {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                    monitor_id: "gone".into(),
                    monitor_name: "x".into(),
                    scale_factor: 1.0,
                },
                frame_visible: false,
            })
            .unwrap(),
        )
        .unwrap();
        let (c, host, _) = setup(d.path());
        assert_eq!(c.state().status, RegionStatus::Invalid);
        let st = c.toggle_frame().unwrap();
        assert!(!st.frame_visible, "unchanged");
        assert!(host.log().is_empty());
        // AC-020-22: an invalid region can still be cleared.
        assert_eq!(c.clear_if_set().unwrap().status, RegionStatus::None);
        assert!(!d.path().join("region.json").exists());
    }

    #[test]
    fn ac_008_16_clear_if_set_clears_once_and_ignores_no_region() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, ev) = setup(d.path());
        let events = ev.0.lock().unwrap().len();
        c.clear_if_set().unwrap();
        assert_eq!(ev.0.lock().unwrap().len(), events, "no region: nothing");
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        let hides = host.log().iter().filter(|l| *l == "hide_frame").count();
        assert_eq!(c.clear_if_set().unwrap().status, RegionStatus::None);
        assert_eq!(
            host.log().iter().filter(|l| *l == "hide_frame").count(),
            hides + 1
        );
        assert!(!d.path().join("region.json").exists());
    }

    #[test]
    fn ac_020_22_clear_keeps_main_window_state_and_is_ignored_while_selecting() {
        let d = tempfile::TempDir::new().unwrap();
        let (c, host, _) = setup(d.path());
        c.start().unwrap();
        c.confirm("built-in", rect()).unwrap();
        let shows = host.log().iter().filter(|l| *l == "show_main").count();
        c.clear_if_set().unwrap();
        assert_eq!(
            host.log().iter().filter(|l| *l == "show_main").count(),
            shows,
            "main window is not shown"
        );
        c.start().unwrap();
        assert!(c.clear_if_set().unwrap().selecting, "selecting: ignored");
    }
}
