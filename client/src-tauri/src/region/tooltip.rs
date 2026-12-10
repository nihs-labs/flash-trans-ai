//! Self-drawn tooltip for windows that are never (or not yet) the key window
//! (SPEC-001 AC-001-75..98).
//!
//! macOS: WKWebView updates `:hover` and shows `title` tooltips only in the key
//! window, and the control bar / context button are non-activating windows that
//! never become key. So Rust follows the pointer itself (the 100 ms read of
//! `ToolbarController::tick`, Q21), the owner page looks for the `title` under it
//! and asks for a small click-through window `region-tooltip` that shows the same
//! text. Nothing here activates the app or takes the focus.
//!
//! Coordinates in the pure functions are logical px of one monitor.
//!
//! Lifecycle (SPEC-020 §6.1 pattern, kept local to the tooltip until the shared
//! `WindowReaper` exists): the window is created hidden and lazily,
//! shown through a "pending" state, and destroyed after
//! [`HIDDEN_DESTROY_AFTER`] hidden.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::geometry::{LogicalRect, MonitorInfo, PhysicalRegion};
use super::toolbar::{POLL_EVERY, ToolbarPlace, clamp_axis, intersects};

pub const TOOLTIP_LABEL: &str = "region-tooltip";
/// Pointer must rest this long on an element before its tooltip shows (Q20).
/// The timer itself lives in the owner page (`src/lib/tooltip/`).
pub const TOOLTIP_DELAY_MS: u64 = 500;
/// Gap between the owner window and the tooltip, and minimum gap to the screen edge.
pub const TOOLTIP_GAP: f64 = 4.0;
/// Widest tooltip (CSS px); longer text wraps by word.
pub const TOOLTIP_MAX_WIDTH: f64 = 280.0;
/// Safety net: the owner cache is read again after this long even without an event
/// (steady idle: one owner read per 5 s instead of every tick).
pub const OWNERS_MAX_AGE: Duration = Duration::from_secs(5);
/// A hidden tooltip window is destroyed after this long (SPEC-020 Q10).
pub const HIDDEN_DESTROY_AFTER: Duration = Duration::from_secs(30);
/// Waiting for the page to measure its text before showing anyway.
pub const READY_TIMEOUT: Duration = Duration::from_millis(1000);
/// Waiting for `Destroyed` of the previous window before creating a new one.
pub const RECREATE_WAIT: Duration = Duration::from_millis(500);
/// With nothing to follow, how often the window state is looked at again.
/// When the text is sent again if the page has not measured it yet.
const RESEND_AFTER: [Duration; 2] = [Duration::from_millis(250), Duration::from_millis(350)];
const IDLE_RECHECK: Duration = Duration::from_secs(1);

pub const EVENT_POINTER: &str = "tooltip://pointer";
pub const EVENT_LEAVE: &str = "tooltip://leave";
pub const EVENT_TEXT: &str = "tooltip://text";

/// Fixed error codes (never a message, never the tooltip text).
pub const CODE_CREATE_FAILED: &str = "tooltip_create_failed";
pub const CODE_READY_TIMEOUT: &str = "window_ready_timeout";
pub const CODE_RECREATE_TIMEOUT: &str = "window_recreate_timeout";

/// How the tooltip window is created (AC-001-80): click-through, never takes
/// the focus, never activates the app, not hidden from screenshots (Q24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooltipWindowSpec {
    pub label: &'static str,
    pub route: &'static str,
    pub title_key: &'static str,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub focusable: bool,
    pub focused: bool,
    pub resizable: bool,
    pub shadow: bool,
    pub ignore_cursor_events: bool,
    pub content_protected: bool,
}

// No `activation` field on purpose (AC-001-80): an NSWindow that got
// `_setPreventsActivation: YES` (`non_activating::apply`) is never freed by AppKit after
// destroy, so the reaper would leak one window per cycle. Do not add the flag back; not
// activating the app is covered by `focusable = false` + `ignore_cursor_events` (AC-001-81).
pub const TOOLTIP_WINDOW: TooltipWindowSpec = TooltipWindowSpec {
    label: TOOLTIP_LABEL,
    route: "tooltip",
    title_key: "window.tooltip",
    decorations: false,
    transparent: true,
    always_on_top: true,
    skip_taskbar: true,
    focusable: false,
    focused: false,
    resizable: false,
    shadow: false,
    ignore_cursor_events: true,
    content_protected: false,
};

