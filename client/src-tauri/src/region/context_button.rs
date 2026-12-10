//! Context button next to the translation frame and its popup (SPEC-038).
//!
//! The frame window is click-through, so the button is its own small window
//! (`region-context-button`, 24×24 logical, never takes the focus) placed just
//! *outside* the frame; the popup (`region-context-popup`, 360×240) is another
//! window that takes the focus, created when it opens and destroyed 2 s after
//! it closes. Everything that decides where they go and when they show lives
//! here as pure functions plus a controller behind [`ContextButtonHost`], so it
//! is testable without real windows. Unlike the control bar the button never
//! reads the pointer (AC-038-11).
//!
//! Pure functions work in logical px of the monitor holding the region
//! (AC-038-01..03, 25); the physical ones are what the windows use and keep
//! every edge on whole pixels, so nothing lands in the captured image
//! (AC-038-04, 26).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use super::controller::{RegionSink, RegionState, RegionStatus};
use super::focus::FocusToken;
use super::geometry::{LogicalRect, MonitorInfo, PhysicalRegion};
use super::tauri_host::FRAME_BORDER;
use super::toolbar::{ToolbarController, ToolbarPlace};
use crate::translate::context_service::{ContextEvents, ContextFailure, PopupState};

/// Button size, logical px (AC-038-15, 22).
pub const BTN: f64 = 24.0;
/// Popup size, logical px (AC-038-30).
pub const POPUP_SIZE: (f64, f64) = (360.0, 240.0);
/// Gap between popup and frame / button, and minimum gap to the screen edge.
const GAP: f64 = 4.0;
/// A closed popup window is destroyed this long after (AC-038-34).
pub const DESTROY_AFTER: Duration = Duration::from_secs(2);
/// The popup has this long to answer a "save and close" request (focus lost,
/// region changed, shortcut) before it is closed without saving.
pub const FLUSH_TIMEOUT: Duration = Duration::from_secs(3);
/// Capture resumes this long after the popup is hidden (one frame).
pub const OVERLAP_RELEASE: Duration = Duration::from_millis(50);

pub const BUTTON_LABEL: &str = "region-context-button";
pub const POPUP_LABEL: &str = "region-context-popup";
/// Fixed title of both windows: never contains the context (AC-038-12, 30, 80).
/// Key of the window title (`window.context`), worded by `window_titles`.
pub const WINDOW_TITLE: &str = "window.context";
/// Event sent to the popup: save what is typed, then close (AC-038-44, 54).
pub const EVENT_POPUP_FLUSH: &str = "context://popup-flush";
/// Event sent to the main window: focus the context box (AC-038-93).
pub const EVENT_FOCUS_PANEL: &str = "context://focus-panel";

/// How a window of this module is created (AC-038-12, 30).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextWindowSpec {
    pub label: &'static str,
    pub route: &'static str,
    pub title: &'static str,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub focusable: bool,
    pub focused: bool,
    pub resizable: bool,
    pub shadow: bool,
    pub ignore_cursor_events: bool,
    /// Left out of screen captures by the OS where it can (ADR-003).
    pub content_protected: bool,
    /// Neither window activates the app (AC-038-13, AC-038-33).
    pub activation: super::non_activating::Activation,
    /// Logical size.
    pub size: (f64, f64),
}

pub const CONTEXT_BUTTON_WINDOW: ContextWindowSpec = ContextWindowSpec {
    label: BUTTON_LABEL,
    route: "context-button",
    title: WINDOW_TITLE,
    decorations: false,
    transparent: true,
    always_on_top: true,
    skip_taskbar: true,
    focusable: false,
    focused: false,
    resizable: false,
    shadow: false,
    ignore_cursor_events: false,
    content_protected: true,
    activation: super::non_activating::Activation::Never,
    size: (BTN, BTN),
};

pub const CONTEXT_POPUP_WINDOW: ContextWindowSpec = ContextWindowSpec {
    label: POPUP_LABEL,
    route: "context-popup",
    title: WINDOW_TITLE,
    decorations: false,
    transparent: false,
    always_on_top: true,
    skip_taskbar: true,
    focusable: true,
    focused: true,
    resizable: false,
    shadow: false,
    ignore_cursor_events: false,
    content_protected: true,
    activation: super::non_activating::Activation::Never,
    size: POPUP_SIZE,
};

