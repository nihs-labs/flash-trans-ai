//! Control bar attached to the region (SPEC-001 AC-001-42..51, 58): ▶/⏸, ✎, ✕.
//! The bar is its own always-on-top window placed *outside* the region so it
//! never ends up in the captured image. Everything that decides where and when
//! it shows lives here as pure functions plus a controller behind
//! [`ToolbarHost`], so it is testable without real windows or a real cursor.
//! Coordinates in this file are logical px of the monitor holding the region.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::{Instant, MissedTickBehavior};

use super::controller::{RegionSink, RegionState, RegionStatus};
use super::geometry::{LogicalRect, MonitorInfo, PhysicalRegion};

/// Logical size of the bar window (6 buttons of 28 px + gaps + padding:
/// ▶/⏸, Đóng băng, Chép gốc, Chép bản dịch, ✎, ✕ — SPEC-001 AC-001-70,
/// SPEC-039 AC-039-50).
pub const TOOLBAR_SIZE: (f64, f64) = (204.0, 36.0);
/// Longest copy feedback the bar shows ("Không chép được", AC-001-73); a hold
/// request is capped to it.
pub const FEEDBACK_HOLD_MAX_MS: u64 = 3000;
/// Gap between the bar and the region edge, and the minimum gap to the screen edge.
const GAP: f64 = 4.0;
/// Shown regardless of the pointer for this long after a region is selected (AC-001-45).
pub const AUTO_SHOW_MS: u64 = 5000;
/// Pointer at most this close to the bar shows it (AC-001-46).
pub const NEAR_PX: f64 = 48.0;
/// Pointer farther than this for [`FAR_HOLD_MS`] hides it (AC-001-47).
pub const FAR_PX: f64 = 96.0;
pub const FAR_HOLD_MS: u64 = 400;
/// The pointer is read 10 times a second (AC-001-50).
pub const POLL_EVERY: Duration = Duration::from_millis(100);

pub const TOOLBAR_LABEL: &str = "region-toolbar";

/// How the bar window is created (AC-001-58). It must be clickable
/// (`ignore_cursor_events` off) but never take the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarWindowSpec {
    pub label: &'static str,
    pub route: &'static str,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub focusable: bool,
    pub focused: bool,
    pub resizable: bool,
    pub shadow: bool,
    pub ignore_cursor_events: bool,
    /// A click on the bar never activates the app (so never raises the main window).
    pub activation: super::non_activating::Activation,
}

pub const TOOLBAR_WINDOW: ToolbarWindowSpec = ToolbarWindowSpec {
    label: TOOLBAR_LABEL,
    route: "toolbar",
    decorations: false,
    transparent: true,
    always_on_top: true,
    skip_taskbar: true,
    focusable: false,
    focused: false,
    resizable: false,
    shadow: false,
    ignore_cursor_events: false,
    activation: super::non_activating::Activation::Never,
};

pub(crate) fn intersects(a: &LogicalRect, b: &LogicalRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

pub(crate) fn clamp_axis(v: f64, lo: f64, hi: f64) -> Option<f64> {
    (lo <= hi).then(|| v.clamp(lo, hi))
}

/// Where the bar goes (top-left, same space as `region` / `monitor`), or `None`
/// when no position keeps it fully on screen and off the region (AC-001-42..44).
/// Order: above (left edges aligned) → left of → below → right of the region.
/// `avoid` is the context button next to the frame (SPEC-038 AC-038-09, 10): a
/// bar that would cover it slides along the free axis to `avoid` edge + `GAP`.
pub fn toolbar_placement(
    region: LogicalRect,
    size: (f64, f64),
    monitor: LogicalRect,
    avoid: Option<LogicalRect>,
) -> Option<(f64, f64)> {
    let (w, h) = size;
    let (left, top) = (monitor.x, monitor.y);
    let (right, bottom) = (monitor.x + monitor.width, monitor.y + monitor.height);
    // Free axis clamped so the bar keeps GAP px from the screen edge.
    let x_free = clamp_axis(region.x, left + GAP, right - GAP - w);
    let y_free = clamp_axis(region.y, top + GAP, bottom - GAP - h);
    let bar_at = |x: f64, y: f64| LogicalRect {
        x,
        y,
        width: w,
        height: h,
    };
    // Slide past the avoided rectangle on the free axis, only when it is covered.
    let slide_x = |x: f64, y: f64| match avoid {
        Some(a) if intersects(&bar_at(x, y), &a) => (a.x + a.width + GAP, y),
        _ => (x, y),
    };
    let slide_y = |x: f64, y: f64| match avoid {
        Some(a) if intersects(&bar_at(x, y), &a) => (x, a.y + a.height + GAP),
        _ => (x, y),
    };
    let candidates = [
        // above
        x_free.map(|x| slide_x(x, region.y - GAP - h)),
        // left
        y_free.map(|y| slide_y(region.x - GAP - w, y)),
        // below
        x_free.map(|x| slide_x(x, region.y + region.height + GAP)),
        // right
        y_free.map(|y| slide_y(region.x + region.width + GAP, y)),
    ];
    candidates.into_iter().flatten().find(|&(x, y)| {
        let bar = bar_at(x, y);
        x >= left
            && y >= top
            && x + w <= right
            && y + h <= bottom
            && !intersects(&bar, &region)
            && !avoid.is_some_and(|a| intersects(&bar, &a))
    })
}

/// Where the pointer is, relative to the monitor holding the region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointer {
    /// On the same monitor, monitor-local logical px.
    At(f64, f64),
    /// On another monitor or unknown: counts as far away (AC-001-48).
    Away,
}