/// Rectangle in CSS px inside the owner window (the element carrying the `title`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TipRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Fixed-code warning. Tests also record the code, so they do not depend on what a
/// `tracing` subscriber sees (call-site interest caching races between parallel tests).
fn warn_code(code: &'static str) {
    #[cfg(test)]
    tests::CODES.with(|c| c.borrow_mut().push(code));
    tracing::warn!(code, "tooltip");
}

/// Text for the tooltip page, with the sequence the page echoes in its measure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TooltipText {
    pub seq: u64,
    pub text: String,
}

/// A window whose buttons need a drawn tooltip right now: shown, in global
/// physical px (inner area), and whether it is the key window (then the native
/// tooltip works and nothing is drawn, AC-001-89).
#[derive(Debug, Clone, PartialEq)]
pub struct OwnerWindow {
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub key: bool,
}

/// Pointer in the owner window as CSS px (AC-001-78): `(cursor - inner) / scale`.
/// `None` when the pointer is outside the window. Inputs are global physical px.
pub fn pointer_to_local(
    cursor: (f64, f64),
    inner: (f64, f64),
    size: (f64, f64),
    scale: f64,
) -> Option<(f64, f64)> {
    if scale <= 0.0 {
        return None;
    }
    let (dx, dy) = (cursor.0 - inner.0, cursor.1 - inner.1);
    (dx >= 0.0 && dy >= 0.0 && dx < size.0 && dy < size.1).then(|| (dx / scale, dy / scale))
}

/// Where the tooltip goes (top-left), or `None` when nowhere fits (AC-001-83).
/// Above the owner window first (centred on the anchor, `TOOLTIP_GAP` away),
/// then below. A candidate must stay `TOOLTIP_GAP` inside the monitor (the
/// horizontal axis is clamped, not rejected) and touch neither the region nor
/// the owner window.
pub fn tooltip_placement(
    anchor: LogicalRect,
    size: (f64, f64),
    owner: LogicalRect,
    region: Option<LogicalRect>,
    monitor: LogicalRect,
) -> Option<(f64, f64)> {
    let (w, h) = size;
    let (left, top) = (monitor.x, monitor.y);
    let (right, bottom) = (monitor.x + monitor.width, monitor.y + monitor.height);
    let x = clamp_axis(
        anchor.x + anchor.width / 2.0 - w / 2.0,
        left + TOOLTIP_GAP,
        right - TOOLTIP_GAP - w,
    )?;
    [
        owner.y - TOOLTIP_GAP - h,
        owner.y + owner.height + TOOLTIP_GAP,
    ]
    .into_iter()
    .find(|&y| {
        let tip = LogicalRect {
            x,
            y,
            width: w,
            height: h,
        };
        y >= top + TOOLTIP_GAP
            && y + h <= bottom - TOOLTIP_GAP
            && !intersects(&tip, &owner)
            && !region.is_some_and(|r| intersects(&tip, &r))
    })
    .map(|y| (x, y))
}

/// Size guess used only when the page did not answer in [`READY_TIMEOUT`].
fn estimate_size(text: &str) -> (f64, f64) {
    let chars = text.chars().count() as f64;
    let width = (chars * 7.0 + 16.0).clamp(40.0, TOOLTIP_MAX_WIDTH);
    let lines = ((chars * 7.0 + 16.0) / TOOLTIP_MAX_WIDTH).ceil().max(1.0);
    (width, lines * 16.0 + 8.0)
}

pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Window / cursor operations the tooltip needs. Tauri implementation:
/// `tooltip_tauri.rs`. It must never activate the app, focus a window or show
/// the main window (AC-001-81): the trait has no operation for that.
pub trait TooltipHost: Send + Sync + 'static {
    /// Global pointer position in physical px.
    fn cursor(&self) -> Option<(f64, f64)>;
    fn monitors(&self) -> Vec<MonitorInfo>;
    /// Owner windows that are shown (key or not).
    fn owners(&self) -> Vec<OwnerWindow>;
    fn region(&self) -> Option<PhysicalRegion>;
    /// A valid region and no selection going on (AC-001-50, 94): otherwise the
    /// pointer is not read for the tooltip at all.
    fn region_active(&self) -> bool;
    /// Whether the tooltip window still exists (a `Destroyed` event may be lost).
    fn window_exists(&self) -> bool;
    /// Creates the window hidden ([`TOOLTIP_WINDOW`]), off the main thread.
    fn build_hidden(&self) -> HostFuture<'_, Result<(), String>>;
    fn send_pointer(&self, owner: &str, x: f64, y: f64);
    fn send_leave(&self, owner: &str);
    /// Text for the tooltip page; the page measures it and answers with `measured`.
    fn send_text(&self, seq: u64, text: &str);
    /// Sizes (first), moves and shows the window without taking the focus.
    fn place_and_show(&self, place: &ToolbarPlace);
    fn hide(&self);
    fn destroy(&self);
}

/// What the control bar tells the tooltip (and what it feeds it).
pub trait PointerListener: Send + Sync {
    /// One pointer read of the bar's 100 ms loop (AC-001-94 a).
    fn sample(&self, cursor: Option<(f64, f64)>);
    /// The bar window is being hidden (AC-001-87).
    fn owner_hidden(&self, label: &str);
    /// `region://changed` (AC-001-88).
    fn region_changed(&self);
    /// An owner window was shown, hidden, moved, resized or changed key state: the
    /// cached owner list is stale.
    fn owners_changed(&self) {}
}

struct Snap {
    owners: Arc<Vec<OwnerWindow>>,
    monitors: Vec<MonitorInfo>,
    region: Option<PhysicalRegion>,
}