/// A rectangle in global physical px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PxRect {
    pub fn intersects(&self, o: &PxRect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
    fn logical(&self) -> LogicalRect {
        LogicalRect {
            x: self.x as f64,
            y: self.y as f64,
            width: self.w as f64,
            height: self.h as f64,
        }
    }
}

/// Physical padding of the frame window around the region (same as `show_frame`).
pub fn frame_pad(scale: f64) -> i32 {
    (FRAME_BORDER * scale).ceil() as i32
}

/// Physical rectangle of the frame window for `region`.
pub fn frame_rect(region: &PhysicalRegion) -> PxRect {
    let pad = frame_pad(region.scale_factor);
    PxRect {
        x: region.x - pad,
        y: region.y - pad,
        w: region.width as i32 + 2 * pad,
        h: region.height as i32 + 2 * pad,
    }
}

fn intersects(a: &LogicalRect, b: &LogicalRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn inside(r: &LogicalRect, m: &LogicalRect, margin: f64) -> bool {
    r.x >= m.x + margin
        && r.y >= m.y + margin
        && r.x + r.width <= m.x + m.width - margin
        && r.y + r.height <= m.y + m.height - margin
}

fn union(a: &LogicalRect, b: Option<&LogicalRect>) -> LogicalRect {
    let Some(b) = b else { return *a };
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    LogicalRect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

/// First of: above-left, left-top, below-left, right-top of the frame that
/// lies fully on the monitor (no margin). Unit-agnostic (logical or physical).
fn button_in(frame: &LogicalRect, btn: f64, monitor: &LogicalRect) -> Option<(f64, f64)> {
    [
        (frame.x, frame.y - btn),
        (frame.x - btn, frame.y),
        (frame.x, frame.y + frame.height),
        (frame.x + frame.width, frame.y),
    ]
    .into_iter()
    .find(|&(x, y)| {
        inside(
            &LogicalRect {
                x,
                y,
                width: btn,
                height: btn,
            },
            monitor,
            0.0,
        )
    })
}

/// Logical rectangle of the frame: the region grown by [`FRAME_BORDER`].
fn frame_of(region: &LogicalRect) -> LogicalRect {
    LogicalRect {
        x: region.x - FRAME_BORDER,
        y: region.y - FRAME_BORDER,
        width: region.width + 2.0 * FRAME_BORDER,
        height: region.height + 2.0 * FRAME_BORDER,
    }
}

/// Where the button goes (top-left, monitor-local logical px), or `None` when
/// no position keeps it on screen and off the frame (AC-038-01..03, 05).
pub fn context_button_placement(region: LogicalRect, monitor: LogicalRect) -> Option<(f64, f64)> {
    button_in(&frame_of(&region), BTN, &monitor)
}

/// Global physical rectangle of the button for `region` on `monitor`, taken
/// from the physical frame window so edges coincide to the pixel (AC-038-04).
pub fn button_rect_physical(region: &PhysicalRegion, monitor: &MonitorInfo) -> Option<PxRect> {
    let f = frame_rect(region);
    let b = (BTN * region.scale_factor).round() as i32;
    let m = LogicalRect {
        x: monitor.x as f64,
        y: monitor.y as f64,
        width: monitor.width as f64,
        height: monitor.height as f64,
    };
    let (x, y) = button_in(&f.logical(), b as f64, &m)?;
    Some(PxRect {
        x: x as i32,
        y: y as i32,
        w: b,
        h: b,
    })
}

/// Where the popup goes relative to the frame + button (AC-038-25..28).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PopupPlace {
    Above(f64, f64),
    Below(f64, f64),
    Left(f64, f64),
    Right(f64, f64),
    /// No room outside: sits over the region, capture is suspended meanwhile.
    Overlap(f64, f64),
}

impl PopupPlace {
    pub fn origin(&self) -> (f64, f64) {
        match *self {
            PopupPlace::Above(x, y)
            | PopupPlace::Below(x, y)
            | PopupPlace::Left(x, y)
            | PopupPlace::Right(x, y)
            | PopupPlace::Overlap(x, y) => (x, y),
        }
    }
    pub fn is_overlap(&self) -> bool {
        matches!(self, PopupPlace::Overlap(..))
    }
}

fn clamp_to(v: f64, lo: f64, hi: f64) -> Option<f64> {
    (lo <= hi).then(|| v.clamp(lo, hi))
}

/// Unit-agnostic core of the popup placement.
fn popup_in(
    region: &LogicalRect,
    frame: &LogicalRect,
    button: Option<&LogicalRect>,
    monitor: &LogicalRect,
    size: (f64, f64),
    gap: f64,
) -> PopupPlace {
    let (w, h) = size;
    let u = union(frame, button);
    let (l, t) = (monitor.x + gap, monitor.y + gap);
    let (r, b) = (
        monitor.x + monitor.width - gap,
        monitor.y + monitor.height - gap,
    );
    let x_free = clamp_to(u.x, l, r - w);
    let y_free = clamp_to(u.y, t, b - h);
    let candidates = [
        x_free.map(|x| PopupPlace::Above(x, u.y - gap - h)),
        x_free.map(|x| PopupPlace::Below(x, u.y + u.height + gap)),
        y_free.map(|y| PopupPlace::Left(u.x - gap - w, y)),
        y_free.map(|y| PopupPlace::Right(u.x + u.width + gap, y)),
    ];
    let fits = |p: &PopupPlace| {
        let (x, y) = p.origin();
        let rect = LogicalRect {
            x,
            y,
            width: w,
            height: h,
        };
        inside(&rect, monitor, gap) && !intersects(&rect, frame)
    };
    if let Some(p) = candidates.into_iter().flatten().find(fits) {
        return p;
    }
    let ox = region
        .x
        .clamp(monitor.x, (monitor.x + monitor.width - w).max(monitor.x));
    let oy = region
        .y
        .clamp(monitor.y, (monitor.y + monitor.height - h).max(monitor.y));
    PopupPlace::Overlap(ox, oy)
}

/// Popup placement in monitor-local logical px (AC-038-25..28). `button` is
/// `None` when the button could not be shown (the popup then goes around the frame).
pub fn context_popup_placement(
    region: LogicalRect,
    button: Option<LogicalRect>,
    monitor: LogicalRect,
) -> PopupPlace {
    popup_in(
        &region,
        &frame_of(&region),
        button.as_ref(),
        &monitor,
        POPUP_SIZE,
        GAP,
    )
}

/// Physical popup size for a scale factor.
pub fn popup_px_size(scale: f64) -> (u32, u32) {
    (
        (POPUP_SIZE.0 * scale).round() as u32,
        (POPUP_SIZE.1 * scale).round() as u32,
    )
}

/// Popup placement in global physical px (AC-038-26).
pub fn popup_place_physical(
    region: &PhysicalRegion,
    button: Option<PxRect>,
    monitor: &MonitorInfo,
) -> PopupPlace {
    let s = region.scale_factor;
    let (pw, ph) = popup_px_size(s);
    let m = LogicalRect {
        x: monitor.x as f64,
        y: monitor.y as f64,
        width: monitor.width as f64,
        height: monitor.height as f64,
    };
    let reg = PxRect {
        x: region.x,
        y: region.y,
        w: region.width as i32,
        h: region.height as i32,
    };
    popup_in(
        &reg.logical(),
        &frame_rect(region).logical(),
        button.map(|b| b.logical()).as_ref(),
        &m,
        (pw as f64, ph as f64),
        (GAP * s).round(),
    )
}

/// Window plus cursor-free operations the button and the popup need. Tauri
/// implementation: `tauri_host.rs`. Deliberately has no pointer reading
/// (AC-038-11).
pub trait ContextButtonHost: Send + Sync {
    fn monitors(&self) -> Vec<MonitorInfo>;
    /// Creates the button window if needed ([`CONTEXT_BUTTON_WINDOW`]), places
    /// it and shows it without taking the focus.
    fn show(&self, place: &ToolbarPlace);
    fn hide(&self);
    /// Creates the popup window ([`CONTEXT_POPUP_WINDOW`]) at `place` and
    /// focuses it. `Err` = could not create it (no detail in the message).
    fn open_popup(&self, place: &ToolbarPlace) -> Result<(), String>;
    /// Hides the popup.
    fn close_popup(&self);
    /// Destroys the popup window, freeing its webview (AC-038-34).
    fn destroy_popup(&self);
    /// Asks the popup to save what is typed and then close (AC-038-44, 54).
    fn popup_flush(&self);
    /// Main window on the Translate page with the context box focused (AC-038-93).
    fn show_main_context_panel(&self);
    /// One fixed log code (no path, no context text). Tests record it.
    fn log_code(&self, code: &'static str) {
        eprintln!("[context] {code}");
    }
    fn remember_foreground(&self) -> FocusToken;
    fn restore_foreground(&self, token: FocusToken);
}

/// Runs a closure after a delay (real: tokio sleep; tests: manual).
pub type Defer = Arc<dyn Fn(Duration, Box<dyn FnOnce() + Send>) + Send + Sync>;

#[derive(Clone)]
struct Active {
    monitor: MonitorInfo,
    region: PhysicalRegion,
    button: Option<PxRect>,
    button_place: Option<ToolbarPlace>,
}

#[derive(Clone, Copy)]
struct Session {
    id: u64,
    token: FocusToken,
    /// "Save and close" was requested and the popup has not answered yet.
    flushing: bool,
    /// Give the focus back on close (see `request_close`).
    restore: bool,
    /// The window is still being built (the gate is not held meanwhile).
    opening: bool,
    /// A close asked for while `opening`: its `restore` flag.
    close_after_open: Option<bool>,
}

struct Inner {
    active: Option<Active>,
    /// What the button window currently is (host only called on a change).
    shown: Option<ToolbarPlace>,
    session: Option<Session>,
    next_session: u64,
}

enum Op {
    Show(ToolbarPlace),
    Hide,
}

/// Outcome of opening the popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenOutcome {
    Opened,
    /// The model / mode does not take a context (AC-038-18, 94).
    Unsupported,
    /// No valid visible region (AC-038-93).
    NoRegion,
    AlreadyOpen,
    /// Window creation failed (AC-038-85).
    Failed,
}