/// Show / hide state of the bar between ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Visibility {
    pub visible: bool,
    /// Shown regardless of the pointer until this time (AC-001-45).
    auto_until: Option<u64>,
    /// Since when the pointer has been farther than [`FAR_PX`].
    far_since: Option<u64>,
    /// Copy feedback ("Đã chép" / "Không chép được") is on the bar: stays
    /// visible until this time whatever the pointer does (AC-001-74).
    hold_until: Option<u64>,
    /// ✕ pressed: stays hidden until the pointer has left the near zone.
    dismissed: bool,
}

impl Visibility {
    /// Just selected a region: show now for [`AUTO_SHOW_MS`] (AC-001-45).
    pub fn auto_shown(now_ms: u64) -> Self {
        Self {
            visible: true,
            auto_until: Some(now_ms + AUTO_SHOW_MS),
            ..Self::default()
        }
    }

    /// A copy button was pressed: keep the bar for `ms` (AC-001-74).
    pub fn feedback_hold(mut self, now_ms: u64, ms: u64) -> Self {
        let until = now_ms + ms.min(FEEDBACK_HOLD_MAX_MS);
        self.hold_until = Some(self.hold_until.map_or(until, |u| u.max(until)));
        self.visible = true;
        self.dismissed = false;
        self
    }

    /// A `no_text` / error badge needs to be seen: shown now for `ms`, at most
    /// [`AUTO_SHOW_MS`], then the pointer rules of AC-001-45 apply (SPEC-036 AC-036-96).
    pub fn attention(mut self, now_ms: u64, ms: u64) -> Self {
        let until = now_ms + ms.min(AUTO_SHOW_MS);
        self.auto_until = Some(self.auto_until.map_or(until, |u| u.max(until)));
        self.visible = true;
        self.dismissed = false;
        self
    }

    /// ✕ Ẩn (AC-001-57): hidden now, back on the next approach.
    pub fn dismissed(self) -> Self {
        Self {
            visible: false,
            dismissed: true,
            ..Self::default()
        }
    }
}

fn distance_to(bar: &LogicalRect, p: Pointer) -> f64 {
    let Pointer::At(x, y) = p else {
        return f64::INFINITY;
    };
    let dx = (bar.x - x).max(x - (bar.x + bar.width)).max(0.0);
    let dy = (bar.y - y).max(y - (bar.y + bar.height)).max(0.0);
    dx.hypot(dy)
}

/// Next show / hide state for the pointer position (AC-001-45..48).
pub fn toolbar_visibility(
    mut s: Visibility,
    bar: &LogicalRect,
    pointer: Pointer,
    now_ms: u64,
) -> Visibility {
    let dist = distance_to(bar, pointer);
    if dist > NEAR_PX {
        s.dismissed = false;
    }
    // AC-001-74: the copy feedback finishes before AC-001-47 applies.
    if let Some(until) = s.hold_until {
        if now_ms < until {
            s.visible = true;
            s.far_since = None;
            return s;
        }
        s.hold_until = None;
    }
    if let Some(until) = s.auto_until {
        if now_ms < until {
            s.visible = true;
            s.far_since = None;
            return s;
        }
        s.auto_until = None;
    }
    if s.dismissed {
        s.visible = false;
        s.far_since = None;
        return s;
    }
    if dist <= NEAR_PX {
        s.visible = true;
        s.far_since = None;
    } else if dist > FAR_PX {
        let since = *s.far_since.get_or_insert(now_ms);
        if now_ms.saturating_sub(since) >= FAR_HOLD_MS {
            s.visible = false;
        }
    } else {
        s.far_since = None; // 48..96 px: keep as is (no flicker)
    }
    s
}

/// Physical rectangle the bar window is placed on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarPlace {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

/// Window / cursor operations the bar needs. Tauri implementation: `tauri_host.rs`.
pub trait ToolbarHost: Send + Sync {
    fn monitors(&self) -> Vec<MonitorInfo>;
    /// Global pointer position in physical px.
    fn cursor(&self) -> Option<(f64, f64)>;
    /// Creates the window if needed ([`TOOLBAR_WINDOW`]), places it (size first,
    /// then position) and shows it without taking the focus.
    fn show(&self, place: &ToolbarPlace);
    fn hide(&self);
}

#[derive(Clone)]
struct Active {
    monitor: MonitorInfo,
    /// Bar rectangle, monitor-local logical px.
    bar: LogicalRect,
    place: ToolbarPlace,
}

struct Inner {
    active: Option<Active>,
    vis: Visibility,
    /// What the window currently is (so the host is only called on a change).
    shown: Option<ToolbarPlace>,
    /// The context popup is open: the bar stays hidden (SPEC-038 AC-038-32).
    suppressed: bool,
}

enum Op {
    Show(ToolbarPlace),
    Hide,
}

pub struct ToolbarController {
    host: Arc<dyn ToolbarHost>,
    inner: Mutex<Inner>,
    /// Serialises "decide the op + apply it to the host" so a slow `tick`
    /// can never show a window after `on_region` / `dismiss` hid it (the
    /// `inner` lock itself is never held across a host call).
    apply_gate: Mutex<()>,
    epoch: Instant,
    wake: Notify,
    /// The self-drawn tooltip (SPEC-001 AC-001-75..98): fed with the pointer
    /// reads of [`Self::tick`] and told when the bar hides.
    tooltip: OnceLock<Arc<dyn super::tooltip::PointerListener>>,
}

impl ToolbarController {
    pub fn new(host: Arc<dyn ToolbarHost>) -> Self {
        Self {
            host,
            inner: Mutex::new(Inner {
                active: None,
                vis: Visibility::default(),
                shown: None,
                suppressed: false,
            }),
            apply_gate: Mutex::new(()),
            epoch: Instant::now(),
            wake: Notify::new(),
            tooltip: OnceLock::new(),
        }
    }

