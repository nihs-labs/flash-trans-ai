//! Tests of the self-drawn tooltip (SPEC-001 AC-001-75..98).
//! Cursor source, clock and windows are fakes; the real windows are checked by hand
//! (`client/tests/manual/SPEC-001-region-selector.md`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::region::controller::{RegionState, RegionStatus};
use crate::region::toolbar::{ToolbarController, ToolbarHost};

thread_local! {
    /// Codes passed to `warn_code` on this thread (the tests run on one thread each).
    pub(super) static CODES: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

type Log = Arc<Mutex<Vec<String>>>;

struct FakeHost {
    log: Log,
    cursor: Mutex<Option<(f64, f64)>>,
    reads: AtomicUsize,
    owners: Mutex<Vec<OwnerWindow>>,
    region: Mutex<Option<PhysicalRegion>>,
    /// While set, `build_hidden` waits for it (a creation that is still going on).
    gate: Mutex<Option<Arc<Notify>>>,
    fail_build: AtomicBool,
    builds: AtomicUsize,
    region_active: AtomicBool,
    exists: AtomicBool,
    /// Called by every `owners()` (a main-thread getter on macOS).
    on_owners: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// The tracker fed by this host: window events reach it through `set_owners`.
    tracker: Mutex<Weak<TooltipTracker>>,
    /// Calls of `owners()` (main-thread getters on macOS).
    owner_reads: AtomicUsize,
    monitors: Mutex<Vec<MonitorInfo>>,
}

impl FakeHost {
    fn new(log: Log) -> Arc<Self> {
        Arc::new(Self {
            log,
            cursor: Mutex::new(None),
            reads: AtomicUsize::new(0),
            owners: Mutex::new(vec![bar_owner()]),
            region: Mutex::new(Some(region())),
            gate: Mutex::new(None),
            fail_build: AtomicBool::new(false),
            builds: AtomicUsize::new(0),
            region_active: AtomicBool::new(true),
            exists: AtomicBool::new(false),
            on_owners: Mutex::new(None),
            tracker: Mutex::new(Weak::new()),
            owner_reads: AtomicUsize::new(0),
            monitors: Mutex::new(vec![monitor()]),
        })
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn count(&self, prefix: &str) -> usize {
        self.log().iter().filter(|l| l.starts_with(prefix)).count()
    }
    /// Changes the windows and tells the tracker like the window events do.
    fn set_owners(&self, o: Vec<OwnerWindow>) {
        self.set_owners_silently(o);
        if let Some(t) = self.tracker.lock().unwrap().upgrade() {
            t.owners_changed();
        }
    }
    /// Changes the windows without any event (a lost event).
    fn set_owners_silently(&self, o: Vec<OwnerWindow>) {
        *self.owners.lock().unwrap() = o;
    }
    fn owner_reads(&self) -> usize {
        self.owner_reads.load(Ordering::SeqCst)
    }
    fn set_cursor(&self, c: Option<(f64, f64)>) {
        *self.cursor.lock().unwrap() = c;
    }
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl TooltipHost for FakeHost {
    fn cursor(&self) -> Option<(f64, f64)> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        *self.cursor.lock().unwrap()
    }
    fn monitors(&self) -> Vec<MonitorInfo> {
        self.monitors.lock().unwrap().clone()
    }
    fn owners(&self) -> Vec<OwnerWindow> {
        self.owner_reads.fetch_add(1, Ordering::SeqCst);
        let cb = self.on_owners.lock().unwrap().clone();
        if let Some(cb) = cb {
            cb();
        }
        self.owners.lock().unwrap().clone()
    }
    fn region_active(&self) -> bool {
        self.region_active.load(Ordering::SeqCst)
    }
    fn window_exists(&self) -> bool {
        self.exists.load(Ordering::SeqCst)
    }
    fn region(&self) -> Option<PhysicalRegion> {
        self.region.lock().unwrap().clone()
    }
    fn build_hidden(&self) -> HostFuture<'_, Result<(), String>> {
        Box::pin(async move {
            self.log.lock().unwrap().push("build_hidden".into());
            self.builds.fetch_add(1, Ordering::SeqCst);
            self.exists.store(true, Ordering::SeqCst);
            let gate = self.gate.lock().unwrap().clone();
            if let Some(g) = gate {
                g.notified().await;
            }
            if self.fail_build.load(Ordering::SeqCst) {
                Err("boom".into())
            } else {
                Ok(())
            }
        })
    }
    fn send_pointer(&self, owner: &str, x: f64, y: f64) {
        self.log
            .lock()
            .unwrap()
            .push(format!("pointer:{owner}:{x}:{y}"));
    }
    fn send_leave(&self, owner: &str) {
        self.log.lock().unwrap().push(format!("leave:{owner}"));
    }
    fn send_text(&self, seq: u64, text: &str) {
        self.log.lock().unwrap().push(format!("text:{seq}:{text}"));
    }
    fn place_and_show(&self, p: &ToolbarPlace) {
        self.log
            .lock()
            .unwrap()
            .push(format!("show:{},{},{}x{}", p.x, p.y, p.width, p.height));
    }
    fn hide(&self) {
        self.log.lock().unwrap().push("hide:region-tooltip".into());
    }
    fn destroy(&self) {
        self.log
            .lock()
            .unwrap()
            .push("destroy:region-tooltip".into());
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

/// Region logical (300, 400) 560×60 on the 2× monitor.
fn region() -> PhysicalRegion {
    PhysicalRegion {
        x: 600,
        y: 800,
        width: 1120,
        height: 120,
        monitor_id: "built-in".into(),
        monitor_name: "Màn hình chính".into(),
        scale_factor: 2.0,
    }
}

/// The control bar: logical (325, 360) 204×36 → physical (650, 720) 408×72.
fn bar_owner() -> OwnerWindow {
    OwnerWindow {
        label: "region-toolbar".into(),
        x: 650,
        y: 720,
        width: 408,
        height: 72,
        scale_factor: 2.0,
        key: false,
    }
}

/// The floating window under the region, logical (300, 480) 400×200.
fn float_owner(key: bool) -> OwnerWindow {
    OwnerWindow {
        label: "result-float".into(),
        x: 600,
        y: 960,
        width: 800,
        height: 400,
        scale_factor: 2.0,
        key,
    }
}

/// Global physical position of a point `(x, y)` CSS px inside the bar.
fn on_bar(x: f64, y: f64) -> (f64, f64) {
    (650.0 + x * 2.0, 720.0 + y * 2.0)
}

fn anchor() -> TipRect {
    // The ▶ button: 28×28 at (6, 4).
    TipRect {
        x: 6.0,
        y: 4.0,
        width: 28.0,
        height: 28.0,
    }
}

const PLAY: &str = "Bắt đầu dịch (⌘⇧T)";

fn tracker(enabled: bool) -> (Arc<FakeHost>, Arc<TooltipTracker>) {
    let host = FakeHost::new(Arc::new(Mutex::new(Vec::new())));
    let t = TooltipTracker::new(host.clone(), enabled, Handle::current());
    *host.tracker.lock().unwrap() = Arc::downgrade(&t);
    (host, t)
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

/// The page answers a request: pulls the text on mount, then measures it.
fn page_answers(t: &TooltipTracker, w: f64, h: f64) {
    let got = t.ready().expect("a text is waiting");
    t.measured(got.seq, w, h);
}

/// Pointer on the ▶ button, tooltip asked for, window built, page measured.
async fn show_play(host: &FakeHost, t: &Arc<TooltipTracker>) {
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    settle().await;
    t.show("region-toolbar", PLAY.into(), anchor());
    settle().await;
    page_answers(t, 120.0, 24.0);
}

// ---------------------------------------------------------------- pure functions

#[test]
fn ac_001_78_pointer_to_local_converts_per_monitor_scale() {
    // (cursor, inner position, size, scale, expected)
    type Pt = (f64, f64);
    let cases: [(Pt, Pt, Pt, f64, Option<Pt>); 8] = [
        (
            (120.0, 80.0),
            (100.0, 60.0),
            (300.0, 100.0),
            1.0,
            Some((20.0, 20.0)),
        ),
        (
            (130.0, 90.0),
            (100.0, 60.0),
            (300.0, 100.0),
            1.5,
            Some((20.0, 20.0)),
        ),
        (
            (140.0, 100.0),
            (100.0, 60.0),
            (300.0, 100.0),
            2.0,
            Some((20.0, 20.0)),
        ),
        // Secondary monitors with a negative origin.
        (
            (-1900.0, 20.0),
            (-1920.0, 0.0),
            (400.0, 80.0),
            1.0,
            Some((20.0, 20.0)),
        ),
        (
            (20.0, -1060.0),
            (0.0, -1080.0),
            (400.0, 80.0),
            1.0,
            Some((20.0, 20.0)),
        ),
        // A 2× window next to a 1× monitor: the window's own scale rules.
        (
            (4.0, 40.0),
            (0.0, 0.0),
            (408.0, 72.0),
            2.0,
            Some((2.0, 20.0)),
        ),
        // Outside the window: "left".
        ((99.0, 80.0), (100.0, 60.0), (300.0, 100.0), 1.0, None),
        ((400.0, 80.0), (100.0, 60.0), (300.0, 100.0), 1.0, None),
    ];
    for (cursor, inner, size, scale, want) in cases {
        let got = pointer_to_local(cursor, inner, size, scale);
        match (got, want) {
            (Some(g), Some(w)) => {
                assert!(
                    (g.0 - w.0).abs() <= 0.5 && (g.1 - w.1).abs() <= 0.5,
                    "{cursor:?}"
                );
            }
            (None, None) => {}
            other => panic!("{cursor:?}: {other:?}"),
        }
    }
    assert_eq!(
        pointer_to_local((1.0, 1.0), (0.0, 0.0), (10.0, 10.0), 0.0),
        None
    );
}

#[test]
fn ac_001_80_tooltip_window_never_takes_focus_nor_clicks() {
    let w = TOOLTIP_WINDOW;
    assert_eq!(w.label, "region-tooltip");
    assert_eq!(w.route, "tooltip");
    assert!(!w.focusable && !w.focused);
    // AC-001-80: the spec struct has no `activation` field; listing every
    // field without `..` fails to compile if one is added back.
    let TooltipWindowSpec {
        label: _,
        route: _,
        title_key: _,
        decorations: _,
        transparent: _,
        always_on_top: _,
        skip_taskbar: _,
        focusable: _,
        focused: _,
        resizable: _,
        shadow: _,
        ignore_cursor_events: _,
        content_protected: _,
    } = w;
    assert!(w.ignore_cursor_events, "clicks go to the window below");
    assert!(w.always_on_top && w.skip_taskbar);
    assert!(!w.decorations && w.transparent && !w.resizable && !w.shadow);
    // Q24: not hidden from screenshots (the placement keeps it off the region).
    assert!(!w.content_protected);
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
    LogicalRect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn ac_001_83_placement_table() {
    let screen = rect(0.0, 0.0, 1512.0, 982.0);
    let size = (120.0, 24.0);
    let bar = |x: f64, y: f64| rect(x, y, 204.0, 36.0);
    let btn = |b: LogicalRect| rect(b.x + 6.0, b.y + 4.0, 28.0, 28.0);

    // 1. Bar above the region, middle of the screen: tooltip above the bar, 4 px away.
    let b = bar(325.0, 360.0);
    let region = rect(300.0, 400.0, 560.0, 60.0);
    let got = tooltip_placement(btn(b), size, b, Some(region), screen).unwrap();
    assert_eq!(got, (345.0 - 60.0, 360.0 - 4.0 - 24.0));

    // 2. Bar against the top edge: no room above → below the bar.
    let b = bar(300.0, 4.0);
    let region = rect(300.0, 120.0, 560.0, 60.0);
    let got = tooltip_placement(btn(b), size, b, Some(region), screen).unwrap();
    assert_eq!(got.1, 4.0 + 36.0 + 4.0);

    // 3. Bar below the region (AC-001-43): above is the region → below the bar.
    let b = bar(300.0, 700.0);
    let region = rect(300.0, 100.0, 560.0, 596.0);
    let got = tooltip_placement(btn(b), size, b, Some(region), screen).unwrap();
    assert_eq!(got.1, 700.0 + 36.0 + 4.0);

    // 4. Bar left of the region, 5. right of the region: still above / below the bar.
    for bx in [96.0, 864.0] {
        let b = bar(bx, 400.0);
        let region = rect(300.0, 400.0, 560.0, 60.0);
        let got = tooltip_placement(btn(b), size, b, Some(region), screen).unwrap();
        assert_eq!(got.1, 400.0 - 4.0 - 24.0);
    }

    // 6. Button at the left / right screen edge: clamped inside by 4 px, not dropped.
    let b = bar(4.0, 300.0);
    let got = tooltip_placement(btn(b), size, b, None, screen).unwrap();
    assert_eq!(got.0, 4.0);
    let b = bar(1512.0 - 4.0 - 204.0, 300.0);
    let b_btn = rect(b.x + 176.0, b.y + 4.0, 28.0, 28.0);
    let got = tooltip_placement(b_btn, size, b, None, screen).unwrap();
    assert_eq!(got.0, 1512.0 - 4.0 - 120.0);

    // 7. Floating window under the region.
    let f = rect(300.0, 480.0, 400.0, 200.0);
    let copy = rect(f.x + 300.0, f.y + 8.0, 28.0, 28.0);
    let region = rect(300.0, 400.0, 560.0, 40.0);
    let got = tooltip_placement(copy, size, f, Some(region), screen).unwrap();
    assert_eq!(
        got.1,
        480.0 - 4.0 - 24.0,
        "above the float window, below the region"
    );

    // 8. Negative origin (secondary monitor) and a 2× screen.
    let left = rect(-1920.0, 0.0, 1920.0, 1080.0);
    let b = bar(-1900.0, 500.0);
    let got = tooltip_placement(btn(b), size, b, None, left).unwrap();
    assert!(got.0 >= -1920.0 + 4.0);
    let hi = rect(0.0, -1080.0, 1512.0, 982.0);
    let b = bar(300.0, -700.0);
    assert!(tooltip_placement(btn(b), size, b, None, hi).is_some());

    // 9. Nothing fits (above is the region, below is off screen): no tooltip.
    let tiny = rect(0.0, 0.0, 300.0, 100.0);
    let b = bar(50.0, 30.0);
    let region = rect(0.0, 0.0, 300.0, 24.0);
    assert_eq!(
        tooltip_placement(btn(b), (120.0, 40.0), b, Some(region), tiny),
        None
    );
}

/// Small deterministic generator (the 200 cases are the same on every run).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / ((1u64 << 31) as f64)
    }
    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo + self.next() * (hi - lo)
    }
}

#[test]
fn ac_001_84_placement_never_covers_region_or_owner_and_stays_on_one_screen() {
    // Two screens side by side: 1× at the origin, 2× to its left (negative origin).
    let screens = [
        rect(0.0, 0.0, 1920.0, 1080.0),
        rect(-1512.0, 0.0, 1512.0, 982.0),
    ];
    let mut rng = Lcg(20261202);
    let mut placed = 0;
    for _ in 0..200 {
        let screen = screens[(rng.next() * 2.0) as usize % 2];
        let w = rng.between(40.0, 280.0);
        let h = rng.between(20.0, 60.0);
        let owner = rect(
            rng.between(screen.x, screen.x + screen.width - 204.0),
            rng.between(screen.y, screen.y + screen.height - 36.0),
            204.0,
            36.0,
        );
        let region = rect(
            rng.between(screen.x, screen.x + screen.width - 100.0),
            rng.between(screen.y, screen.y + screen.height - 60.0),
            rng.between(50.0, 600.0),
            rng.between(30.0, 400.0),
        );
        let anchor = rect(owner.x + rng.between(0.0, 176.0), owner.y + 4.0, 28.0, 28.0);
        let Some((x, y)) = tooltip_placement(anchor, (w, h), owner, Some(region), screen) else {
            continue;
        };
        placed += 1;
        let tip = rect(x, y, w, h);
        assert!(
            !intersects(&tip, &region),
            "covers the region: {tip:?} {region:?}"
        );
        assert!(
            !intersects(&tip, &owner),
            "covers the owner: {tip:?} {owner:?}"
        );
        let inside = |s: &LogicalRect| {
            tip.x >= s.x
                && tip.y >= s.y
                && tip.x + w <= s.x + s.width
                && tip.y + h <= s.y + s.height
        };
        assert!(inside(&screen), "left its screen: {tip:?}");
        assert_eq!(
            screens.iter().filter(|s| inside(s)).count(),
            1,
            "exactly one screen"
        );
    }
    assert!(
        placed > 100,
        "the cases must be mostly placeable, got {placed}"
    );
}

// ---------------------------------------------------------------- show / hide

#[tokio::test(start_paused = true)]
async fn ac_001_75_text_and_place_come_from_the_page_and_the_window_shows_once() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    let log = host.log();
    // Window created ahead (hidden), shown exactly once, above the bar.
    assert_eq!(host.count("build_hidden"), 1);
    assert_eq!(host.count("show:"), 1);
    // Bar logical (325,360); button centre x = 325 + 6 + 14 = 345; tooltip 120×24 at
    // (285, 332) logical → physical (570, 664), 240×48.
    assert!(log.contains(&"show:570,664,240x48".to_string()), "{log:?}");
    assert!(t.is_shown());
    // A second identical request changes nothing.
    t.show("region-toolbar", PLAY.into(), anchor());
    settle().await;
    assert_eq!(host.count("show:"), 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_85_pointer_leaving_the_owner_hides_the_tooltip_and_cancels_a_pending_one() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    assert!(t.is_shown());
    // The pointer is outside every owner window: one sample later it is gone.
    host.set_cursor(Some((2500.0, 1800.0)));
    t.sample(host.cursor());
    assert!(!t.is_shown());
    assert_eq!(host.count("hide:"), 1);
    assert_eq!(
        host.count("leave:region-toolbar"),
        1,
        "exactly one leave event"
    );

    // A request still waiting for the page is dropped too: the late measure shows nothing.
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    t.show("region-toolbar", PLAY.into(), anchor());
    let pending = t.ready().unwrap();
    host.set_cursor(None);
    t.sample(None);
    t.measured(pending.seq, 120.0, 24.0);
    assert_eq!(host.count("show:"), 1, "no new show after the pointer left");
    assert!(!t.is_pending());
}

#[tokio::test(start_paused = true)]
async fn ac_001_88_region_change_or_owner_move_hides_and_it_can_come_back() {
    for reason in ["region", "moved"] {
        let (host, t) = tracker(true);
        show_play(&host, &t).await;
        assert!(t.is_shown());
        if reason == "region" {
            t.region_changed();
        } else {
            t.owner_moved("region-toolbar");
        }
        assert!(!t.is_shown(), "{reason}");
        assert_eq!(host.count("hide:"), 1);
        // The page starts over (leave) and the next sample re-sends the pointer.
        assert_eq!(host.count("leave:region-toolbar"), 1, "{reason}");
        let before = host.count("pointer:");
        t.sample(host.cursor());
        assert_eq!(host.count("pointer:"), before + 1, "{reason}");
        // And it shows again at the owner's new position.
        t.show("region-toolbar", PLAY.into(), anchor());
        page_answers(&t, 120.0, 24.0);
        assert_eq!(host.count("show:"), 2, "{reason}");
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_89_float_window_that_is_key_gets_no_drawn_tooltip() {
    let (host, t) = tracker(true);
    host.set_owners(vec![float_owner(false)]);
    // (a) not key: pointer events and a tooltip.
    host.set_cursor(Some((700.0, 1000.0)));
    t.sample(host.cursor());
    settle().await;
    assert_eq!(host.count("pointer:result-float"), 1);
    let copy = TipRect {
        x: 300.0,
        y: 8.0,
        width: 28.0,
        height: 28.0,
    };
    t.show(
        "result-float",
        "Chế độ chỉ đọc chữ — dùng Chép gốc".into(),
        copy,
    );
    settle().await;
    page_answers(&t, 200.0, 24.0);
    assert!(t.is_shown());
    // (b) the user clicks the window: it becomes key → hidden at once ...
    host.set_owners(vec![float_owner(true)]);
    t.focus_changed("result-float", true);
    assert!(!t.is_shown());
    // The page is told to drop its `data-hover`.
    assert_eq!(host.count("leave:result-float"), 1);
    // ... and while it is key nothing is sent and `show` is refused.
    let pointers = host.count("pointer:");
    t.sample(host.cursor());
    assert_eq!(host.count("pointer:"), pointers);
    t.show("result-float", "x".into(), copy);
    assert!(!t.is_pending());
    // Back to not-key: (a) again.
    host.set_owners(vec![float_owner(false)]);
    t.focus_changed("result-float", false);
    t.sample(Some((702.0, 1002.0)));
    assert_eq!(host.count("pointer:result-float"), pointers + 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_93_drawn_tooltip_is_off_where_the_native_one_works() {
    let (host, t) = tracker(false);
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(Some(on_bar(20.0, 18.0)));
    t.show("region-toolbar", PLAY.into(), anchor());
    tokio::spawn(t.clone().run());
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(host.count("build_hidden"), 0);
    assert_eq!(host.count("show:"), 0);
    assert_eq!(host.count("pointer:"), 0);
    assert_eq!(host.reads(), 0, "no pointer read on behalf of the tooltip");
    assert!(!t.enabled());
    // The platform flag: macOS only.
    assert_eq!(
        crate::region::tooltip_tauri::DRAWN_TOOLTIP_ENABLED,
        cfg!(target_os = "macos")
    );
}

// ---------------------------------------------------------------- lifecycle

#[tokio::test(start_paused = true)]
async fn ac_001_90_no_window_is_built_without_an_owner() {
    let (host, t) = tracker(true);
    host.set_owners(vec![]);
    tokio::spawn(t.clone().run());
    for _ in 0..600 {
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
    }
    assert_eq!(host.builds.load(Ordering::SeqCst), 0);
    assert_eq!(host.reads(), 0);
}

#[tokio::test(start_paused = true)]
async fn ac_001_91_window_is_built_hidden_once_and_shown_only_after_the_page_measured() {
    let (host, t) = tracker(true);
    let gate = Arc::new(Notify::new());
    *host.gate.lock().unwrap() = Some(gate.clone());
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    // First sample inside an owner: one creation, not blocking the caller.
    t.sample(host.cursor());
    t.sample(Some(on_bar(22.0, 18.0)));
    settle().await;
    assert_eq!(
        host.builds.load(Ordering::SeqCst),
        1,
        "exactly one build_hidden"
    );
    t.show("region-toolbar", PLAY.into(), anchor());
    settle().await;
    assert_eq!(host.count("show:"), 0, "still being created");
    gate.notify_one();
    settle().await;
    assert_eq!(
        host.count("show:"),
        0,
        "built, but the page has not measured yet"
    );
    page_answers(&t, 120.0, 24.0);
    assert_eq!(host.count("show:"), 1);
    assert_eq!(host.builds.load(Ordering::SeqCst), 1);

    // The page never answers: shown anyway after READY_TIMEOUT.
    let (host, t) = tracker(true);
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    settle().await;
    t.show("region-toolbar", PLAY.into(), anchor());
    tokio::time::sleep(READY_TIMEOUT - Duration::from_millis(1)).await;
    assert_eq!(host.count("show:"), 0);
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(host.count("show:"), 1);
    assert_eq!(t.last_code(), Some(CODE_READY_TIMEOUT));

    // The pointer leaves before the window is built: it stays hidden, 0 show.
    let (host, t) = tracker(true);
    let gate = Arc::new(Notify::new());
    *host.gate.lock().unwrap() = Some(gate.clone());
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    t.show("region-toolbar", PLAY.into(), anchor());
    host.set_cursor(None);
    t.sample(None);
    gate.notify_one();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(host.count("show:"), 0);
}

#[tokio::test(start_paused = true)]
async fn ac_001_92_hidden_window_is_destroyed_after_30_seconds_exactly_once() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    t.hide();
    // Calling hide again later does not move the deadline.
    tokio::time::sleep(Duration::from_secs(10)).await;
    t.hide();
    tokio::time::sleep(Duration::from_secs(19)).await;
    assert_eq!(host.count("destroy:"), 0);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(host.count("destroy:"), 1);
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(host.count("destroy:"), 1, "once");

    // Shown again before the deadline: 0 destroy; the deadline counts from the last hide.
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    t.hide();
    tokio::time::sleep(Duration::from_secs(25)).await;
    t.show("region-toolbar", PLAY.into(), anchor());
    page_answers(&t, 120.0, 24.0);
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(
        host.count("destroy:"),
        0,
        "visible windows are never destroyed"
    );
    t.hide();
    tokio::time::sleep(Duration::from_secs(29)).await;
    assert_eq!(host.count("destroy:"), 0);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(host.count("destroy:"), 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_92_request_during_destroy_waits_for_destroyed_then_recreates() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    t.hide();
    tokio::time::sleep(HIDDEN_DESTROY_AFTER + Duration::from_millis(10)).await;
    assert_eq!(host.count("destroy:"), 1);
    // `Destroyed` has not arrived: a new request must not build or show yet.
    t.show("region-toolbar", PLAY.into(), anchor());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(host.builds.load(Ordering::SeqCst), 1, "waits for Destroyed");
    t.on_destroyed();
    settle().await;
    assert_eq!(
        host.builds.load(Ordering::SeqCst),
        2,
        "recreated after Destroyed"
    );
}

#[tokio::test(start_paused = true)]
async fn ac_001_92_failed_creation_is_coded_and_retried_once_per_entry() {
    let (host, t) = tracker(true);
    host.fail_build.store(true, Ordering::SeqCst);
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    settle().await;
    assert_eq!(t.last_code(), Some("tooltip_create_failed"));
    assert_eq!(host.builds.load(Ordering::SeqCst), 1);
    // Not retried continuously: more samples inside the same owner, more requests.
    for i in 0..20 {
        t.sample(Some(on_bar(20.0 + i as f64, 18.0)));
        t.show("region-toolbar", PLAY.into(), anchor());
        settle().await;
    }
    assert_eq!(host.builds.load(Ordering::SeqCst), 1);
    assert_eq!(host.count("show:"), 0);
    // The pointer leaves and enters again: exactly one more attempt, no panic.
    t.sample(None);
    t.sample(Some(on_bar(20.0, 18.0)));
    settle().await;
    assert_eq!(host.builds.load(Ordering::SeqCst), 2);
    // This time it works.
    host.fail_build.store(false, Ordering::SeqCst);
    t.sample(None);
    t.sample(Some(on_bar(20.0, 18.0)));
    settle().await;
    t.show("region-toolbar", PLAY.into(), anchor());
    settle().await;
    page_answers(&t, 120.0, 24.0);
    assert_eq!(host.count("show:"), 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_81_ten_show_hide_cycles_through_both_paths_never_activate_or_focus() {
    // The host trait has no way to focus, activate or show the main window; the Tauri
    // implementation must not call any of them (source scan of the non-comment code).
    let src = include_str!("../tooltip_tauri.rs");
    let code: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for banned in [
        "set_focus",
        "make_key_without_activating",
        "show_main",
        "set_activation_policy",
        "set_dock_visibility",
        "activate_self",
    ] {
        assert!(!code.contains(banned), "tooltip_tauri.rs calls {banned}");
    }
    assert!(
        !code.contains("non_activating"),
        "AC-001-80: tooltip never gets the prevent-activation flag"
    );

    let (host, t) = tracker(true);
    // Path 1: the window exists. Path 2: it was destroyed by the reaper and is rebuilt.
    for round in 0..2 {
        for _ in 0..10 {
            show_play(&host, &t).await;
            t.hide();
        }
        if round == 0 {
            tokio::time::sleep(HIDDEN_DESTROY_AFTER + Duration::from_millis(10)).await;
            assert_eq!(host.count("destroy:"), 1);
            t.on_destroyed();
        }
    }
    let log = host.log();
    for l in &log {
        assert!(
            l == "build_hidden"
                || l.starts_with("pointer:")
                || l.starts_with("leave:")
                || l.starts_with("text:")
                || l.starts_with("show:")
                || l.starts_with("hide:")
                || l.starts_with("destroy:"),
            "unexpected host call {l}"
        );
    }
    assert_eq!(host.builds.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------- pointer source

#[tokio::test(start_paused = true)]
async fn ac_001_94_pointer_is_read_ten_times_a_second_only_while_it_is_needed() {
    // (b) the bar is hidden (frame hidden), the float window is shown and not key.
    let (host, t) = tracker(true);
    host.set_owners(vec![float_owner(false)]);
    host.set_cursor(Some((700.0, 1000.0)));
    tokio::spawn(t.clone().run());
    tokio::time::sleep(Duration::from_millis(1500)).await; // the loop notices the owner
    let from = host.reads();
    for _ in 0..100 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    let n = host.reads() - from;
    assert!((9 * 10..=11 * 10).contains(&n), "10 s → {n} reads");
    // Only one `pointer` per change of position, and every one goes to the owner.
    assert_eq!(host.count("pointer:result-float"), 1);
    assert_eq!(host.count("pointer:region-toolbar"), 0);
    // Pointer leaves: exactly one leave event.
    host.set_cursor(Some((2800.0, 1900.0)));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(host.count("leave:result-float"), 1);

    // (c) float hidden or key: no read for the tooltip.
    for owners in [vec![], vec![float_owner(true)]] {
        let (host, t) = tracker(true);
        host.set_owners(owners);
        tokio::spawn(t.clone().run());
        for _ in 0..100 {
            tokio::time::advance(Duration::from_millis(100)).await;
            tokio::task::yield_now().await;
        }
        assert_eq!(host.reads(), 0);
    }

    // (a) the bar's own loop is reading: the tooltip adds no read of its own.
    let (host, t) = tracker(true);
    t.set_toolbar_polling(Arc::new(|| true));
    tokio::spawn(t.clone().run());
    for _ in 0..100 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    assert_eq!(host.reads(), 0);
}

/// Bar host for the controller tests: reads and window calls go to the shared log.
struct BarHost {
    log: Log,
    reads: AtomicUsize,
    cursor: Mutex<Option<(f64, f64)>>,
}

impl ToolbarHost for BarHost {
    fn monitors(&self) -> Vec<MonitorInfo> {
        vec![monitor()]
    }
    fn cursor(&self) -> Option<(f64, f64)> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        *self.cursor.lock().unwrap()
    }
    fn show(&self, _: &ToolbarPlace) {
        self.log.lock().unwrap().push("show:region-toolbar".into());
    }
    fn hide(&self) {
        self.log.lock().unwrap().push("hide:region-toolbar".into());
    }
}

fn valid() -> RegionState {
    RegionState {
        region: Some(region()),
        status: RegionStatus::Valid,
        frame_visible: true,
        selecting: false,
    }
}

fn bar_with_tooltip() -> (
    Arc<ToolbarController>,
    Arc<BarHost>,
    Arc<FakeHost>,
    Arc<TooltipTracker>,
) {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let bar_host = Arc::new(BarHost {
        log: log.clone(),
        reads: AtomicUsize::new(0),
        cursor: Mutex::new(Some(on_bar(20.0, 18.0))),
    });
    let bar = Arc::new(ToolbarController::new(bar_host.clone()));
    let host = FakeHost::new(log);
    let t = TooltipTracker::new(host.clone(), true, Handle::current());
    bar.set_tooltip(t.clone());
    let b2 = bar.clone();
    t.set_toolbar_polling(Arc::new(move || b2.is_active()));
    (bar, bar_host, host, t)
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_the_bar_loop_feeds_the_tooltip_with_the_same_ten_reads_a_second() {
    let (bar, bar_host, host, t) = bar_with_tooltip();
    tokio::spawn(bar.clone().run());
    tokio::spawn(t.clone().run());
    bar.on_region(&valid(), true);
    for _ in 0..100 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    let n = bar_host.reads.load(Ordering::SeqCst);
    assert!((90..=110).contains(&n), "bar reads = {n}");
    assert_eq!(
        host.reads(),
        0,
        "the tooltip never reads on its own while the bar does"
    );
    // ... yet it followed the pointer: one `pointer` event (position never changed).
    assert_eq!(host.count("pointer:region-toolbar"), 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_87_tooltip_goes_in_the_same_call_that_hides_the_bar() {
    // (name, action that hides the bar)
    type Case = (&'static str, fn(&ToolbarController));
    let cases: [Case; 7] = [
        ("dismiss", |b| b.dismiss()),
        ("selecting", |b| {
            b.on_region(
                &RegionState {
                    selecting: true,
                    ..valid()
                },
                false,
            )
        }),
        ("frame hidden", |b| {
            b.on_region(
                &RegionState {
                    frame_visible: false,
                    ..valid()
                },
                false,
            )
        }),
        ("no region", |b| {
            b.on_region(
                &RegionState {
                    region: None,
                    status: RegionStatus::None,
                    ..valid()
                },
                false,
            )
        }),
        ("invalid", |b| {
            b.on_region(
                &RegionState {
                    status: RegionStatus::Invalid,
                    ..valid()
                },
                false,
            )
        }),
        ("popup open", |b| b.set_suppressed(true)),
        ("pointer far", |_| {}),
    ];
    for (name, hide_bar) in cases {
        let (bar, bar_host, host, t) = bar_with_tooltip();
        bar.on_region(&valid(), true);
        host.set_cursor(Some(on_bar(20.0, 18.0)));
        t.sample(host.cursor());
        settle().await;
        t.show("region-toolbar", PLAY.into(), anchor());
        settle().await;
        page_answers(&t, 120.0, 24.0);
        assert!(t.is_shown(), "{name}");
        if name == "pointer far" {
            // The bar hides itself 400 ms after the pointer went beyond 96 px.
            let log = bar_host.log.clone();
            tokio::spawn(bar.clone().run());
            *bar_host.cursor.lock().unwrap() = Some((2800.0, 1900.0));
            tokio::time::sleep(Duration::from_millis(6000)).await;
            let log = log.lock().unwrap().clone();
            assert!(
                log.contains(&"hide:region-toolbar".to_string()),
                "{name}: {log:?}"
            );
        } else {
            hide_bar(&bar);
        }
        let log = host.log();
        let tip = log.iter().position(|l| l == "hide:region-tooltip");
        let bar_hide = log.iter().position(|l| l == "hide:region-toolbar");
        assert!(tip.is_some(), "{name}: tooltip not hidden: {log:?}");
        assert!(
            tip <= bar_hide,
            "{name}: tooltip must go before the bar: {log:?}"
        );
        assert!(!t.is_shown(), "{name}");
    }
}

// ---------------------------------------------------------------- privacy

/// Collects what `tracing` writes (the tooltip must never log its text).
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for Captured {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
    type Writer = Captured;
    fn make_writer(&'a self) -> Captured {
        self.clone()
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_98_only_the_title_text_goes_to_the_tooltip_page() {
    const DECOY: &str = "MỒI-BÍ-MẬT-9f3a";
    let logs = Captured::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(logs.clone())
            .with_max_level(tracing::Level::TRACE)
            .finish(),
    );
    // The fixed codes are checked through the tracker's own record (`CODES`): a `tracing`
    // subscriber can miss events when parallel tests race on call-site interest caching.
    CODES.with(|c| c.borrow_mut().clear());
    let text = format!("{PLAY} {DECOY}");
    // Success path, the page never answering (timeout code), a lost creation, and a
    // creation that fails: every logging path runs with the decoy as the text.
    let (host, t) = tracker(true);
    t.sample(Some(on_bar(20.0, 18.0)));
    settle().await;
    t.show("region-toolbar", text.clone(), anchor());
    tokio::time::sleep(READY_TIMEOUT + Duration::from_millis(10)).await;
    assert_eq!(t.last_code(), Some(CODE_READY_TIMEOUT));
    t.hide();
    let (host2, t2) = tracker(true);
    host2.fail_build.store(true, Ordering::SeqCst);
    t2.sample(Some(on_bar(20.0, 18.0)));
    t2.show("region-toolbar", text.clone(), anchor());
    settle().await;
    assert_eq!(t2.last_code(), Some(CODE_CREATE_FAILED));
    // The text reaches the page only through `send_text` and the log of the host has it nowhere else.
    for l in host.log().iter().chain(host2.log().iter()) {
        assert!(
            !l.contains(DECOY) || l.starts_with("text:"),
            "decoy outside send_text: {l}"
        );
    }
    let written = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(
        !written.contains(DECOY),
        "tooltip text was logged: {written}"
    );
    let codes = CODES.with(|c| c.borrow().clone());
    assert!(
        codes.contains(&CODE_READY_TIMEOUT) && codes.contains(&CODE_CREATE_FAILED),
        "{codes:?}"
    );
    // Whatever the subscriber did see carries codes only, never text.
    assert!(!written.contains("MỒI"));
    // Events the subscriber did see (it can miss some, see above) are the fixed codes.
    if !written.is_empty() {
        assert!(
            written.contains(CODE_READY_TIMEOUT) || written.contains(CODE_CREATE_FAILED),
            "{written}"
        );
    }
    // The window title is a fixed key, present in the three languages (SPEC-030).
    assert_eq!(TOOLTIP_WINDOW.title_key, "window.tooltip");
    assert_eq!(
        crate::window_titles::title_key(TOOLTIP_LABEL),
        Some("window.tooltip")
    );
    for lang in [
        crate::i18n::UiLang::Vi,
        crate::i18n::UiLang::En,
        crate::i18n::UiLang::Ja,
    ] {
        let title = crate::i18n::tr(lang, "window.tooltip", &[]);
        assert!(title.starts_with("FlashTransAI"), "{title}");
    }
}

// ---------------------------------------------------------------- regression tests

#[tokio::test(start_paused = true)]
async fn ac_001_88_measure_never_reads_the_host_while_holding_the_gate() {
    // `owners()` is a main-thread getter on macOS; the main thread calls `hide()`
    // (window events), which waits for the gate. Reading the host with the gate held
    // would deadlock: `owners()` here calls `hide()` from another thread and waits.
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    t.hide();
    t.show("region-toolbar", PLAY.into(), anchor());
    let got = t.ready().unwrap();
    let t2 = t.clone();
    let done = Arc::new(AtomicBool::new(false));
    let d2 = done.clone();
    *host.on_owners.lock().unwrap() = Some(Arc::new(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        let t3 = t2.clone();
        std::thread::spawn(move || {
            t3.hide();
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "hide() blocked: the gate is held while the host is read"
        );
        d2.store(true, Ordering::SeqCst);
    }));
    t.owners_changed(); // the cache is stale: the host is read in `measured`
    t.measured(got.seq, 120.0, 24.0);
    assert!(done.load(Ordering::SeqCst), "the host was read");
    // Same for the timeout path.
    *host.on_owners.lock().unwrap() = None;
    t.show("region-toolbar", "B".into(), anchor());
    done.store(false, Ordering::SeqCst);
    let t2 = t.clone();
    let d2 = done.clone();
    *host.on_owners.lock().unwrap() = Some(Arc::new(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        let t3 = t2.clone();
        std::thread::spawn(move || {
            t3.hide();
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        d2.store(true, Ordering::SeqCst);
    }));
    let seq = t.lock().seq;
    t.owners_changed();
    t.ready_timeout(seq);
    assert!(done.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn ac_001_87_float_hidden_or_closed_takes_its_tooltip_and_the_loop_notices() {
    for via in ["hook", "loop"] {
        let (host, t) = tracker(true);
        host.set_owners(vec![float_owner(false)]);
        let copy = TipRect {
            x: 300.0,
            y: 8.0,
            width: 28.0,
            height: 28.0,
        };
        t.sample(Some((700.0, 1000.0)));
        settle().await;
        t.show("result-float", "Chép bản dịch".into(), copy);
        page_answers(&t, 100.0, 24.0);
        assert!(t.is_shown(), "{via}");
        if via == "hook" {
            // FloatController::hide / close.
            t.owner_hidden_now("result-float");
        } else {
            // Nobody told the tracker: the loop sees that no owner is left.
            host.set_cursor(Some((700.0, 1000.0)));
            tokio::spawn(t.clone().run());
            tokio::time::sleep(Duration::from_millis(250)).await;
            host.set_owners_silently(vec![]);
            // Without an event the change is seen once the cache is OWNERS_MAX_AGE old.
            tokio::time::sleep(OWNERS_MAX_AGE + IDLE_RECHECK + Duration::from_millis(500)).await;
        }
        assert!(!t.is_shown(), "{via}: stuck tooltip");
        assert_eq!(host.count("hide:"), 1, "{via}");
        assert_eq!(host.count("leave:result-float"), 1, "{via}");
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_87_hiding_another_owner_leaves_the_tooltip_alone() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    t.owner_hidden_now("result-float");
    assert!(t.is_shown());
    t.owner_hidden_now("region-toolbar");
    assert!(!t.is_shown());
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_no_pointer_read_while_selecting_or_without_a_valid_region() {
    // (c) with the float shown and not key, but a selection going on.
    let (host, t) = tracker(true);
    host.set_owners(vec![float_owner(false)]);
    host.region_active.store(false, Ordering::SeqCst);
    tokio::spawn(t.clone().run());
    for _ in 0..100 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    assert_eq!(host.reads(), 0, "selecting: 0 reads");
    t.show(
        "result-float",
        "x".into(),
        TipRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
    );
    assert!(!t.is_pending(), "no tooltip while selecting");
    // The selection ends: reading resumes within the idle re-check.
    host.region_active.store(true, Ordering::SeqCst);
    host.set_cursor(Some((700.0, 1000.0)));
    for _ in 0..30 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    assert!(host.reads() > 0);
}

#[tokio::test(start_paused = true)]
async fn ac_001_79_text_change_while_shown_falls_back_after_the_timeout() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    assert_eq!(host.count("show:"), 1);
    // New text, the page never measures it: shown again with an estimate.
    t.show("region-toolbar", "Tạm dừng (⌘⇧T)".into(), anchor());
    tokio::time::sleep(READY_TIMEOUT + Duration::from_millis(10)).await;
    assert_eq!(host.count("show:"), 2);
    assert_eq!(t.last_code(), Some(CODE_READY_TIMEOUT));
    // A measured text gets no fallback on top.
    let before = host.count("show:");
    t.show("region-toolbar", "Chép chữ gốc".into(), anchor());
    page_answers(&t, 90.0, 24.0);
    tokio::time::sleep(READY_TIMEOUT * 2).await;
    assert_eq!(host.count("show:"), before + 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_92_lost_destroyed_event_does_not_block_recreation() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    t.hide();
    tokio::time::sleep(HIDDEN_DESTROY_AFTER + Duration::from_millis(10)).await;
    assert_eq!(host.count("destroy:"), 1);
    host.exists.store(false, Ordering::SeqCst); // gone, but `Destroyed` never came
    t.show("region-toolbar", PLAY.into(), anchor());
    tokio::time::sleep(RECREATE_WAIT + Duration::from_millis(100)).await;
    assert_eq!(host.builds.load(Ordering::SeqCst), 2, "rebuilt");
}

/// Records the calls the bar makes to its tooltip, in order with the bar's own.
struct Recorder(Log);
impl PointerListener for Recorder {
    fn sample(&self, _: Option<(f64, f64)>) {}
    fn owner_hidden(&self, label: &str) {
        self.0.lock().unwrap().push(format!("owner_hidden:{label}"));
    }
    fn region_changed(&self) {}
    fn owners_changed(&self) {
        self.0.lock().unwrap().push("owners_changed".into());
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_87_every_bar_hide_path_notifies_the_tooltip_right_before_the_hide() {
    type Case = (&'static str, fn(&ToolbarController));
    let cases: [Case; 7] = [
        ("dismiss", |b| b.dismiss()),
        ("selecting", |b| {
            b.on_region(
                &RegionState {
                    selecting: true,
                    ..valid()
                },
                false,
            )
        }),
        ("frame hidden", |b| {
            b.on_region(
                &RegionState {
                    frame_visible: false,
                    ..valid()
                },
                false,
            )
        }),
        ("no region", |b| {
            b.on_region(
                &RegionState {
                    region: None,
                    status: RegionStatus::None,
                    ..valid()
                },
                false,
            )
        }),
        ("invalid", |b| {
            b.on_region(
                &RegionState {
                    status: RegionStatus::Invalid,
                    ..valid()
                },
                false,
            )
        }),
        ("popup open", |b| b.set_suppressed(true)),
        ("pointer far", |_| {}),
    ];
    for (name, hide_bar) in cases {
        let log: Log = Arc::new(Mutex::new(Vec::new()));
        let bar_host = Arc::new(BarHost {
            log: log.clone(),
            reads: AtomicUsize::new(0),
            cursor: Mutex::new(Some((2800.0, 1900.0))),
        });
        let bar = Arc::new(ToolbarController::new(bar_host.clone()));
        bar.set_tooltip(Arc::new(Recorder(log.clone())));
        bar.on_region(&valid(), true);
        if name == "pointer far" {
            tokio::spawn(bar.clone().run());
            tokio::time::sleep(Duration::from_millis(6000)).await;
        } else {
            hide_bar(&bar);
        }
        let l = log.lock().unwrap().clone();
        let at = l
            .iter()
            .position(|x| x == "hide:region-toolbar")
            .unwrap_or_else(|| panic!("{name}: the bar was not hidden: {l:?}"));
        assert!(
            at > 0 && l[at - 1] == "owner_hidden:region-toolbar",
            "{name}: {l:?}"
        );
    }
}

fn button_owner(key: bool) -> OwnerWindow {
    OwnerWindow {
        label: "region-context-button".into(),
        x: 1200,
        y: 700,
        width: 96,
        height: 96,
        scale_factor: 2.0,
        key,
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_only_the_context_button_shown_follows_the_float_rule() {
    // (d) bar hidden, only the button shown and not key: 10 reads a second and the
    // pointer goes to the button; 0 reads when no owner is enabled.
    let (host, t) = tracker(true);
    host.set_owners(vec![button_owner(false)]);
    host.set_cursor(Some((1220.0, 720.0)));
    tokio::spawn(t.clone().run());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let from = host.reads();
    for _ in 0..100 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    let n = host.reads() - from;
    assert!((90..=110).contains(&n), "10 s -> {n} reads");
    assert_eq!(host.count("pointer:region-context-button"), 1);
    for owners in [vec![], vec![button_owner(true)]] {
        let (host, t) = tracker(true);
        host.set_owners(owners);
        tokio::spawn(t.clone().run());
        for _ in 0..100 {
            tokio::time::advance(Duration::from_millis(100)).await;
            tokio::task::yield_now().await;
        }
        assert_eq!(host.reads(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_75_entering_from_outside_with_one_sample_shows_after_the_delay() {
    // pointer warped onto a button from outside; the tooltip window did not exist
    // (destroyed after 30 s idle), so it is built while the 500 ms delay runs. One single
    // sample is all the tracker ever gets.
    for page_first in [true, false] {
        let (host, t) = tracker(true);
        let gate = Arc::new(Notify::new());
        *host.gate.lock().unwrap() = Some(gate.clone());
        t.sample(Some(on_bar(20.0, 18.0))); // the one and only sample
        settle().await;
        assert_eq!(host.builds.load(Ordering::SeqCst), 1, "built at entry");
        // The window takes 300 ms to build; the owner page asks at 500 ms.
        tokio::time::sleep(Duration::from_millis(300)).await;
        gate.notify_one();
        settle().await;
        if page_first {
            assert!(t.ready().is_none()); // tooltip page mounted before the request
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        t.show("region-toolbar", PLAY.into(), anchor());
        settle().await;
        if !page_first {
            tokio::time::sleep(Duration::from_millis(250)).await; // page loads late, then pulls
        }
        page_answers(&t, 120.0, 24.0);
        assert_eq!(host.count("show:"), 1, "page_first = {page_first}");
        assert!(t.is_shown());
    }
}

#[tokio::test(start_paused = true)]
async fn ac_001_75_text_lost_on_the_way_to_a_hidden_page_is_sent_again() {
    let (host, t) = tracker(true);
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    settle().await;
    t.ready(); // the tooltip page mounted
    t.show("region-toolbar", PLAY.into(), anchor());
    settle().await;
    assert_eq!(host.count("text:"), 1);
    // The page never answers (event lost): sent again at 250 ms and 600 ms, no more.
    tokio::time::sleep(Duration::from_millis(260)).await;
    assert_eq!(host.count("text:"), 2);
    tokio::time::sleep(Duration::from_millis(360)).await;
    assert_eq!(host.count("text:"), 3);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(host.count("text:"), 3);
    // Once measured nothing is sent again.
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(host.count("text:") <= 1);
}

#[test]
fn ac_001_80_tooltip_build_and_show_never_apply_activation_flag() {
    // The Tauri host is the only place that could call `non_activating::apply`; scan its
    // non-comment code (covers build_hidden, place_and_show and the lazy re-create path,
    // which reuses build_hidden), and the spec file the host builds from.
    for src in [
        include_str!("../tooltip_tauri.rs"),
        include_str!("../tooltip.rs"),
    ] {
        let code: String = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!code.contains("non_activating"), "AC-001-80");
        assert!(!code.contains("Activation::"), "AC-001-80");
        assert!(!code.contains("prevent_activation"), "AC-001-80");
        assert!(!code.contains("_setPreventsActivation"), "AC-001-80");
    }
}

// ---------------------------------------------------------------- regression tests

#[tokio::test(start_paused = true)]
async fn ac_001_94_idle_ticks_read_no_owner_getters_after_the_cache_is_filled() {
    let (host, t) = tracker(true);
    host.set_cursor(Some((2500.0, 1800.0))); // far from every window
    t.sample(host.cursor());
    assert_eq!(host.owner_reads(), 1, "the first read fills the cache");
    for _ in 0..100 {
        t.sample(host.cursor());
    }
    assert_eq!(
        host.owner_reads(),
        1,
        "idle ticks must not read the windows"
    );

    // The loop does the same: 4 s of ticks (under OWNERS_MAX_AGE) read nothing.
    tokio::spawn(t.clone().run());
    for _ in 0..40 {
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
    }
    assert_eq!(host.owner_reads(), 1, "loop ticks read no getter either");
    assert!(
        host.reads() >= 35,
        "the pointer is still read 10 times a second"
    );
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_owner_cache_refreshes_on_each_window_event_and_as_a_safety_net() {
    let (host, t) = tracker(true);
    host.set_cursor(Some((2500.0, 1800.0)));
    t.sample(host.cursor());
    let mut expect = 1;
    type Event = Box<dyn Fn(&TooltipTracker)>;
    let events: Vec<(&str, Event)> = vec![
        ("moved", Box::new(|t| t.owner_moved("region-toolbar"))),
        ("hidden", Box::new(|t| t.owner_hidden_now("region-toolbar"))),
        ("focus", Box::new(|t| t.focus_changed("result-float", true))),
        (
            "unfocus",
            Box::new(|t| t.focus_changed("result-float", false)),
        ),
        ("region", Box::new(|t| t.region_changed())),
        ("shown", Box::new(|t| t.owners_changed())),
        ("wake", Box::new(|t| t.wake())),
    ];
    for (name, ev) in events {
        ev(&t);
        t.sample(host.cursor());
        t.sample(host.cursor());
        expect += 1;
        assert_eq!(host.owner_reads(), expect, "{name}: one read, then cached");
    }
    // A change with no event is picked up once the entry is OWNERS_MAX_AGE old.
    host.set_owners_silently(vec![]);
    t.sample(host.cursor());
    assert_eq!(host.owner_reads(), expect);
    tokio::time::advance(OWNERS_MAX_AGE + Duration::from_millis(1)).await;
    t.sample(host.cursor());
    assert_eq!(host.owner_reads(), expect + 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_owner_read_that_raced_with_an_event_is_not_cached() {
    let (host, t) = tracker(true);
    let t2 = t.clone();
    // The event arrives while the host is being read.
    *host.on_owners.lock().unwrap() = Some(Arc::new(move || t2.owners_changed()));
    t.sample(None);
    *host.on_owners.lock().unwrap() = None;
    t.sample(None);
    assert_eq!(host.owner_reads(), 2, "the stale read was dropped");
    t.sample(None);
    assert_eq!(host.owner_reads(), 2);
}

#[tokio::test(start_paused = true)]
async fn ac_001_75_show_is_refused_unless_the_pointer_is_in_the_asking_owner() {
    let (host, t) = tracker(true);
    host.set_owners(vec![bar_owner(), float_owner(false)]);
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    settle().await;
    // A request of the float while the pointer is in the bar is late: dropped.
    t.show("result-float", "x".into(), anchor());
    assert!(!t.is_pending() && !t.is_shown());
    // The pointer left every window: a late request of the bar is dropped too.
    host.set_cursor(Some((2500.0, 1800.0)));
    t.sample(host.cursor());
    t.show("region-toolbar", PLAY.into(), anchor());
    assert!(!t.is_pending() && !t.is_shown());
    assert_eq!(host.count("show:"), 0);
}

#[tokio::test(start_paused = true)]
async fn ac_001_85_hide_of_another_owner_does_not_take_the_tooltip() {
    let (host, t) = tracker(true);
    show_play(&host, &t).await;
    assert!(t.is_shown());
    t.hide_for("result-float"); // a late hide of a page that asked for nothing
    assert!(t.is_shown());
    assert_eq!(host.count("hide:"), 0);
    t.hide_for("region-toolbar");
    assert!(!t.is_shown());
    assert_eq!(host.count("hide:"), 1);
}

#[tokio::test(start_paused = true)]
async fn ac_001_88_owner_move_or_focus_only_takes_the_tooltip_of_that_owner() {
    let (host, t) = tracker(true);
    host.set_owners(vec![bar_owner(), float_owner(false)]);
    show_play(&host, &t).await;
    assert!(t.is_shown());
    // The float moved / became key: the bar's tooltip stays, nobody is told to leave.
    t.owner_moved("result-float");
    t.focus_changed("result-float", true);
    assert!(t.is_shown());
    assert_eq!(host.count("hide:"), 0);
    assert_eq!(host.count("leave:"), 0);
    // The bar moved: its tooltip goes and the page starts over.
    t.owner_moved("region-toolbar");
    assert!(!t.is_shown());
    assert_eq!(host.count("hide:"), 1);
    assert_eq!(host.count("leave:region-toolbar"), 1);
}

fn snap_two_monitors(region_monitor: &str, region: (i32, i32)) -> Snap {
    let mut ext = monitor();
    ext.id = "ext".into();
    ext.x = 500;
    ext.y = 0;
    ext.width = 1000;
    ext.height = 800;
    ext.scale_factor = 1.0;
    let mut r = self::region();
    r.monitor_id = region_monitor.into();
    r.x = region.0;
    r.y = region.1;
    r.width = 200;
    r.height = 50;
    Snap {
        owners: Arc::new(vec![bar_owner()]),
        monitors: vec![monitor(), ext],
        region: Some(r),
    }
}

fn desired_play() -> Desired {
    Desired {
        owner: "region-toolbar".into(),
        text: PLAY.into(),
        anchor: anchor(),
    }
}

#[test]
fn ac_001_84_region_on_another_monitor_is_not_converted_with_the_owner_scale() {
    // Region physical (600, 640) 200x50 on the 1x monitor; with the owner's 2x scale it
    // would land on the bubble's preferred spot above the bar and push it below.
    let snap = snap_two_monitors("ext", (600, 640));
    let p = TooltipTracker::place_for(&bar_owner(), &desired_play(), (120.0, 24.0), &snap)
        .expect("placed");
    assert_eq!(p.y, (332.0 * 2.0) as i32, "above the bar: {p:?}");
    // The same rectangle on the owner's own monitor does block the spot above.
    let snap = snap_two_monitors("built-in", (600, 640));
    let p = TooltipTracker::place_for(&bar_owner(), &desired_play(), (120.0, 24.0), &snap)
        .expect("placed");
    assert_eq!(p.y, (400.0 * 2.0) as i32, "below the bar: {p:?}");
}

#[tokio::test(start_paused = true)]
async fn ac_001_75_show_rechecks_the_hover_under_the_lock() {
    // The pointer leaves between the first hover check and the gate (the owner list is
    // read from the host in between): the request must not be taken.
    let (host, t) = tracker(true);
    host.set_cursor(Some(on_bar(20.0, 18.0)));
    t.sample(host.cursor());
    settle().await;
    t.owners_changed(); // `show` reads the host before the gate
    let t2 = t.clone();
    *host.on_owners.lock().unwrap() = Some(Arc::new(move || {
        t2.lock().hover = None; // the pointer left meanwhile
    }));
    t.show("region-toolbar", PLAY.into(), anchor());
    assert!(!t.is_pending() && !t.is_shown());
    assert_eq!(host.count("show:"), 0);
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_idle_tick_makes_no_host_call_but_the_cursor_read_of_the_bar() {
    // Region valid, pointer far from every window: every tick is a cache hit.
    let (host, t) = tracker(true);
    let far = Some((2500.0, 1800.0)); // the bar's own read, handed over
    t.sample(far);
    let before = (
        host.owner_reads(),
        host.count("pointer:"),
        host.count("leave:"),
    );
    for _ in 0..40 {
        t.sample(far);
    }
    assert_eq!(host.owner_reads(), before.0, "no owner getter");
    assert_eq!(host.count("pointer:"), before.1, "nothing sent to a page");
    assert_eq!(host.count("leave:"), before.2);
    assert_eq!(
        host.reads(),
        0,
        "the tracker itself never reads the cursor here"
    );
}

#[tokio::test(start_paused = true)]
async fn ac_001_87_bar_show_and_hide_both_tell_the_tooltip_the_owners_changed() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let bar_host = Arc::new(BarHost {
        log: log.clone(),
        reads: AtomicUsize::new(0),
        cursor: Mutex::new(Some((2800.0, 1900.0))),
    });
    let bar = Arc::new(ToolbarController::new(bar_host.clone()));
    bar.set_tooltip(Arc::new(Recorder(log.clone())));
    bar.on_region(&valid(), true);
    let l = log.lock().unwrap().clone();
    let show = l
        .iter()
        .position(|x| x.starts_with("show:"))
        .unwrap_or_else(|| panic!("the bar was not shown: {l:?}"));
    assert_eq!(
        l.get(show + 1).map(String::as_str),
        Some("owners_changed"),
        "{l:?}"
    );
    // Hide: told before, and told again after the window is really gone.
    log.lock().unwrap().clear();
    bar.dismiss();
    let l = log.lock().unwrap().clone();
    let hide = l
        .iter()
        .position(|x| x == "hide:region-toolbar")
        .unwrap_or_else(|| panic!("the bar was not hidden: {l:?}"));
    assert_eq!(l[hide - 1], "owner_hidden:region-toolbar", "{l:?}");
    assert_eq!(
        l.get(hide + 1).map(String::as_str),
        Some("owners_changed"),
        "{l:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn ac_001_94_loop_reads_the_owners_after_its_sleep_not_before() {
    // The float is hovered and the cache is filled; while the loop sleeps the float goes
    // away (event) and the pointer moves on it: the next tick must not sample the old list.
    let (host, t) = tracker(true);
    host.set_owners(vec![float_owner(false)]);
    host.set_cursor(Some((700.0, 1000.0)));
    tokio::spawn(t.clone().run());
    tokio::time::sleep(Duration::from_millis(1500)).await; // sampling, cache filled
    assert_eq!(host.count("pointer:result-float"), 1);
    tokio::task::yield_now().await; // the loop is parked in its 100 ms sleep
    host.set_owners(vec![]); // + `owners_changed`, as the float's hide event does
    host.set_cursor(Some((720.0, 1010.0))); // still on the old float rectangle
    tokio::time::advance(Duration::from_millis(100)).await;
    tokio::task::yield_now().await;
    assert_eq!(
        host.count("pointer:result-float"),
        1,
        "a stale owner list was sampled"
    );
}