/// What the `edit_context` shortcut did (AC-038-91..95).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutOutcome {
    Opened,
    /// Popup was open: save and close (AC-038-95).
    Closing,
    /// No region / frame hidden: the main window shows the context box (AC-038-93).
    ShowedMain,
    Ignored,
}

pub struct ContextButtonController {
    host: Arc<dyn ContextButtonHost>,
    toolbar: Arc<ToolbarController>,
    events: Arc<dyn ContextEvents>,
    /// Shared with the capture loop: popup over the region (AC-038-27, 28).
    overlap: Arc<AtomicBool>,
    defer: Defer,
    me: Weak<Self>,
    inner: Mutex<Inner>,
    /// Serialises "decide the op + apply it" (same reason as the toolbar).
    apply_gate: Mutex<()>,
    /// Bumped on every open / close so a late destroy never kills a new popup.
    epoch: AtomicU64,
    /// The `edit_context` shortcut wants the context box shown (AC-038-93).
    focus_request: AtomicBool,
    /// Self-drawn tooltip (SPEC-001 AC-001-87, Q22): goes in the same call as the button.
    tooltip: std::sync::OnceLock<Arc<dyn super::tooltip::PointerListener>>,
}

impl ContextButtonController {
    /// Connects the self-drawn tooltip (set once at startup).
    pub fn set_tooltip(&self, listener: Arc<dyn super::tooltip::PointerListener>) {
        let _ = self.tooltip.set(listener);
    }