    /// Connects the self-drawn tooltip (set once at startup).
    pub fn set_tooltip(&self, listener: Arc<dyn super::tooltip::PointerListener>) {
        let _ = self.tooltip.set(listener);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn gate(&self) -> MutexGuard<'_, ()> {
        self.apply_gate.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// Whether the pointer must be polled (AC-001-49 / 50).
    pub fn is_active(&self) -> bool {
        self.lock().active.is_some()
    }

    /// Whether the bar window is currently shown.
    pub fn is_shown(&self) -> bool {
        self.lock().shown.is_some()
    }

    fn compute_active(&self, st: &RegionState) -> Option<Active> {
        let region: &PhysicalRegion = st.region.as_ref()?;
        if st.status != RegionStatus::Valid || !st.frame_visible || st.selecting {
            return None; // AC-001-49
        }
        let monitor = self
            .host
            .monitors()
            .into_iter()
            .find(|m| m.id == region.monitor_id)?;
        let s = monitor.scale_factor;
        let local = LogicalRect {
            x: (region.x - monitor.x) as f64 / s,
            y: (region.y - monitor.y) as f64 / s,
            width: region.width as f64 / s,
            height: region.height as f64 / s,
        };
        let screen = LogicalRect {
            x: 0.0,
            y: 0.0,
            width: monitor.width as f64 / s,
            height: monitor.height as f64 / s,
        };
        // The context button sits next to the frame; the bar steps aside (AC-038-09, 10).
        let avoid =
            super::context_button::button_rect_physical(region, &monitor).map(|b| LogicalRect {
                x: (b.x - monitor.x) as f64 / s,
                y: (b.y - monitor.y) as f64 / s,
                width: b.w as f64 / s,
                height: b.h as f64 / s,
            });
        let (bx, by) = toolbar_placement(local, TOOLBAR_SIZE, screen, avoid)?; // AC-001-44
        let place = ToolbarPlace {
            x: monitor.x + (bx * s).round() as i32,
            y: monitor.y + (by * s).round() as i32,
            width: (TOOLBAR_SIZE.0 * s).round() as u32,
            height: (TOOLBAR_SIZE.1 * s).round() as u32,
            scale_factor: s,
        };
        Some(Active {
            monitor,
            bar: LogicalRect {
                x: bx,
                y: by,
                width: TOOLBAR_SIZE.0,
                height: TOOLBAR_SIZE.1,
            },
            place,
        })
    }

    /// The region changed (AC-001-51). `from_selector`: the region was just
    /// chosen in the selector, so the bar shows for [`AUTO_SHOW_MS`].
    pub fn on_region(&self, st: &RegionState, from_selector: bool) {
        if let Some(t) = self.tooltip.get() {
            t.region_changed(); // AC-001-88
        }
        let active = self.compute_active(st); // host call: before taking the lock
        let now = self.now_ms();
        let _gate = self.gate();
        let op = {
            let mut g = self.lock();
            let was_active = g.active.is_some();
            g.active = active;
            match &g.active {
                None => g.vis = Visibility::default(),
                Some(_) if from_selector => g.vis = Visibility::auto_shown(now),
                Some(_) if !was_active => g.vis = Visibility::default(),
                Some(_) => {}
            }
            Self::reconcile(&mut g)
        };
        self.apply(op);
        if self.is_active() {
            self.wake.notify_one();
        }
    }

    /// ✕ Ẩn (AC-001-57).
    pub fn dismiss(&self) {
        let _gate = self.gate();
        let op = {
            let mut g = self.lock();
            g.vis = g.vis.dismissed();
            Self::reconcile(&mut g)
        };
        self.apply(op);
    }

    /// Popup of the context button open / closed: hides the bar while it is open
    /// and gives it back to the normal pointer rules afterwards (AC-038-32).
    pub fn set_suppressed(&self, suppressed: bool) {
        let _gate = self.gate();
        let op = {
            let mut g = self.lock();
            if g.suppressed == suppressed {
                return;
            }
            g.suppressed = suppressed;
            Self::reconcile(&mut g)
        };
        self.apply(op);
    }

    /// A copy button on the bar was pressed: keep the bar visible while its
    /// feedback is shown (AC-001-74). No-op while the bar is not active.
    pub fn hold_for_feedback(&self, ms: u64) {
        let _gate = self.gate();
        let now = self.now_ms();
        let op = {
            let mut g = self.lock();
            if g.active.is_none() {
                return;
            }
            g.vis = g.vis.feedback_hold(now, ms);
            Self::reconcile(&mut g)
        };
        self.apply(op);
    }

    /// Shows the bar for `ms` (≤ [`AUTO_SHOW_MS`]) so a badge is seen (SPEC-036
    /// AC-036-96). No-op while the bar is not active (AC-001-49: frame hidden,
    /// selecting, no valid region) or while the context popup is open (`suppressed`).
    pub fn attention(&self, ms: u64) {
        let _gate = self.gate();
        let now = self.now_ms();
        let op = {
            let mut g = self.lock();
            // AC-001-49 wins: no bar, or the context popup is open (`suppressed`).
            if g.active.is_none() || g.suppressed {
                return;
            }
            g.vis = g.vis.attention(now, ms);
            Self::reconcile(&mut g)
        };
        self.apply(op);
    }

    /// Brings the window in line with `active` + `vis`.
    fn reconcile(g: &mut Inner) -> Option<Op> {
        let want = g
            .active
            .as_ref()
            .filter(|_| g.vis.visible && !g.suppressed)
            .map(|a| a.place);
        if want == g.shown {
            return None;
        }
        g.shown = want;
        Some(want.map_or(Op::Hide, Op::Show))
    }

    fn apply(&self, op: Option<Op>) {
        match op {
            Some(Op::Show(p)) => {
                self.host.show(&p);
                if let Some(t) = self.tooltip.get() {
                    t.owners_changed(); // the bar appeared / moved
                }
            }
            Some(Op::Hide) => {
                // AC-001-87: the tooltip goes in the same call, before the bar.
                if let Some(t) = self.tooltip.get() {
                    t.owner_hidden(TOOLBAR_LABEL);
                }
                self.host.hide();
                if let Some(t) = self.tooltip.get() {
                    t.owners_changed(); // read again after the bar is really gone
                }
            }
            None => {}
        }
    }

    /// One pointer read and the resulting show / hide (AC-001-46..48).
    pub fn tick(&self) {
        let Some(active) = self.lock().active.clone() else {
            return;
        };
        let m = &active.monitor;
        let cursor = self.host.cursor();
        if let Some(t) = self.tooltip.get() {
            t.sample(cursor); // AC-001-94 a: the same read, no extra one
        }
        let pointer = match cursor {
            Some((cx, cy))
                if cx >= m.x as f64
                    && cy >= m.y as f64
                    && cx < (m.x + m.width as i32) as f64
                    && cy < (m.y + m.height as i32) as f64 =>
            {
                Pointer::At(
                    (cx - m.x as f64) / m.scale_factor,
                    (cy - m.y as f64) / m.scale_factor,
                )
            }
            _ => Pointer::Away,
        };
        let _gate = self.gate();
        let now = self.now_ms();
        let op = {
            let mut g = self.lock();
            if g.active.is_none() {
                return; // went inactive while reading
            }
            g.vis = toolbar_visibility(g.vis, &active.bar, pointer, now);
            Self::reconcile(&mut g)
        };
        self.apply(op);
    }

    /// Polls the pointer every [`POLL_EVERY`] while the bar applies and sleeps
    /// (reading nothing) otherwise (AC-001-50). Spawn once at startup.
    pub async fn run(self: Arc<Self>) {
        loop {
            while !self.is_active() {
                self.wake.notified().await;
            }
            let mut every = tokio::time::interval(POLL_EVERY);
            every.set_missed_tick_behavior(MissedTickBehavior::Delay);
            while self.is_active() {
                every.tick().await;
                self.tick();
            }
        }
    }
}

impl RegionSink for ToolbarController {
    fn changed(&self, state: &RegionState) {
        self.on_region(state, false);
    }