#[derive(Debug, Clone, PartialEq)]
struct Desired {
    owner: String,
    text: String,
    anchor: TipRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hidden,
    /// Asked to show; waiting for the window / the page's measure.
    Pending,
    Shown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Win {
    Absent,
    Built,
    Destroying,
}

struct Inner {
    hover: Option<String>,
    last_local: Option<(f64, f64)>,
    desired: Option<Desired>,
    seq: u64,
    phase: Phase,
    win: Win,
    creating: bool,
    /// The tooltip page has mounted and can receive text.
    ready: bool,
    /// Creation failed: no new attempt until the pointer enters an owner again.
    blocked: bool,
    reap_scheduled: bool,
    reap_epoch: u64,
    /// Sequence of the last text the page measured (no fallback for it).
    measured_seq: u64,
    last_code: Option<&'static str>,
    /// Owner windows as the host last reported them; `None` = must be read again.
    /// Already without the key windows.
    owners: Option<(Arc<Vec<OwnerWindow>>, Instant)>,
    /// Bumped by every invalidation, so a read that raced with one is not stored.
    owners_gen: u64,
}

pub struct TooltipTracker {
    host: Arc<dyn TooltipHost>,
    /// Drawn tooltips are on (macOS only, AC-001-93).
    enabled: bool,
    handle: Handle,
    me: Weak<TooltipTracker>,
    inner: Mutex<Inner>,
    /// Serialises "decide + apply to the host" so a late measure can never show
    /// the window after a hide.
    apply_gate: Mutex<()>,
    destroyed: Notify,
    wake: Notify,
    /// Whether the bar's own loop is reading the pointer (then it feeds `sample`).
    toolbar_polling: Mutex<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl TooltipTracker {
    pub fn new(host: Arc<dyn TooltipHost>, enabled: bool, handle: Handle) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            host,
            enabled,
            handle,
            me: me.clone(),
            inner: Mutex::new(Inner {
                hover: None,
                last_local: None,
                desired: None,
                seq: 0,
                phase: Phase::Hidden,
                win: Win::Absent,
                creating: false,
                ready: false,
                blocked: false,
                reap_scheduled: false,
                reap_epoch: 0,
                measured_seq: 0,
                last_code: None,
                owners: None,
                owners_gen: 0,
            }),
            apply_gate: Mutex::new(()),
            destroyed: Notify::new(),
            wake: Notify::new(),
            toolbar_polling: Mutex::new(Arc::new(|| false)),
        })
    }

    /// Tells the tracker when the bar's loop already reads the pointer.
    pub fn set_toolbar_polling(&self, f: Arc<dyn Fn() -> bool + Send + Sync>) {
        *self
            .toolbar_polling
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = f;
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn gate(&self) -> MutexGuard<'_, ()> {
        self.apply_gate.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn toolbar_is_polling(&self) -> bool {
        let f = self
            .toolbar_polling
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        f()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Fixed code of the last failure (tests, diagnostics); never a message.
    pub fn last_code(&self) -> Option<&'static str> {
        self.lock().last_code
    }

    pub fn is_shown(&self) -> bool {
        self.lock().phase == Phase::Shown
    }

    /// Something asked for a tooltip and it is not on screen yet.
    pub fn is_pending(&self) -> bool {
        self.lock().phase == Phase::Pending
    }

    /// Wakes the loop when an owner window appeared (float shown, focus lost).
    pub fn wake(&self) {
        self.owners_changed();
        self.wake.notify_one();
    }

    /// The owner windows changed (shown / hidden / moved / resized / key state, window
    /// created, region changed): the next read asks the host again.
    pub fn owners_changed(&self) {
        let mut g = self.lock();
        g.owners = None;
        g.owners_gen += 1;
    }

    /// Owner windows from the cache; the host (main-thread getters on macOS) is asked
    /// only when the cache is stale. Never called with a lock held.
    fn cached_owners(&self) -> Arc<Vec<OwnerWindow>> {
        let gen_at_read = {
            let g = self.lock();
            if let Some((list, at)) = &g.owners
                && at.elapsed() < OWNERS_MAX_AGE
            {
                return Arc::clone(list);
            }
            g.owners_gen
        };
        let list: Arc<Vec<OwnerWindow>> =
            Arc::new(self.host.owners().into_iter().filter(|o| !o.key).collect());
        let mut g = self.lock();
        if g.owners_gen == gen_at_read {
            g.owners = Some((Arc::clone(&list), Instant::now()));
        }
        list
    }

    /// The owner windows that need a drawn tooltip right now (no key window). In steady
    /// idle this is one cheap region check and a cache hit: no host getter, no allocation.
    fn enabled_owners(&self) -> Arc<Vec<OwnerWindow>> {
        if !self.enabled || !self.host.region_active() {
            return Arc::new(Vec::new());
        }
        self.cached_owners()
    }

    /// Everything placement needs, read from the host **before** the apply gate is
    /// taken: these are main-thread getters on macOS, and the main thread calls
    /// `hide()` (window events), which waits for the gate.
    fn snapshot(&self) -> Snap {
        Snap {
            owners: self.enabled_owners(),
            monitors: self.host.monitors(),
            region: self.host.region(),
        }
    }

    /// One pointer sample (AC-001-94): finds the owner window under the pointer,
    /// tells its page where the pointer is and creates the tooltip window ahead.
    pub fn sample(&self, cursor: Option<(f64, f64)>) {
        if !self.enabled {
            return;
        }
        self.sample_with(&self.enabled_owners(), cursor);
    }

    fn sample_with(&self, owners: &[OwnerWindow], cursor: Option<(f64, f64)>) {
        let hit = cursor.and_then(|c| {
            owners.iter().find_map(|o| {
                pointer_to_local(
                    c,
                    (o.x as f64, o.y as f64),
                    (o.width as f64, o.height as f64),
                    o.scale_factor,
                )
                .map(|l| (o.label.clone(), l))
            })
        });
        let mut leave: Option<String> = None;
        let mut pointer: Option<(String, f64, f64)> = None;
        let mut entered = false;
        {
            let mut g = self.lock();
            match &hit {
                Some((label, (x, y))) => {
                    if g.hover.as_ref() != Some(label) {
                        leave = g.hover.take();
                        g.hover = Some(label.clone());
                        g.last_local = None;
                        g.blocked = false; // one new attempt per entry (AC-001-92)
                        entered = true;
                    }
                    if g.last_local != Some((*x, *y)) {
                        g.last_local = Some((*x, *y));
                        pointer = Some((label.clone(), *x, *y));
                    }
                }
                None => {
                    leave = g.hover.take();
                    g.last_local = None;
                }
            }
        }
        if let Some(l) = &leave {
            self.host.send_leave(l);
        }
        if let Some((label, x, y)) = pointer {
            self.host.send_pointer(&label, x, y);
        }
        if hit.is_none() {
            self.hide();
        }
        if entered {
            self.prepare();
        }
    }

    /// Creates the hidden window ahead of the delay (AC-001-91). No-op when it
    /// exists, is being created or the last attempt failed (AC-001-92).
    pub fn prepare(&self) {
        if !self.enabled {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        {
            let mut g = self.lock();
            if g.win == Win::Built || g.creating || g.blocked {
                return;
            }
            g.creating = true;
            g.ready = false;
        }
        self.handle.spawn(me.create());
    }

    async fn create(self: Arc<Self>) {
        // A window that is still being destroyed must be gone first (AC-020-43).
        let mut waits = 0;
        loop {
            let notified = self.destroyed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.lock().win != Win::Destroying {
                break;
            }
            if tokio::time::timeout(RECREATE_WAIT, notified).await.is_err() {
                warn_code(CODE_RECREATE_TIMEOUT);
                if !self.host.window_exists() {
                    self.on_destroyed(); // `Destroyed` was lost: the window is gone
                    continue;
                }
                waits += 1;
                if waits >= 2 {
                    self.create_failed();
                    return;
                }
            }
        }
        match self.host.build_hidden().await {
            Ok(()) => {
                let seq = {
                    let mut g = self.lock();
                    g.creating = false;
                    g.win = Win::Built;
                    g.desired.as_ref().map(|_| g.seq)
                };
                match seq {
                    Some(seq) => self.arm_ready_timeout(seq),
                    None => self.hidden_now(),
                }
            }
            Err(_) => self.create_failed(),
        }
    }

    fn create_failed(&self) {
        {
            let mut g = self.lock();
            g.creating = false;
            g.blocked = true;
            g.desired = None;
            g.phase = Phase::Hidden;
            g.seq += 1;
            g.last_code = Some(CODE_CREATE_FAILED);
        }
        warn_code(CODE_CREATE_FAILED);
    }

    /// The tooltip page asks for the text it must show (also once on mount).
    pub fn ready(&self) -> Option<TooltipText> {
        let mut g = self.lock();
        g.ready = true;
        match (&g.desired, g.phase) {
            (Some(d), Phase::Pending | Phase::Shown) => Some(TooltipText {
                seq: g.seq,
                text: d.text.clone(),
            }),
            _ => None,
        }
    }

    /// The owner page asks for a tooltip (`tooltip_show`, AC-001-75).
    pub fn show(&self, owner: &str, text: String, anchor: TipRect) {
        if !self.enabled || text.is_empty() {
            return;
        }
        // A request that arrives after the pointer left (async commands can overtake
        // each other) is dropped.
        if self.lock().hover.as_deref() != Some(owner) {
            return;
        }
        // The native tooltip serves a key window (AC-001-89 b).
        if !self
            .enabled_owners()
            .iter()
            .any(|o| o.label == owner && !o.key)
        {
            return;
        }
        let desired = Desired {
            owner: owner.to_string(),
            text: text.clone(),
            anchor,
        };
        let _gate = self.gate();
        let (seq, send, need_window) = {
            let mut g = self.lock();
            // The pointer may have left between the first check and the gate.
            if g.blocked || g.hover.as_deref() != Some(owner) {
                return;
            }
            if g.desired.as_ref() == Some(&desired) && g.phase != Phase::Hidden {
                return;
            }
            g.desired = Some(desired);
            g.seq += 1;
            if g.phase == Phase::Hidden {
                g.phase = Phase::Pending;
            }
            g.reap_scheduled = false; // shown again before the deadline: no destroy
            g.reap_epoch += 1;
            (g.seq, g.win == Win::Built && g.ready, g.win != Win::Built)
        };
        if send {
            self.host.send_text(seq, &text);
            self.arm_resend(seq);
        }
        if need_window {
            self.prepare();
        }
        self.arm_ready_timeout(seq);
    }

    /// A text event that reaches a hidden page can be lost (the page of a hidden window
    /// is throttled): while nobody measured the text, send it again twice.
    fn arm_resend(&self, seq: u64) {
        let Some(me) = self.me.upgrade() else { return };
        self.handle.spawn(async move {
            for wait in RESEND_AFTER {
                tokio::time::sleep(wait).await;
                if !me.resend(seq) {
                    return;
                }
            }
        });
    }

    /// `false` when there is nothing left to send again.
    fn resend(&self, seq: u64) -> bool {
        let text = {
            let g = self.lock();
            if g.seq != seq || g.measured_seq == seq || g.phase == Phase::Hidden {
                return false;
            }
            if g.win != Win::Built || !g.ready {
                return true;
            }
            g.desired.as_ref().map(|d| d.text.clone())
        };
        match text {
            Some(t) => {
                self.host.send_text(seq, &t);
                true
            }
            None => false,
        }
    }

    fn arm_ready_timeout(&self, seq: u64) {
        let Some(me) = self.me.upgrade() else { return };
        self.handle.spawn(async move {
            tokio::time::sleep(READY_TIMEOUT).await;
            me.ready_timeout(seq);
        });
    }

    fn ready_timeout(&self, seq: u64) {
        let snap = self.snapshot(); // before the gate
        let _gate = self.gate();
        let desired = {
            let g = self.lock();
            // Pending, or a text change while shown: the page never answered.
            if g.seq != seq
                || g.measured_seq == seq
                || g.phase == Phase::Hidden
                || g.win != Win::Built
            {
                return;
            }
            g.desired.clone()
        };
        let Some(d) = desired else { return };
        {
            self.lock().last_code = Some(CODE_READY_TIMEOUT);
        }
        warn_code(CODE_READY_TIMEOUT);
        let size = estimate_size(&d.text);
        self.finish(&d, size, &snap);
    }

    /// The page measured its text (`tooltip_measured`): places and shows the window.
    pub fn measured(&self, seq: u64, width: f64, height: f64) {
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return;
        }
        let snap = self.snapshot(); // before the gate
        let _gate = self.gate();
        let desired = {
            let mut g = self.lock();
            if g.seq != seq || g.phase == Phase::Hidden {
                return;
            }
            g.measured_seq = seq;
            g.desired.clone()
        };
        let Some(d) = desired else { return };
        self.finish(&d, (width.ceil(), height.ceil()), &snap);
    }

    /// Placement + show; the caller holds the apply gate.
    fn finish(&self, d: &Desired, size: (f64, f64), snap: &Snap) {
        let place = snap
            .owners
            .iter()
            .find(|o| o.label == d.owner)
            .and_then(|o| Self::place_for(o, d, size, snap));
        match place {
            Some(p) => {
                self.host.place_and_show(&p);
                let mut g = self.lock();
                if g.desired.as_ref() == Some(d) || g.phase != Phase::Hidden {
                    g.phase = Phase::Shown;
                }
            }
            None => self.hide_inner(),
        }
    }

    fn place_for(
        o: &OwnerWindow,
        d: &Desired,
        size: (f64, f64),
        snap: &Snap,
    ) -> Option<ToolbarPlace> {
        let monitors = &snap.monitors;
        let (cx, cy) = (
            o.x as f64 + o.width as f64 / 2.0,
            o.y as f64 + o.height as f64 / 2.0,
        );
        let m = monitors.iter().find(|m| {
            cx >= m.x as f64
                && cy >= m.y as f64
                && cx < (m.x as f64 + m.width as f64)
                && cy < (m.y as f64 + m.height as f64)
        })?;
        let s = m.scale_factor;
        let to_local = |x: f64, y: f64, w: f64, h: f64| LogicalRect {
            x: (x - m.x as f64) / s,
            y: (y - m.y as f64) / s,
            width: w / s,
            height: h / s,
        };
        let owner = to_local(o.x as f64, o.y as f64, o.width as f64, o.height as f64);
        let monitor = LogicalRect {
            x: 0.0,
            y: 0.0,
            width: m.width as f64 / s,
            height: m.height as f64 / s,
        };
        let anchor = LogicalRect {
            x: owner.x + d.anchor.x,
            y: owner.y + d.anchor.y,
            width: d.anchor.width,
            height: d.anchor.height,
        };
        // The region is converted with its own monitor's scale; on another monitor than
        // the owner's it cannot touch a tooltip that stays on the owner's monitor.
        let region = snap.region.as_ref().and_then(|r| {
            let rm = monitors.iter().find(|x| x.id == r.monitor_id).unwrap_or(m);
            (rm.id == m.id).then(|| LogicalRect {
                x: (r.x as f64 - rm.x as f64) / rm.scale_factor,
                y: (r.y as f64 - rm.y as f64) / rm.scale_factor,
                width: r.width as f64 / rm.scale_factor,
                height: r.height as f64 / rm.scale_factor,
            })
        });
        let (x, y) = tooltip_placement(anchor, size, owner, region, monitor)?;
        Some(ToolbarPlace {
            x: m.x + (x * s).round() as i32,
            y: m.y + (y * s).round() as i32,
            width: (size.0 * s).round() as u32,
            height: (size.1 * s).round() as u32,
            scale_factor: s,
        })
    }

    /// Hides the tooltip and cancels a pending request (AC-001-85..88).
    pub fn hide(&self) {
        let _gate = self.gate();
        self.hide_inner();
    }

    /// `tooltip_hide` of an owner page: only hides a tooltip that page asked for
    /// (a late hide of another owner must not take it).
    pub fn hide_for(&self, owner: &str) {
        let _gate = self.gate();
        let mine = self
            .lock()
            .desired
            .as_ref()
            .is_some_and(|d| d.owner == owner);
        if mine {
            self.hide_inner();
        }
    }

    /// [`Self::hide`] with the apply gate already held.
    fn hide_inner(&self) {
        let was_shown = {
            let mut g = self.lock();
            let was_shown = g.phase == Phase::Shown;
            if g.phase != Phase::Hidden || g.desired.is_some() {
                g.phase = Phase::Hidden;
                g.desired = None;
                g.seq += 1; // a late measure is stale
            }
            was_shown
        };
        if was_shown {
            self.host.hide();
        }
        self.hidden_now();
    }

    /// The tooltip goes away for a reason the page does not know (owner moved,
    /// region changed, owner became key): the page is told to start over, and the
    /// next sample re-sends the pointer so the tooltip can come back at the new
    /// position after the delay (AC-001-88).
    /// `only`: just the tooltip asked for by that owner; `None`: any.
    fn hide_and_rearm(&self, only: Option<&str>) {
        let rearm = {
            let mut g = self.lock();
            let visible = g.phase != Phase::Hidden
                && only.is_none_or(|l| g.desired.as_ref().is_some_and(|d| d.owner == l));
            if !visible && only.is_some() {
                return;
            }
            if visible {
                g.last_local = None;
            }
            visible.then(|| g.hover.clone()).flatten()
        };
        match only {
            Some(label) => self.hide_for(label),
            None => self.hide(),
        }
        if let Some(owner) = rearm {
            self.host.send_leave(&owner);
        }
    }

    /// An owner window was hidden or destroyed (AC-001-87): same call, no wait
    /// for the next pointer sample.
    pub fn owner_hidden_now(&self, label: &str) {
        self.owners_changed();
        let (mine, was_hover) = {
            let mut g = self.lock();
            let was_hover = g.hover.as_deref() == Some(label);
            if was_hover {
                g.hover = None;
                g.last_local = None;
            }
            (
                g.desired.as_ref().is_some_and(|d| d.owner == label),
                was_hover,
            )
        };
        if was_hover {
            self.host.send_leave(label); // the page drops its `data-hover`
        }
        if mine {
            self.hide();
        }
    }

    /// The owner window moved or was resized (AC-001-88).
    pub fn owner_moved(&self, label: &str) {
        self.owners_changed();
        self.hide_and_rearm(Some(label));
    }

    /// `region://changed` (AC-001-88).
    pub fn region_changed(&self) {
        self.owners_changed();
        self.hide_and_rearm(None);
    }

    /// The window became / stopped being the key window (AC-001-89).
    pub fn focus_changed(&self, label: &str, focused: bool) {
        self.owners_changed();
        if focused {
            // The page must also drop its `data-hover` (it gets no more events).
            let hover = {
                let mut g = self.lock();
                if g.hover.as_deref() == Some(label) {
                    g.last_local = None;
                    g.hover.take()
                } else {
                    None
                }
            };
            self.hide_for(label);
            if let Some(o) = hover {
                self.host.send_leave(&o);
            }
        } else {
            self.wake();
        }
    }

    /// Schedules the destroy of the hidden window (AC-001-92). Idempotent: a
    /// second call while one is scheduled does not move the deadline.
    fn hidden_now(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let epoch = {
            let mut g = self.lock();
            if g.win != Win::Built || g.reap_scheduled || g.phase != Phase::Hidden || g.creating {
                return;
            }
            g.reap_scheduled = true;
            g.reap_epoch += 1;
            g.reap_epoch
        };
        self.handle.spawn(async move {
            tokio::time::sleep(HIDDEN_DESTROY_AFTER).await;
            me.reap(epoch);
        });
    }

    fn reap(&self, epoch: u64) {
        let _gate = self.gate();
        {
            let mut g = self.lock();
            if g.reap_epoch != epoch
                || !g.reap_scheduled
                || g.phase != Phase::Hidden
                || g.win != Win::Built
            {
                return;
            }
            g.reap_scheduled = false;
            g.win = Win::Destroying;
            g.ready = false;
        }
        self.host.destroy();
    }

    /// `WindowEvent::Destroyed` of the tooltip window.
    pub fn on_destroyed(&self) {
        {
            let mut g = self.lock();
            g.win = Win::Absent;
            g.ready = false;
            g.reap_scheduled = false;
            // A request that is only waiting for a window survives; one that was
            // on screen is gone with its window.
            if g.phase == Phase::Shown {
                g.phase = Phase::Hidden;
                g.desired = None;
                g.seq += 1;
            }
        }
        self.destroyed.notify_waiters();
    }

    /// Reads the pointer on its own while the bar's loop does not and an owner
    /// window needs a tooltip (AC-001-94 b); reads nothing otherwise (c), also not
    /// while a region is being selected or is not valid (AC-001-50).
    pub async fn run(self: Arc<Self>) {
        if !self.enabled {
            return;
        }
        loop {
            let has_owner = !self.toolbar_is_polling() && !self.enabled_owners().is_empty();
            if !has_owner {
                // Nothing to read: the bar's loop feeds `sample`, or no owner. An owner
                // that went away while a tooltip was up takes it with it.
                let stale = {
                    let g = self.lock();
                    g.phase != Phase::Hidden || g.hover.is_some()
                };
                if stale && !self.toolbar_is_polling() {
                    self.sample_with(&[], None);
                }
                let _ = tokio::time::timeout(IDLE_RECHECK, self.wake.notified()).await;
                continue;
            }
            tokio::time::sleep(POLL_EVERY).await;
            if self.toolbar_is_polling() {
                continue;
            }
            // Read after the sleep: from the cache, so no getter unless an
            // event invalidated it.
            let owners = self.enabled_owners();
            if !owners.is_empty() {
                self.sample_with(&owners, self.host.cursor());
            }
        }
    }
}

impl PointerListener for TooltipTracker {
    fn sample(&self, cursor: Option<(f64, f64)>) {
        TooltipTracker::sample(self, cursor);
    }

    fn owner_hidden(&self, label: &str) {
        self.owner_hidden_now(label);
    }

    fn region_changed(&self) {
        TooltipTracker::region_changed(self);
    }

    fn owners_changed(&self) {
        TooltipTracker::owners_changed(self);
    }
}

#[cfg(test)]
mod tests;