    pub fn new(
        host: Arc<dyn ContextButtonHost>,
        toolbar: Arc<ToolbarController>,
        events: Arc<dyn ContextEvents>,
        overlap: Arc<AtomicBool>,
        defer: Defer,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            host,
            toolbar,
            events,
            overlap,
            defer,
            me: me.clone(),
            inner: Mutex::new(Inner {
                active: None,
                shown: None,
                session: None,
                next_session: 1,
            }),
            apply_gate: Mutex::new(()),
            epoch: AtomicU64::new(0),
            focus_request: AtomicBool::new(false),
            tooltip: std::sync::OnceLock::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn gate(&self) -> MutexGuard<'_, ()> {
        self.apply_gate.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn is_popup_open(&self) -> bool {
        self.lock().session.is_some()
    }

    pub fn is_button_shown(&self) -> bool {
        self.lock().shown.is_some()
    }

    fn compute_active(&self, st: &RegionState) -> Option<Active> {
        let region = st.region.as_ref()?;
        if st.status != RegionStatus::Valid || !st.frame_visible || st.selecting {
            return None; // AC-038-07
        }
        let monitor = self
            .host
            .monitors()
            .into_iter()
            .find(|m| m.id == region.monitor_id)?;
        let button = button_rect_physical(region, &monitor);
        let button_place = button.map(|b| ToolbarPlace {
            x: b.x,
            y: b.y,
            width: b.w as u32,
            height: b.h as u32,
            scale_factor: region.scale_factor,
        });
        Some(Active {
            monitor,
            region: region.clone(),
            button,
            button_place,
        })
    }

    /// The region changed: button follows in the same call (AC-038-06..08); an
    /// open popup is saved and closed (AC-038-54, 87).
    pub fn on_region(&self, st: &RegionState) {
        let active = self.compute_active(st); // host call: before taking the lock
        let _gate = self.gate();
        let (op, close_popup) = {
            let mut g = self.lock();
            let moved = g.active.as_ref().map(|a| &a.region) != active.as_ref().map(|a| &a.region);
            g.active = active;
            let want = g.active.as_ref().and_then(|a| a.button_place);
            let op = if want == g.shown {
                None
            } else {
                g.shown = want;
                Some(want.map_or(Op::Hide, Op::Show))
            };
            (op, moved && g.session.is_some())
        };
        match op {
            Some(Op::Show(p)) => {
                self.host.show(&p);
                if let Some(t) = self.tooltip.get() {
                    t.owners_changed(); // the button appeared / moved
                }
            }
            Some(Op::Hide) => {
                if let Some(t) = self.tooltip.get() {
                    t.owner_hidden(BUTTON_LABEL); // AC-001-87: before the button goes
                }
                self.host.hide();
                if let Some(t) = self.tooltip.get() {
                    t.owners_changed();
                }
            }
            None => {}
        }
        drop(_gate);
        if close_popup {
            self.request_close(true, false); // the popup is no longer where it was
        }
    }

    /// Opens the popup (button click, AC-038-29). `supported`: the model takes
    /// a context ([`crate::translate::context_service::ContextSupport`]).
    /// The gate is not held while the window is built (it can take a while);
    /// the session is `opening` meanwhile so a second click cannot start another.
    pub fn open_popup(&self, supported: bool) -> OpenOutcome {
        if !supported {
            return OpenOutcome::Unsupported;
        }
        tracing::debug!("ctx_popup_open_requested"); // time mark only (NFR-038-02)
        let (active, id, token) = {
            let _gate = self.gate();
            {
                let g = self.lock();
                if g.session.is_some() {
                    return OpenOutcome::AlreadyOpen;
                }
                if g.active.is_none() {
                    return OpenOutcome::NoRegion;
                }
            }
            let token = self.host.remember_foreground();
            let mut g = self.lock();
            let Some(active) = g.active.clone() else {
                return OpenOutcome::NoRegion;
            };
            let id = g.next_session;
            g.next_session += 1;
            g.session = Some(Session {
                id,
                token,
                flushing: false,
                restore: true,
                opening: true,
                close_after_open: None,
            });
            (active, id, token)
        };
        self.epoch.fetch_add(1, Ordering::SeqCst); // cancel a pending destroy
        let place = popup_place_physical(&active.region, active.button, &active.monitor);
        let (x, y) = place.origin();
        let (w, h) = popup_px_size(active.region.scale_factor);
        let window = ToolbarPlace {
            x: x as i32,
            y: y as i32,
            width: w,
            height: h,
            scale_factor: active.region.scale_factor,
        };
        if place.is_overlap() {
            self.overlap.store(true, Ordering::SeqCst);
        }
        if self.host.open_popup(&window).is_err() {
            self.lock().session = None;
            self.overlap.store(false, Ordering::SeqCst);
            self.host.restore_foreground(token);
            // One fixed code: no path, no context (AC-038-85).
            self.host.log_code("ctx_popup_create_failed");
            self.events.failed(&ContextFailure { kind: "open" });
            return OpenOutcome::Failed;
        }
        let pending = {
            let mut g = self.lock();
            match g.session.as_mut().filter(|s| s.id == id) {
                Some(s) => {
                    s.opening = false;
                    s.close_after_open.take()
                }
                None => None,
            }
        };
        self.toolbar.set_suppressed(true);
        self.events.popup(&PopupState { open: true });
        if let Some(restore) = pending {
            // The region changed while the window was being built (AC-038-54).
            self.request_close(true, restore);
        }
        OpenOutcome::Opened
    }

    /// The popup lost the focus, the region changed or the shortcut was pressed
    /// again. `save`: ask the popup to save first (it answers with
    /// `context_popup_close`); otherwise close right away (AC-038-44, 45).
    /// `restore`: give the focus back to the app that had it before — only
    /// when the popup still had the focus (Enter, Esc, shortcut), never after
    /// a click on another app or a region change, which would steal it back.
    pub fn request_close(&self, save: bool, restore: bool) {
        let id = {
            let mut g = self.lock();
            let Some(s) = g.session.as_mut() else { return };
            if s.opening {
                s.close_after_open = Some(restore);
                return;
            }
            if save && s.flushing {
                return;
            }
            s.restore = restore;
            s.flushing = save;
            s.id
        };
        if !save {
            self.popup_closed();
            return;
        }
        self.host.popup_flush();
        if let Some(me) = self.me.upgrade() {
            (self.defer)(FLUSH_TIMEOUT, Box::new(move || me.flush_timed_out(id)));
        }
    }

    /// The popup never answered: it is closed, and the button is told that
    /// the text may not have been saved (never a silent loss, AC-038-44, 54).
    pub fn flush_timed_out(&self, id: u64) {
        if self.lock().session.is_some_and(|s| s.id == id) {
            self.events.failed(&ContextFailure { kind: "save" });
            self.popup_closed();
        }
    }

    /// The popup is done (saved, cancelled or timed out): hide it, give the
    /// focus back when allowed, resume capture, bring the bar back (AC-038-33, 34).
    pub fn popup_closed(&self) {
        let Some(session) = self.lock().session.take() else {
            return;
        };
        self.host.close_popup();
        if session.restore {
            self.host.restore_foreground(session.token);
        }
        self.toolbar.set_suppressed(false);
        self.events.popup(&PopupState { open: false });
        // One frame later the popup is surely gone from the screen: capture resumes then.
        if let Some(me) = self.me.upgrade() {
            (self.defer)(
                OVERLAP_RELEASE,
                Box::new(move || {
                    if me.lock().session.is_none() {
                        me.overlap.store(false, Ordering::SeqCst);
                    }
                }),
            );
        }
        let at = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(me) = self.me.upgrade() {
            (self.defer)(
                DESTROY_AFTER,
                Box::new(move || {
                    if me.epoch.load(Ordering::SeqCst) == at {
                        me.host.destroy_popup();
                    }
                }),
            );
        }
    }

    /// The `edit_context` shortcut (AC-038-91..95).
    pub fn on_shortcut(&self, supported: bool) -> ShortcutOutcome {
        if self.is_popup_open() {
            // Also the way out when a popup never got the focus (AC-038-95).
            self.request_close(true, true);
            return ShortcutOutcome::Closing;
        }
        if !supported {
            return ShortcutOutcome::Ignored; // AC-038-94
        }
        match self.open_popup(true) {
            OpenOutcome::Opened => ShortcutOutcome::Opened,
            OpenOutcome::NoRegion => {
                self.focus_request.store(true, Ordering::SeqCst);
                self.host.show_main_context_panel(); // AC-038-93
                ShortcutOutcome::ShowedMain
            }
            _ => ShortcutOutcome::Ignored,
        }
    }

    /// The Translate page asks (on load) whether the context box must be
    /// shown and focused; clears the request (AC-038-93).
    pub fn take_focus_request(&self) -> bool {
        self.focus_request.swap(false, Ordering::SeqCst)
    }
}

impl RegionSink for ContextButtonController {
    fn changed(&self, state: &RegionState) {
        self.on_region(state);
    }
}

#[cfg(test)]
mod tests;