    fn selected(&self, state: &RegionState) {
        self.on_region(state, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = TOOLBAR_SIZE.0;
    const H: f64 = TOOLBAR_SIZE.1;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width,
            height,
        }
    }

    fn screen() -> LogicalRect {
        rect(0.0, 0.0, 1512.0, 982.0)
    }

    fn bar_at((x, y): (f64, f64)) -> LogicalRect {
        rect(x, y, W, H)
    }

    #[test]
    fn ac_001_42_bar_goes_above_the_region_left_aligned() {
        let r = rect(300.0, 400.0, 560.0, 60.0);
        assert_eq!(
            toolbar_placement(r, TOOLBAR_SIZE, screen(), None),
            Some((300.0, 400.0 - 4.0 - H))
        );
        // Region too far right: the bar is clamped to stay 4 px inside the screen.
        let r = rect(1480.0, 400.0, 30.0, 60.0);
        assert_eq!(
            toolbar_placement(r, TOOLBAR_SIZE, screen(), None),
            Some((1512.0 - 4.0 - W, 400.0 - 4.0 - H))
        );
        // Exactly height + 4 px of room above is enough.
        let r = rect(100.0, H + 4.0, 200.0, 100.0);
        assert_eq!(
            toolbar_placement(r, TOOLBAR_SIZE, screen(), None),
            Some((100.0, 0.0))
        );
    }

    #[test]
    fn ac_001_43_falls_back_left_then_below_then_right() {
        let s = screen();
        // Not enough room above: left of the region, top edges aligned.
        let r = rect(300.0, 10.0, 200.0, 100.0);
        assert_eq!(
            toolbar_placement(r, TOOLBAR_SIZE, s, None),
            Some((300.0 - 4.0 - W, 10.0_f64.max(4.0)))
        );
        // No room above or left: below, left edges aligned.
        let r = rect(10.0, 10.0, 200.0, 100.0);
        assert_eq!(
            toolbar_placement(r, TOOLBAR_SIZE, s, None),
            Some((10.0, 10.0 + 100.0 + 4.0))
        );
        // No room above, left or below: right of the region.
        let r = rect(10.0, 10.0, 200.0, 960.0);
        assert_eq!(
            toolbar_placement(r, TOOLBAR_SIZE, s, None),
            Some((10.0 + 200.0 + 4.0, 10.0))
        );
    }

    #[test]
    fn ac_001_44_bar_never_overlaps_the_region_or_leaves_the_screen() {
        let screens = [
            (rect(0.0, 0.0, 1512.0, 982.0), 2.0),
            (rect(-1920.0, -300.0, 1920.0, 1080.0), 1.0),
            (rect(1512.0, 0.0, 1280.0, 720.0), 1.0),
        ];
        for (s, _scale) in screens {
            let (l, t, r_, b) = (s.x, s.y, s.x + s.width, s.y + s.height);
            let regions = [
                rect(l, t, 200.0, 100.0),
                rect(r_ - 200.0, t, 200.0, 100.0),
                rect(l, b - 100.0, 200.0, 100.0),
                rect(r_ - 200.0, b - 100.0, 200.0, 100.0),
                rect(l + 400.0, t + 300.0, 300.0, 200.0),
                rect(l + 8.0, t + 8.0, s.width - 16.0, s.height - 60.0),
                rect(l + 100.0, t, s.width - 200.0, s.height),
            ];
            for region in regions {
                if let Some(p) = toolbar_placement(region, TOOLBAR_SIZE, s, None) {
                    let bar = bar_at(p);
                    assert!(!intersects(&bar, &region), "{bar:?} overlaps {region:?}");
                    assert!(bar.x >= l && bar.y >= t, "{bar:?} off {s:?}");
                    assert!(bar.x + W <= r_ && bar.y + H <= b, "{bar:?} off {s:?}");
                }
            }
        }
        // Almost full screen: nowhere to put it, so no bar.
        let full = rect(2.0, 2.0, 1508.0, 978.0);
        assert_eq!(toolbar_placement(full, TOOLBAR_SIZE, screen(), None), None);
        assert_eq!(
            toolbar_placement(screen(), TOOLBAR_SIZE, screen(), None),
            None
        );
    }

    fn at(x: f64, y: f64) -> Pointer {
        Pointer::At(x, y)
    }

    #[test]
    fn ac_001_45_auto_shown_for_five_seconds_regardless_of_the_pointer() {
        let bar = bar_at((300.0, 300.0));
        let mut s = Visibility::auto_shown(1000);
        for now in [1000, 3000, 5999] {
            s = toolbar_visibility(s, &bar, Pointer::Away, now);
            assert!(s.visible, "t={now}");
        }
        // After 5000 ms the far rule applies: hidden once far for 400 ms.
        s = toolbar_visibility(s, &bar, Pointer::Away, 6000);
        assert!(s.visible, "far timer only just started");
        s = toolbar_visibility(s, &bar, Pointer::Away, 6400);
        assert!(!s.visible);
    }

    #[test]
    fn ac_001_46_pointer_within_48px_shows_the_bar() {
        let bar = bar_at((300.0, 300.0));
        let hidden = Visibility::default();
        // 48 px left of the bar, level with it.
        assert!(toolbar_visibility(hidden, &bar, at(300.0 - 48.0, 310.0), 0).visible);
        // 49 px: still hidden.
        assert!(!toolbar_visibility(hidden, &bar, at(300.0 - 49.0, 310.0), 0).visible);
        // Diagonal distance counts (30, 40 → 50 px away).
        assert!(!toolbar_visibility(hidden, &bar, at(300.0 - 30.0, 300.0 - 40.0), 0).visible);
    }

    #[test]
    fn ac_001_47_hides_after_400ms_beyond_96px_and_keeps_state_in_between() {
        let bar = bar_at((300.0, 300.0));
        let mut s = Visibility {
            visible: true,
            ..Visibility::default()
        };
        // 97 px away: needs 400 ms in a row.
        s = toolbar_visibility(s, &bar, at(300.0 - 97.0, 310.0), 0);
        assert!(s.visible);
        s = toolbar_visibility(s, &bar, at(300.0 - 97.0, 310.0), 399);
        assert!(s.visible);
        // Back into the 48..96 band resets the timer and changes nothing.
        s = toolbar_visibility(s, &bar, at(300.0 - 70.0, 310.0), 450);
        assert!(s.visible);
        s = toolbar_visibility(s, &bar, at(300.0 - 97.0, 310.0), 500);
        s = toolbar_visibility(s, &bar, at(300.0 - 97.0, 310.0), 899);
        assert!(s.visible, "timer restarted at 500");
        s = toolbar_visibility(s, &bar, at(300.0 - 97.0, 310.0), 900);
        assert!(!s.visible);
        // Hidden stays hidden inside the 48..96 band.
        s = toolbar_visibility(s, &bar, at(300.0 - 70.0, 310.0), 1000);
        assert!(!s.visible);
        // On the bar: always visible.
        s = toolbar_visibility(s, &bar, at(320.0, 310.0), 1100);
        assert!(s.visible);
    }

    #[test]
    fn ac_001_48_pointer_on_another_monitor_counts_as_far() {
        let bar = bar_at((300.0, 300.0));
        let mut s = Visibility {
            visible: true,
            ..Visibility::default()
        };
        s = toolbar_visibility(s, &bar, Pointer::Away, 0);
        assert!(s.visible);
        s = toolbar_visibility(s, &bar, Pointer::Away, 400);
        assert!(!s.visible);
        // It never shows a hidden bar either.
        s = toolbar_visibility(s, &bar, Pointer::Away, 800);
        assert!(!s.visible);
    }

    #[test]
    fn ac_001_57_dismissed_bar_returns_only_on_the_next_approach() {
        let bar = bar_at((300.0, 300.0));
        let mut s = Visibility::auto_shown(0).dismissed();
        assert!(!s.visible);
        // Pointer is still on the bar (the ✕ was just clicked): stays hidden.
        s = toolbar_visibility(s, &bar, at(320.0, 310.0), 100);
        assert!(!s.visible);
        // Leaves the near zone, then approaches again.
        s = toolbar_visibility(s, &bar, at(300.0 - 70.0, 310.0), 200);
        assert!(!s.visible);
        s = toolbar_visibility(s, &bar, at(300.0 - 20.0, 310.0), 300);
        assert!(s.visible);
    }

    #[test]
    fn ac_001_74_feedback_keeps_the_bar_until_it_ends_then_far_rule_applies() {
        let bar = bar_at((300.0, 300.0));
        // Bar visible, pointer far away, copy pressed at t=1000 (1500 ms).
        let mut s = Visibility {
            visible: true,
            ..Visibility::default()
        }
        .feedback_hold(1000, 1500);
        for now in [1000, 1500, 2000, 2499] {
            s = toolbar_visibility(s, &bar, at(300.0 - 200.0, 310.0), now);
            assert!(s.visible, "held at t={now}");
        }
        // Feedback over: AC-001-47 starts counting (400 ms beyond 96 px).
        s = toolbar_visibility(s, &bar, at(300.0 - 200.0, 310.0), 2500);
        assert!(s.visible, "far timer only just started");
        s = toolbar_visibility(s, &bar, at(300.0 - 200.0, 310.0), 2900);
        assert!(!s.visible);
        // "Không chép được" lasts 3000 ms; a longer request is capped.
        let s = Visibility::default().feedback_hold(0, 60_000);
        let s = toolbar_visibility(s, &bar, Pointer::Away, 2999);
        assert!(s.visible);
        let s = toolbar_visibility(s, &bar, Pointer::Away, 3000);
        let s = toolbar_visibility(s, &bar, Pointer::Away, 3400);
        assert!(!s.visible);
    }

    #[test]
    fn ac_001_74_bar_has_room_for_five_buttons_and_still_never_overlaps_the_region() {
        // 6 buttons of at least 24 px (AC-001-70, AC-039-50).
        assert!(TOOLBAR_SIZE.0 >= 6.0 * 24.0);
        assert_eq!(TOOLBAR_SIZE, (204.0, 36.0), "AC-039-50");
        let s = screen();
        for r in [
            rect(0.0, 0.0, 200.0, 100.0),
            rect(1312.0, 0.0, 200.0, 100.0),
            rect(300.0, 400.0, 560.0, 60.0),
            rect(0.0, 880.0, 1512.0, 102.0),
        ] {
            if let Some(p) = toolbar_placement(r, TOOLBAR_SIZE, s, None) {
                let bar = bar_at(p);
                assert!(!intersects(&bar, &r), "{r:?}");
                assert!(bar.x >= 0.0 && bar.x + W <= s.width);
            }
        }
    }

    // ------------------------------------------------------------ controller

    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct FakeToolbarHost {
        monitors: Vec<MonitorInfo>,
        cursor: Mutex<Option<(f64, f64)>>,
        reads: AtomicUsize,
        log: Mutex<Vec<String>>,
    }

    impl FakeToolbarHost {
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
        fn set_cursor(&self, c: Option<(f64, f64)>) {
            *self.cursor.lock().unwrap() = c;
        }
        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    impl ToolbarHost for FakeToolbarHost {
        fn monitors(&self) -> Vec<MonitorInfo> {
            self.monitors.clone()
        }
        fn cursor(&self) -> Option<(f64, f64)> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            *self.cursor.lock().unwrap()
        }
        fn show(&self, p: &ToolbarPlace) {
            self.log
                .lock()
                .unwrap()
                .push(format!("show:{},{},{}x{}", p.x, p.y, p.width, p.height));
        }
        fn hide(&self) {
            self.log.lock().unwrap().push("hide".into());
        }
    }

    fn monitor() -> MonitorInfo {
        MonitorInfo {
            id: "built-in".into(),
            name: "Màn hình chính".into(),
            x: 0,
            y: 0,
            width: 3024,
            height: 1964,
            scale_factor: 2.0,
        }
    }

    fn state_of(x: i32, y: i32, w: u32, h: u32) -> RegionState {
        RegionState {
            region: Some(PhysicalRegion {
                x,
                y,
                width: w,
                height: h,
                monitor_id: "built-in".into(),
                monitor_name: "Màn hình chính".into(),
                scale_factor: 2.0,
            }),
            status: RegionStatus::Valid,
            frame_visible: true,
            selecting: false,
        }
    }

    fn valid() -> RegionState {
        state_of(600, 800, 1120, 120) // logical 300,400 560x60
    }

    fn controller() -> (Arc<ToolbarController>, Arc<FakeToolbarHost>) {
        let host = Arc::new(FakeToolbarHost {
            monitors: vec![monitor()],
            ..Default::default()
        });
        (Arc::new(ToolbarController::new(host.clone())), host)
    }

    /// Bar above the region: logical (300, 360) → physical (600, 720), 216×72.
    const SHOWN_ABOVE: &str = "show:650,720,408x72"; // 28 px right of the context button (SPEC-038)

    /// A slow `show` must not land after a later `dismiss` already hid the bar.
    #[test]
    fn ac_001_51_slow_show_never_lands_after_a_later_hide() {
        struct Slow(Mutex<Vec<&'static str>>);
        impl ToolbarHost for Slow {
            fn monitors(&self) -> Vec<MonitorInfo> {
                vec![monitor()]
            }
            fn cursor(&self) -> Option<(f64, f64)> {
                None
            }
            fn show(&self, _: &ToolbarPlace) {
                std::thread::sleep(std::time::Duration::from_millis(80));
                self.0.lock().unwrap().push("show");
            }
            fn hide(&self) {
                self.0.lock().unwrap().push("hide");
            }
        }
        let host = Arc::new(Slow(Mutex::new(vec![])));
        let c = Arc::new(ToolbarController::new(host.clone()));
        let c2 = c.clone();
        let t = std::thread::spawn(move || c2.on_region(&valid(), true));
        std::thread::sleep(std::time::Duration::from_millis(20));
        c.dismiss();
        t.join().unwrap();
        assert!(!c.is_shown());
        assert_eq!(host.0.lock().unwrap().last(), Some(&"hide"));
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_49_bar_hidden_while_selecting_or_frame_hidden_or_no_region() {
        let (c, host) = controller();
        c.on_region(&valid(), true);
        assert_eq!(host.log(), [SHOWN_ABOVE]);
        assert!(c.is_active());

        // Selecting / editing.
        c.on_region(
            &RegionState {
                selecting: true,
                ..valid()
            },
            false,
        );
        assert_eq!(host.log(), [SHOWN_ABOVE, "hide"]);
        assert!(!c.is_active() && !c.is_shown());

        // Back from the selector → shown again.
        c.on_region(&valid(), true);
        assert!(c.is_shown());

        // "Ẩn khung".
        c.on_region(
            &RegionState {
                frame_visible: false,
                ..valid()
            },
            false,
        );
        assert!(!c.is_active() && !c.is_shown());

        // No region / invalid region.
        c.on_region(&valid(), true);
        c.on_region(
            &RegionState {
                region: None,
                status: RegionStatus::None,
                ..valid()
            },
            false,
        );
        assert!(!c.is_active() && !c.is_shown());
        c.on_region(&valid(), true);
        c.on_region(
            &RegionState {
                status: RegionStatus::Invalid,
                ..valid()
            },
            false,
        );
        assert!(!c.is_active() && !c.is_shown());

        // No room for the bar (region ≈ full screen): never shown.
        c.on_region(&state_of(4, 4, 3016, 1956), true);
        assert!(!c.is_active() && !c.is_shown());
        // The log never mentions the main window: the bar has no way to show it.
        assert!(
            host.log()
                .iter()
                .all(|l| l.starts_with("show:") || l == "hide")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_50_pointer_read_ten_times_a_second_and_never_when_not_applicable() {
        let (c, host) = controller();
        host.set_cursor(Some((650.0, 900.0)));
        tokio::spawn(c.clone().run());
        tokio::task::yield_now().await;
        // Nothing to show → no reads.
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(host.reads(), 0);

        // A valid region and a visible frame: 10 s → 100 reads (± 1 per second).
        c.on_region(&valid(), false);
        tokio::time::sleep(Duration::from_secs(10)).await;
        let n = host.reads();
        assert!((90..=110).contains(&n), "reads = {n}");

        // Selecting: the polling stops.
        c.on_region(
            &RegionState {
                selecting: true,
                ..valid()
            },
            false,
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
        let stopped = host.reads();
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(host.reads(), stopped);

        // And resumes afterwards.
        c.on_region(&valid(), false);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(host.reads() >= stopped + 9);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_46_ticks_show_and_hide_the_window_as_the_pointer_moves() {
        let (c, host) = controller();
        tokio::spawn(c.clone().run());
        // New region not from the selector: hidden until the pointer comes near.
        host.set_cursor(Some((2500.0, 1800.0)));
        c.on_region(&valid(), false);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert!(host.log().is_empty(), "{:?}", host.log());
        // Pointer 40 logical px from the bar (physical 80): shown within a tick.
        host.set_cursor(Some((600.0 + 80.0, 720.0 + 72.0 + 40.0)));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(host.log(), [SHOWN_ABOVE]);
        // Far for 400 ms: hidden.
        host.set_cursor(Some((2500.0, 1800.0)));
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(host.log(), [SHOWN_ABOVE, "hide"]);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_48_cursor_on_another_monitor_hides_the_bar() {
        let (c, host) = controller();
        tokio::spawn(c.clone().run());
        host.set_cursor(Some((3500.0, 100.0))); // x beyond this monitor
        c.on_region(&valid(), true);
        assert!(c.is_shown());
        tokio::time::sleep(Duration::from_millis(5600)).await;
        assert!(!c.is_shown());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_45_bar_shows_five_seconds_after_the_region_comes_from_the_selector() {
        let (c, host) = controller();
        host.set_cursor(Some((2500.0, 1800.0)));
        tokio::spawn(c.clone().run());
        c.on_region(&valid(), true);
        assert_eq!(host.log(), [SHOWN_ABOVE]);
        tokio::time::sleep(Duration::from_millis(4900)).await;
        assert!(c.is_shown(), "still inside the 5 s window");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!c.is_shown());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_51_region_change_replaces_the_bar_and_auto_shows_only_from_selector() {
        let (c, host) = controller();
        host.set_cursor(Some((650.0, 700.0))); // right next to the first bar
        c.on_region(&valid(), true);
        assert_eq!(host.log(), [SHOWN_ABOVE]);

        // A pinned region (not from the selector): the bar follows at once.
        c.on_region(&state_of(1000, 1200, 800, 200), false);
        assert_eq!(host.log(), [SHOWN_ABOVE, "show:1050,1120,408x72"]);

        // Hidden bar + pinned switch: no auto-show (the pointer is far).
        c.dismiss();
        assert!(!c.is_shown());
        c.on_region(&state_of(1200, 1200, 800, 200), false);
        assert!(!c.is_shown());
        // A region from the selector shows it again.
        c.selected(&state_of(1200, 1200, 800, 200));
        assert!(c.is_shown());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_96_attention_shows_a_hidden_bar_for_5000_ms_and_respects_ac_001_49() {
        let (c, host) = controller();
        host.set_cursor(Some((2500.0, 1800.0))); // far away
        tokio::spawn(c.clone().run());
        c.on_region(&valid(), false);
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert!(!c.is_shown(), "far pointer: bar hidden");
        // Even a request longer than 5000 ms is capped.
        c.attention(60_000);
        assert!(c.is_shown());
        tokio::time::sleep(Duration::from_millis(4800)).await;
        assert!(c.is_shown(), "still inside the 5000 ms");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!c.is_shown(), "back to the pointer rules (AC-001-45)");

        // AC-001-49: frame hidden by the user -> no bar -> attention shows nothing.
        let (c, host) = controller();
        let mut st = valid();
        st.frame_visible = false;
        c.on_region(&st, false);
        c.attention(5000);
        assert!(!c.is_shown());
        assert!(
            host.log().iter().all(|l| !l.starts_with("show")),
            "show 0 times"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_96_attention_respects_ac_001_49_when_suppressed_or_selecting() {
        // Context popup open: attention neither shows the bar nor arms the 5 s timer.
        let (c, host) = controller();
        host.set_cursor(Some((2500.0, 1800.0)));
        c.on_region(&valid(), false);
        c.set_suppressed(true);
        c.attention(5000);
        assert!(!c.is_shown());
        c.set_suppressed(false);
        assert!(!c.is_shown(), "attention left no auto_until behind");
        assert!(host.log().iter().all(|l| !l.starts_with("show")));

        // Selecting a region: no bar, attention shows nothing.
        let (c, host) = controller();
        let mut st = valid();
        st.selecting = true;
        c.on_region(&st, false);
        c.attention(5000);
        assert!(!c.is_shown());
        assert!(host.log().iter().all(|l| !l.starts_with("show")));
    }

    /// AC-036-106: the badge phase does not move the bar; `attention` never places it again.
    #[tokio::test(start_paused = true)]
    async fn ac_036_106_attention_on_a_shown_bar_places_nothing_again() {
        let (c, host) = controller();
        host.set_cursor(Some((650.0, 740.0))); // on the bar
        c.on_region(&valid(), true);
        assert_eq!(host.log(), [SHOWN_ABOVE]);
        c.attention(5000);
        c.attention(5000);
        assert_eq!(host.log(), [SHOWN_ABOVE], "no extra show / placement");
    }

    #[test]
    fn ac_036_96_attention_state_overrides_dismiss_and_caps_at_auto_show() {
        let bar = bar_at((300.0, 300.0));
        let s = Visibility::default().dismissed().attention(0, 9999);
        let s = toolbar_visibility(s, &bar, Pointer::Away, 4999);
        assert!(s.visible);
        let s = toolbar_visibility(s, &bar, Pointer::Away, 5000);
        let s = toolbar_visibility(s, &bar, Pointer::Away, 5400);
        assert!(!s.visible);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_036_96_attention_after_dismiss_shows_the_bar_again_for_5000_ms() {
        let (c, host) = controller();
        host.set_cursor(Some((2500.0, 1800.0))); // far away
        tokio::spawn(c.clone().run());
        c.on_region(&valid(), false);
        c.dismiss();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!c.is_shown(), "dismissed");
        c.attention(5000);
        assert!(c.is_shown(), "attention overrides the dismissal");
        tokio::time::sleep(Duration::from_millis(4800)).await;
        assert!(c.is_shown(), "still inside the 5000 ms");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!c.is_shown(), "back to hidden after 5000 ms");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_001_57_dismiss_hides_now_and_it_returns_when_the_pointer_comes_back() {
        let (c, host) = controller();
        host.set_cursor(Some((650.0, 740.0))); // on the bar
        tokio::spawn(c.clone().run());
        c.on_region(&valid(), true);
        c.dismiss();
        assert_eq!(host.log(), [SHOWN_ABOVE, "hide"]);
        // Pointer rests on the (now hidden) bar: stays hidden.
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!c.is_shown());
        // Leaves, then comes back.
        host.set_cursor(Some((2500.0, 1800.0)));
        tokio::time::sleep(Duration::from_millis(300)).await;
        host.set_cursor(Some((650.0, 740.0)));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(c.is_shown());
    }

    /// Real `RegionController` feeding the bar through the sink (AC-001-45 / 51).
    #[tokio::test(start_paused = true)]
    async fn ac_001_51_confirm_auto_shows_the_bar_but_switching_to_a_pinned_region_does_not() {
        use crate::region::controller::{RegionController, WindowHost};

        struct Win;
        impl WindowHost for Win {
            fn monitors(&self) -> Vec<MonitorInfo> {
                vec![monitor()]
            }
            fn open_selectors(&self, _: &[MonitorInfo]) -> Result<(), String> {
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

        let (bar, host) = controller();
        host.set_cursor(Some((2500.0, 1800.0)));
        let dir = tempfile::TempDir::new().unwrap();
        let ctl = RegionController::open(
            dir.path().join("region.json"),
            Arc::new(Win),
            Arc::new(crate::region::FanoutSink(vec![bar.clone()])),
        );
        ctl.start().unwrap();
        assert!(!bar.is_shown(), "selecting: no bar");
        ctl.confirm("built-in", rect(300.0, 400.0, 560.0, 60.0))
            .unwrap();
        assert_eq!(host.log(), [SHOWN_ABOVE]);

        // Hide it, then switch to a pinned region: placed, but no auto-show.
        bar.dismiss();
        let pinned = state_of(1000, 1200, 800, 200).region.unwrap();
        ctl.apply(pinned).unwrap();
        assert!(!bar.is_shown());
        assert!(bar.is_active());
    }

    #[test]
    fn ac_001_58_bar_window_is_borderless_topmost_and_never_takes_focus() {
        let w = TOOLBAR_WINDOW;
        assert_eq!(w.label, "region-toolbar");
        assert_eq!(w.route, "toolbar");
        assert!(!w.focusable && !w.focused);
        assert!(w.always_on_top && w.skip_taskbar);
        assert!(!w.decorations && w.transparent && !w.shadow && !w.resizable);
        // It must stay clickable (unlike the frame).
        assert!(!w.ignore_cursor_events);
        // AC-038-13 / AC-001-62: a click does not activate the app either.
        assert_eq!(
            w.activation,
            super::super::non_activating::Activation::Never
        );
    }
}
