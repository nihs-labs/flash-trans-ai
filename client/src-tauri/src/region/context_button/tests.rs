use std::sync::atomic::AtomicUsize;

use super::*;
use crate::region::toolbar::{TOOLBAR_SIZE, ToolbarHost};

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

// ------------------------------------------------------------ pure placement

#[test]
fn ac_038_01_button_goes_above_left_of_the_frame() {
    let r = rect(300.0, 400.0, 560.0, 60.0);
    assert_eq!(context_button_placement(r, screen()), Some((297.0, 373.0)));
}

#[test]
fn ac_038_02_button_falls_back_to_the_left_when_there_is_no_room_above() {
    let r = rect(300.0, 10.0, 560.0, 60.0);
    assert_eq!(context_button_placement(r, screen()), Some((273.0, 7.0)));
}

#[test]
fn ac_038_03_button_falls_back_below_then_to_the_right() {
    let cases = [
        (rect(10.0, 10.0, 200.0, 100.0), (7.0, 113.0)),
        (rect(2.0, 10.0, 560.0, 60.0), (565.0, 7.0)),
    ];
    for (r, want) in cases {
        assert_eq!(context_button_placement(r, screen()), Some(want), "{r:?}");
    }
}

fn region_px(x: i32, y: i32, w: u32, h: u32, monitor: &MonitorInfo) -> PhysicalRegion {
    PhysicalRegion {
        x,
        y,
        width: w,
        height: h,
        monitor_id: monitor.id.clone(),
        monitor_name: monitor.name.clone(),
        scale_factor: monitor.scale_factor,
    }
}

fn monitor_of(id: &str, x: i32, y: i32, logical: (f64, f64), scale: f64) -> MonitorInfo {
    MonitorInfo {
        id: id.into(),
        name: id.into(),
        x,
        y,
        width: (logical.0 * scale).round() as u32,
        height: (logical.1 * scale).round() as u32,
        scale_factor: scale,
    }
}

/// Monitors of the AC-001-44 bundle: scales 1× / 1.25× / 1.5× / 2×, and a
/// secondary one with a negative origin.
fn monitors() -> Vec<MonitorInfo> {
    let mut v: Vec<_> = [1.0, 1.25, 1.5, 2.0]
        .into_iter()
        .map(|s| monitor_of("main", 0, 0, (1512.0, 982.0), s))
        .collect();
    v.push(monitor_of("left", -1920, -300, (1920.0, 1080.0), 1.0));
    v
}

/// Regions: the four corners, nearly full screen, a big middle one.
fn regions(m: &MonitorInfo) -> Vec<PhysicalRegion> {
    let s = m.scale_factor;
    let (w, h) = (200.0 * s, 100.0 * s);
    let (l, t) = (m.x, m.y);
    let (r, b) = (m.x + m.width as i32, m.y + m.height as i32);
    let (w_, h_) = (w.round() as i32, h.round() as i32);
    let mk = |x: i32, y: i32, w: i32, h: i32| region_px(x, y, w as u32, h as u32, m);
    vec![
        mk(l, t, w_, h_),
        mk(r - w_, t, w_, h_),
        mk(l, b - h_, w_, h_),
        mk(r - w_, b - h_, w_, h_),
        mk(l + 10, t + 10, m.width as i32 - 20, m.height as i32 - 20),
        mk(l, t, m.width as i32, m.height as i32),
        mk(
            l + (300.0 * s) as i32,
            t + (400.0 * s) as i32,
            (560.0 * s) as i32,
            (60.0 * s) as i32,
        ),
    ]
}

fn mon_rect(m: &MonitorInfo) -> PxRect {
    PxRect {
        x: m.x,
        y: m.y,
        w: m.width as i32,
        h: m.height as i32,
    }
}

fn within(r: &PxRect, m: &PxRect) -> bool {
    r.x >= m.x && r.y >= m.y && r.x + r.w <= m.x + m.w && r.y + r.h <= m.y + m.h
}

#[test]
fn ac_038_04_button_never_touches_the_region_or_the_frame_in_physical_px() {
    let mut shown = 0;
    for m in monitors() {
        for r in regions(&m) {
            let Some(b) = button_rect_physical(&r, &m) else {
                continue;
            };
            shown += 1;
            let region = PxRect {
                x: r.x,
                y: r.y,
                w: r.width as i32,
                h: r.height as i32,
            };
            assert!(!b.intersects(&region), "{m:?} {r:?}");
            assert!(!b.intersects(&frame_rect(&r)), "{m:?} {r:?}");
            assert!(within(&b, &mon_rect(&m)), "{m:?} {r:?}");
            // The edge of the button is the edge of the frame window (no off-by-one).
            let f = frame_rect(&r);
            assert!(
                b.x == f.x || b.x + b.w == f.x || b.x == f.x + f.w,
                "{b:?} {f:?}"
            );
            assert_eq!(b.w, (24.0 * m.scale_factor).round() as i32);
        }
    }
    assert!(shown > 10, "the bundle must exercise real placements");
}

#[test]
fn ac_038_05_no_room_means_no_button() {
    let m = monitor_of("main", 0, 0, (1512.0, 982.0), 2.0);
    let full = region_px(0, 0, m.width, m.height, &m);
    assert_eq!(button_rect_physical(&full, &m), None);
    assert_eq!(context_button_placement(screen(), screen()), None);
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&full, true, false));
    assert_eq!(host.count("show"), 0, "ContextButtonHost::show not called");
}

#[test]
fn ac_038_25_popup_goes_above_the_button_and_frame() {
    let r = rect(300.0, 400.0, 560.0, 60.0);
    let button = rect(297.0, 373.0, 24.0, 24.0);
    assert_eq!(
        context_popup_placement(r, Some(button), screen()),
        PopupPlace::Above(297.0, 129.0)
    );
}

#[test]
fn ac_038_26_popup_never_touches_region_frame_button_and_stays_on_screen() {
    let mut placed = 0;
    for m in monitors() {
        for r in regions(&m) {
            let button = button_rect_physical(&r, &m);
            let place = popup_place_physical(&r, button, &m);
            if place.is_overlap() {
                continue;
            }
            placed += 1;
            let (x, y) = place.origin();
            let (w, h) = popup_px_size(m.scale_factor);
            let p = PxRect {
                x: x as i32,
                y: y as i32,
                w: w as i32,
                h: h as i32,
            };
            let region = PxRect {
                x: r.x,
                y: r.y,
                w: r.width as i32,
                h: r.height as i32,
            };
            assert!(!p.intersects(&region), "{m:?} {r:?} {place:?}");
            assert!(!p.intersects(&frame_rect(&r)), "{m:?} {r:?} {place:?}");
            if let Some(b) = button {
                assert!(!p.intersects(&b), "{m:?} {r:?} {place:?}");
            }
            assert!(within(&p, &mon_rect(&m)), "{m:?} {r:?} {place:?}");
        }
    }
    assert!(placed > 15);
}

#[test]
fn ac_038_86_button_and_popup_stay_off_the_overlay_rectangle() {
    // The overlay (SPEC-007) covers exactly the region, which the frame contains.
    let m = monitor_of("main", 0, 0, (1512.0, 982.0), 1.0);
    let r = region_px(300, 400, 560, 60, &m);
    let overlay = PxRect {
        x: r.x,
        y: r.y,
        w: r.width as i32,
        h: r.height as i32,
    };
    let b = button_rect_physical(&r, &m).expect("room");
    assert!(!b.intersects(&overlay));
    let p = popup_place_physical(&r, Some(b), &m);
    assert!(!p.is_overlap());
    let (x, y) = p.origin();
    let (w, h) = popup_px_size(1.0);
    let p = PxRect {
        x: x as i32,
        y: y as i32,
        w: w as i32,
        h: h as i32,
    };
    assert!(!p.intersects(&overlay));
}

#[test]
fn ac_038_27_no_room_outside_gives_overlap_clamped_to_the_screen() {
    let r = rect(10.0, 10.0, 1492.0, 962.0);
    match context_popup_placement(r, None, screen()) {
        PopupPlace::Overlap(x, y) => assert_eq!((x, y), (10.0, 10.0)),
        other => panic!("{other:?}"),
    }
    // A region near the right edge keeps the popup on screen.
    let r = rect(1400.0, 800.0, 100.0, 170.0);
    let PopupPlace::Overlap(x, y) = context_popup_placement(r, None, rect(0.0, 0.0, 1512.0, 982.0))
    else {
        // There is room on the left: fine too, it just must not overlap the frame.
        return;
    };
    assert!(x + 360.0 <= 1512.0 && y + 240.0 <= 982.0);
}

// ------------------------------------------------------------ controller

#[derive(Default)]
struct FakeHost {
    monitors: Mutex<Vec<MonitorInfo>>,
    log: Mutex<Vec<String>>,
    fail_open: AtomicBool,
    foreground: AtomicUsize,
}

impl FakeHost {
    fn push(&self, s: impl Into<String>) {
        self.log.lock().unwrap().push(s.into());
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn count(&self, prefix: &str) -> usize {
        self.log().iter().filter(|l| l.starts_with(prefix)).count()
    }
    fn clear(&self) {
        self.log.lock().unwrap().clear();
    }
}

impl ContextButtonHost for FakeHost {
    fn monitors(&self) -> Vec<MonitorInfo> {
        self.monitors.lock().unwrap().clone()
    }
    fn show(&self, p: &ToolbarPlace) {
        self.push(format!("show:{},{},{}x{}", p.x, p.y, p.width, p.height));
    }
    fn hide(&self) {
        self.push("hide");
    }
    fn open_popup(&self, p: &ToolbarPlace) -> Result<(), String> {
        self.push(format!(
            "open_popup:{},{},{}x{}",
            p.x, p.y, p.width, p.height
        ));
        if self.fail_open.load(Ordering::SeqCst) {
            Err("không tạo được".into())
        } else {
            Ok(())
        }
    }
    fn close_popup(&self) {
        self.push("close_popup");
    }
    fn destroy_popup(&self) {
        self.push("destroy_popup");
    }
    fn popup_flush(&self) {
        self.push("popup_flush");
    }
    fn show_main_context_panel(&self) {
        self.push("show_main_context_panel");
    }
    fn log_code(&self, code: &'static str) {
        self.push(format!("log:{code}"));
    }
    fn remember_foreground(&self) -> FocusToken {
        self.push("remember_foreground");
        FocusToken(Some(
            self.foreground.fetch_add(1, Ordering::SeqCst) as i64 + 100,
        ))
    }
    fn restore_foreground(&self, token: FocusToken) {
        self.push(format!("restore_foreground:{:?}", token.0));
    }
}

#[derive(Default)]
struct FakeBarHost {
    monitors: Vec<MonitorInfo>,
    log: Mutex<Vec<String>>,
    reads: AtomicUsize,
    cursor: Mutex<Option<(f64, f64)>>,
}

impl ToolbarHost for FakeBarHost {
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
            .push(format!("show:{},{}", p.x, p.y));
    }
    fn hide(&self) {
        self.log.lock().unwrap().push("hide".into());
    }
}

#[derive(Default)]
struct Rec {
    failed: Mutex<Vec<&'static str>>,
    popup: Mutex<Vec<bool>>,
}

impl ContextEvents for Rec {
    fn changed(&self, _: &crate::translate::context_service::ContextChanged) {}
    fn failed(&self, p: &ContextFailure) {
        self.failed.lock().unwrap().push(p.kind);
    }
    fn popup(&self, p: &crate::translate::context_service::PopupState) {
        self.popup.lock().unwrap().push(p.open);
    }
}

type Pending = Arc<Mutex<Vec<(Duration, Box<dyn FnOnce() + Send>)>>>;

fn run_pending(p: &Pending) {
    let jobs: Vec<_> = p.lock().unwrap().drain(..).collect();
    for (_, f) in jobs {
        f();
    }
}

fn big_monitor() -> MonitorInfo {
    monitor_of("main", 0, 0, (1512.0, 982.0), 2.0)
}

fn state(r: &PhysicalRegion, frame_visible: bool, selecting: bool) -> RegionState {
    RegionState {
        region: Some(r.clone()),
        status: RegionStatus::Valid,
        frame_visible,
        selecting,
    }
}

fn valid_region() -> PhysicalRegion {
    region_px(600, 800, 1120, 120, &big_monitor()) // logical (300, 400, 560, 60)
}

type Parts = (
    Arc<ContextButtonController>,
    Arc<FakeHost>,
    Arc<Rec>,
    (
        Arc<ToolbarController>,
        Arc<FakeBarHost>,
        Pending,
        Arc<AtomicBool>,
    ),
);

fn controller() -> (
    Arc<ContextButtonController>,
    Arc<FakeHost>,
    Arc<Rec>,
    Pending,
) {
    let (c, h, r, extra) = controller_full();
    (c, h, r, extra.2)
}

fn controller_full() -> Parts {
    let host = Arc::new(FakeHost::default());
    *host.monitors.lock().unwrap() = vec![big_monitor()];
    let bar_host = Arc::new(FakeBarHost {
        monitors: vec![big_monitor()],
        ..Default::default()
    });
    let bar = Arc::new(ToolbarController::new(bar_host.clone()));
    let rec = Arc::new(Rec::default());
    let overlap = Arc::new(AtomicBool::new(false));
    let pending: Pending = Arc::new(Mutex::new(Vec::new()));
    let defer: Defer = {
        let p = pending.clone();
        Arc::new(move |d, f| p.lock().unwrap().push((d, f)))
    };
    let ctl = ContextButtonController::new(
        host.clone(),
        bar.clone(),
        rec.clone(),
        overlap.clone(),
        defer,
    );
    (ctl, host, rec, (bar, bar_host, pending, overlap))
}

/// Real `RegionController` (windows faked) feeding the button through the sink:
/// the button follows `changed` / `selected` and has no pipeline or pointer input
/// at all, so it shows the same whether the pipeline is idle, paused, watching or in error.
#[test]
fn ac_038_06_button_shows_once_at_the_computed_place_from_real_region_events() {
    use crate::region::controller::{RegionController, WindowHost};
    struct Win;
    impl WindowHost for Win {
        fn monitors(&self) -> Vec<MonitorInfo> {
            vec![big_monitor()]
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
    let (btn, host, _, _) = controller();
    let dir = tempfile::TempDir::new().unwrap();
    let ctl = RegionController::open(
        dir.path().join("region.json"),
        Arc::new(Win),
        Arc::new(crate::region::FanoutSink(vec![btn.clone()])),
    );
    ctl.start().unwrap();
    assert!(!btn.is_button_shown(), "selecting: no button (AC-038-07)");
    ctl.confirm("main", rect(300.0, 400.0, 560.0, 60.0))
        .unwrap();
    assert_eq!(host.log(), ["show:594,746,48x48"], "exactly one show");
    ctl.set_frame_visible(true).unwrap(); // nothing new: no second show
    assert_eq!(host.count("show"), 1);
}

#[test]
fn ac_038_07_button_hides_while_selecting_hidden_cleared_or_invalid_and_comes_back() {
    let r = valid_region();
    let none = RegionState {
        region: None,
        status: RegionStatus::None,
        frame_visible: true,
        selecting: false,
    };
    let invalid = RegionState {
        region: Some(r.clone()),
        status: RegionStatus::Invalid,
        frame_visible: true,
        selecting: false,
    };
    let cases = [
        state(&r, true, true),
        state(&r, false, false),
        none,
        invalid,
    ];
    for bad in cases {
        let (ctl, host, _, _) = controller();
        ctl.on_region(&state(&r, true, false));
        ctl.on_region(&bad);
        assert_eq!(host.log(), ["show:594,746,48x48", "hide"], "{bad:?}");
        ctl.on_region(&state(&r, true, false));
        assert_eq!(host.count("show"), 2);
        assert!(ctl.is_button_shown());
    }
}

#[test]
fn ac_038_08_switching_region_moves_the_button_in_the_same_call() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    let b = region_px(1000, 1200, 800, 200, &big_monitor());
    ctl.on_region(&state(&b, true, false));
    assert_eq!(
        host.log().last().map(String::as_str),
        Some("show:994,1146,48x48")
    );
}

#[tokio::test(start_paused = true)]
async fn ac_038_11_idle_button_makes_no_host_call_and_reads_no_pointer() {
    let (ctl, host, _, _) = controller_full();
    // `ContextButtonHost` has no pointer method at all; also nothing is scheduled.
    ctl.on_region(&state(&valid_region(), true, false));
    let before = host.log();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(host.log(), before);
    assert_eq!(ctl.epoch.load(Ordering::SeqCst), 0);
}

#[test]
fn ac_038_12_button_window_never_takes_the_focus_and_is_content_protected() {
    let w = CONTEXT_BUTTON_WINDOW;
    assert_eq!(
        (w.label, w.route),
        ("region-context-button", "context-button")
    );
    assert!(!w.focusable && !w.focused && !w.ignore_cursor_events);
    assert!(w.always_on_top && w.skip_taskbar && w.content_protected);
    assert!(!w.decorations && w.transparent && !w.shadow && !w.resizable);
    assert_eq!(w.title, "window.context");
    assert_eq!(w.size, (24.0, 24.0));
}

#[test]
fn ac_038_30_popup_window_takes_the_focus_and_is_content_protected() {
    let w = CONTEXT_POPUP_WINDOW;
    assert_eq!(
        (w.label, w.route),
        ("region-context-popup", "context-popup")
    );
    assert!(w.focusable && w.focused && !w.ignore_cursor_events);
    assert!(w.always_on_top && w.skip_taskbar && w.content_protected);
    assert!(!w.decorations && !w.resizable);
    assert_eq!(w.size, (360.0, 240.0));
    assert_eq!(w.title, "window.context");
}

#[test]
fn ac_038_13_showing_the_button_never_touches_the_main_window() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    assert_eq!(host.count("show_main"), 0);
    assert_eq!(
        host.count("remember_foreground"),
        0,
        "no focus games for the button"
    );
}

#[test]
fn ac_038_29_open_remembers_the_foreground_then_opens_then_hides_the_bar() {
    let (ctl, host, _, (bar, bar_host, _, _)) = controller_full();
    let r = valid_region();
    bar.on_region(&state(&r, true, false), true); // auto-shown
    ctl.on_region(&state(&r, true, false));
    host.clear();
    bar_host.log.lock().unwrap().clear();
    assert_eq!(ctl.open_popup(true), OpenOutcome::Opened);
    let log = host.log();
    assert_eq!(log[0], "remember_foreground");
    assert!(log[1].starts_with("open_popup:"), "{log:?}");
    assert_eq!(log.len(), 2);
    assert_eq!(
        *bar_host.log.lock().unwrap(),
        ["hide"],
        "AC-038-32: bar hidden"
    );
    assert!(ctl.is_popup_open());
    // A second click while open does nothing.
    assert_eq!(ctl.open_popup(true), OpenOutcome::AlreadyOpen);
    assert_eq!(host.count("open_popup"), 1);
}

#[test]
fn ac_038_32_bar_stays_hidden_while_the_popup_is_open_even_with_the_pointer_near() {
    let (ctl, _host, _, (bar, bar_host, _, _)) = controller_full();
    let r = valid_region();
    // Not from the selector: no auto-show, so the pointer decides.
    bar.on_region(&state(&r, true, false), false);
    ctl.on_region(&state(&r, true, false));
    *bar_host.cursor.lock().unwrap() = Some((700.0, 740.0)); // on the bar (physical px)
    bar.tick();
    assert!(bar.is_shown(), "pointer near: the bar shows (AC-001-46)");
    ctl.open_popup(true);
    assert!(!bar.is_shown());
    bar.tick(); // the pointer is still right there
    assert!(!bar.is_shown(), "still hidden while the popup is open");
    ctl.popup_closed();
    assert!(bar.is_shown(), "AC-001-46..48 rules again");
    assert_eq!(bar_host.log.lock().unwrap().last().unwrap(), "show:650,720");
}

#[test]
fn ac_038_29_popup_state_events_follow_open_and_close_for_the_button() {
    let (ctl, _, rec, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.popup_closed();
    assert_eq!(*rec.popup.lock().unwrap(), vec![true, false]);
}

#[test]
fn ac_038_33_close_hides_the_popup_then_restores_the_focus_exactly_once() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    host.clear();
    ctl.popup_closed();
    ctl.popup_closed(); // a second close (late event) does nothing
    assert_eq!(host.log(), ["close_popup", "restore_foreground:Some(100)"]);
    assert_eq!(host.count("show_main"), 0);
}

#[test]
fn ac_038_34_popup_window_is_destroyed_two_seconds_after_closing() {
    let (ctl, host, _, pending) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.popup_closed();
    {
        let p = pending.lock().unwrap();
        assert!(p.iter().any(|(d, _)| *d == Duration::from_secs(2)));
    }
    run_pending(&pending);
    assert_eq!(host.count("destroy_popup"), 1);
}

#[test]
fn ac_038_34_reopening_within_two_seconds_cancels_the_pending_destroy() {
    let (ctl, host, _, pending) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.popup_closed();
    ctl.open_popup(true);
    run_pending(&pending);
    assert_eq!(host.count("destroy_popup"), 0, "the new popup stays");
}

#[test]
fn ac_038_44_focus_lost_asks_the_popup_to_save_then_the_answer_closes_it() {
    let (ctl, host, _, pending) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    host.clear();
    ctl.request_close(true, false); // WindowEvent::Focused(false)
    ctl.request_close(true, false); // repeated events: one request only
    assert_eq!(host.log(), ["popup_flush"]);
    assert!(ctl.is_popup_open(), "waits for the popup's own save");
    // The popup answers with context_popup_close.
    ctl.popup_closed();
    assert!(!ctl.is_popup_open());
    // The timeout that was armed finds nothing to do.
    host.clear();
    let jobs: Vec<_> = pending.lock().unwrap().drain(..).collect();
    for (d, f) in jobs {
        if d == FLUSH_TIMEOUT {
            f();
        }
    }
    assert_eq!(host.count("close_popup"), 0);
}

#[test]
fn ac_038_44_a_popup_that_never_answers_is_closed_after_the_timeout() {
    let (ctl, host, _, pending) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.request_close(true, false);
    let jobs: Vec<_> = pending.lock().unwrap().drain(..).collect();
    for (d, f) in jobs {
        if d == FLUSH_TIMEOUT {
            f();
        }
    }
    assert!(!ctl.is_popup_open());
    assert_eq!(host.count("close_popup"), 1);
}

#[test]
fn ac_038_44_timeout_never_loses_the_text_silently_the_button_is_told() {
    let (ctl, _host, rec, pending) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.request_close(true, false);
    assert_eq!(FLUSH_TIMEOUT, Duration::from_secs(3));
    assert!(rec.failed.lock().unwrap().is_empty());
    run_pending(&pending);
    assert_eq!(*rec.failed.lock().unwrap(), vec!["save"]);
    assert!(!ctl.is_popup_open());
}

#[test]
fn ac_038_33_focus_is_given_back_only_when_the_popup_still_had_it() {
    // Enter / Esc / Huỷ (the popup answers with a plain close): restored.
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.popup_closed();
    assert_eq!(host.count("restore_foreground"), 1);
    // Shortcut pressed again: the popup had the focus, restored.
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.on_shortcut(true);
    ctl.on_shortcut(true);
    ctl.popup_closed();
    assert_eq!(host.count("restore_foreground"), 1);
    // Click on another app (Focused(false)): that app already has the focus.
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.request_close(true, false);
    ctl.popup_closed();
    assert_eq!(host.count("restore_foreground"), 0);
    assert_eq!(host.count("close_popup"), 1);
    // Region changed / selector opened (AC-038-54): never steal the focus back.
    let (ctl, host, _, _) = controller();
    let r = valid_region();
    ctl.on_region(&state(&r, true, false));
    ctl.open_popup(true);
    ctl.on_region(&state(&r, true, true));
    ctl.popup_closed();
    assert_eq!(host.count("restore_foreground"), 0);
}

#[test]
fn ac_038_93_the_page_can_ask_whether_the_context_box_was_requested() {
    let (ctl, _host, _, _) = controller();
    assert!(!ctl.take_focus_request());
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::ShowedMain);
    assert!(ctl.take_focus_request(), "set by the shortcut");
    assert!(!ctl.take_focus_request(), "and cleared when read");
}

#[test]
fn ac_038_54_region_changes_make_an_open_popup_save_and_close() {
    let r = valid_region();
    let other = region_px(1000, 1200, 800, 200, &big_monitor());
    let none = RegionState {
        region: None,
        status: RegionStatus::None,
        frame_visible: true,
        selecting: false,
    };
    let cases = [
        state(&r, true, true),   // select / edit
        state(&r, false, false), // hide frame
        none,                    // clear
        RegionState {
            status: RegionStatus::Invalid,
            ..state(&r, true, false)
        }, // invalid (AC-038-87: monitor gone)
        state(&other, true, false), // pinned region
    ];
    for st in cases {
        let (ctl, host, _, _) = controller();
        ctl.on_region(&state(&r, true, false));
        ctl.open_popup(true);
        host.clear();
        ctl.on_region(&st);
        assert_eq!(host.count("popup_flush"), 1, "{st:?}");
    }
    // Same region again (e.g. a repeated event): the popup is left alone.
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&r, true, false));
    ctl.open_popup(true);
    host.clear();
    ctl.on_region(&state(&r, true, false));
    assert_eq!(host.count("popup_flush"), 0);
}

#[test]
fn ac_038_87_losing_the_monitor_with_the_popup_open_does_not_panic() {
    let (ctl, host, _, _) = controller();
    let r = valid_region();
    ctl.on_region(&state(&r, true, false));
    ctl.open_popup(true);
    host.monitors.lock().unwrap().clear();
    ctl.on_region(&state(&r, true, false)); // monitor missing → no active region
    assert_eq!(host.count("popup_flush"), 1);
    assert_eq!(host.log().last().map(String::as_str), Some("popup_flush"));
    ctl.popup_closed();
    assert!(!ctl.is_button_shown());
}

#[test]
fn ac_038_27_overlap_suspends_capture_until_the_popup_closes() {
    let (ctl, host, _, (_bar, _bh, _p, overlap)) = controller_full();
    let m = big_monitor();
    let full = region_px(20, 20, m.width - 40, m.height - 40, &m);
    ctl.on_region(&state(&full, true, false));
    assert!(!ctl.is_button_shown(), "no room: no button");
    assert!(!overlap.load(Ordering::SeqCst));
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::Opened);
    assert!(overlap.load(Ordering::SeqCst), "capture suspended");
    assert!(
        host.log()
            .iter()
            .any(|l| l.starts_with("open_popup:20,20,"))
    );
    // AC-038-28: closing resumes it, one frame (50 ms) after the popup is hidden.
    ctl.popup_closed();
    assert!(
        overlap.load(Ordering::SeqCst),
        "not yet: the popup may still be on screen"
    );
    {
        let p = _p.lock().unwrap();
        assert!(p.iter().any(|(d, _)| *d == OVERLAP_RELEASE));
    }
    run_pending(&_p);
    assert!(!overlap.load(Ordering::SeqCst));
}

#[test]
fn ac_038_83_popup_opens_without_any_capture_permission_check() {
    // The controller has no permission input: opening never shows the main window.
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    assert_eq!(ctl.open_popup(true), OpenOutcome::Opened);
    assert_eq!(host.count("show_main"), 0);
}

#[test]
fn ac_038_85_failed_popup_creation_restores_focus_reports_open_and_can_retry() {
    let (ctl, host, rec, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    host.fail_open.store(true, Ordering::SeqCst);
    host.clear();
    assert_eq!(ctl.open_popup(true), OpenOutcome::Failed);
    let log = host.log();
    assert_eq!(log[0], "remember_foreground");
    assert!(log[1].starts_with("open_popup:"));
    assert_eq!(log[2], "restore_foreground:Some(100)");
    assert_eq!(
        host.count("log:"),
        1,
        "exactly one log line: {:?}",
        host.log()
    );
    assert_eq!(log[3], "log:ctx_popup_create_failed");
    assert_eq!(*rec.failed.lock().unwrap(), vec!["open"]);
    assert!(!ctl.is_popup_open());
    host.fail_open.store(false, Ordering::SeqCst);
    assert_eq!(ctl.open_popup(true), OpenOutcome::Opened, "tries again");
}

#[test]
fn ac_038_18_unsupported_model_never_opens_the_popup() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    host.clear();
    assert_eq!(ctl.open_popup(false), OpenOutcome::Unsupported);
    assert!(host.log().is_empty());
}

#[test]
fn ac_038_91_shortcut_opens_like_a_click_when_the_button_is_shown() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    host.clear();
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::Opened);
    assert_eq!(host.log()[0], "remember_foreground");
    assert!(host.log()[1].starts_with("open_popup:"));
}

#[test]
fn ac_038_92_shortcut_opens_an_overlap_popup_when_the_button_has_no_room() {
    let (ctl, host, _, (_bar, _bh, _p, overlap)) = controller_full();
    let m = big_monitor();
    let full = region_px(0, 0, m.width, m.height, &m);
    ctl.on_region(&state(&full, true, false));
    assert!(!ctl.is_button_shown(), "no room for the button");
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::Opened);
    assert!(
        overlap.load(Ordering::SeqCst),
        "Overlap: capture is suspended"
    );
    assert_eq!(host.count("open_popup"), 1);
    assert_eq!(host.count("show_main"), 0);
}

#[test]
fn ac_038_93_shortcut_without_a_visible_region_shows_the_context_box_in_the_main_window() {
    let (ctl, host, _, _) = controller();
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::ShowedMain);
    assert_eq!(host.log(), ["show_main_context_panel"]);
    // Frame hidden counts as "no region".
    let r = valid_region();
    ctl.on_region(&state(&r, false, false));
    host.clear();
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::ShowedMain);
    assert_eq!(host.count("open_popup"), 0);
}

#[test]
fn ac_038_94_shortcut_does_nothing_for_a_model_without_context() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    host.clear();
    assert_eq!(ctl.on_shortcut(false), ShortcutOutcome::Ignored);
    assert!(host.log().is_empty(), "no popup, no main window");
}

#[test]
fn ac_038_95_pressing_the_shortcut_again_closes_the_popup_like_save() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.on_shortcut(true);
    host.clear();
    assert_eq!(ctl.on_shortcut(true), ShortcutOutcome::Closing);
    assert_eq!(host.log(), ["popup_flush"]);
}

// --------------------------------------------- bar steps aside (SPEC-001 + 038)

#[test]
fn ac_038_09_bar_slides_right_of_the_button_but_stays_4px_above_the_region() {
    let r = rect(300.0, 400.0, 560.0, 60.0);
    let button = rect(297.0, 373.0, 24.0, 24.0);
    use crate::region::toolbar::toolbar_placement;
    assert_eq!(
        toolbar_placement(r, TOOLBAR_SIZE, screen(), Some(button)),
        Some((325.0, 360.0))
    );
    // Without the button nothing changes (AC-001-42).
    assert_eq!(
        toolbar_placement(r, TOOLBAR_SIZE, screen(), None),
        Some((300.0, 360.0))
    );
}

#[test]
fn ac_038_10_bar_never_overlaps_the_button_the_region_or_the_screen_edge() {
    let mut with_bar = 0;
    for m in monitors() {
        for r in regions(&m) {
            let bar_host = Arc::new(FakeBarHost {
                monitors: vec![m.clone()],
                ..Default::default()
            });
            let bar = ToolbarController::new(bar_host.clone());
            bar.on_region(&state(&r, true, false), true);
            let log = bar_host.log.lock().unwrap().clone();
            let Some(pos) = log.iter().find_map(|l| l.strip_prefix("show:")) else {
                continue; // no room for the bar: not shown (the button still is)
            };
            with_bar += 1;
            let (x, y) = pos.split_once(',').expect("x,y");
            let bw = (TOOLBAR_SIZE.0 * m.scale_factor).round() as i32;
            let bh = (TOOLBAR_SIZE.1 * m.scale_factor).round() as i32;
            let bar_rect = PxRect {
                x: x.parse().expect("x"),
                y: y.parse().expect("y"),
                w: bw,
                h: bh,
            };
            let region = PxRect {
                x: r.x,
                y: r.y,
                w: r.width as i32,
                h: r.height as i32,
            };
            assert!(!bar_rect.intersects(&region), "{m:?} {r:?}");
            if let Some(b) = button_rect_physical(&r, &m) {
                assert!(
                    !bar_rect.intersects(&b),
                    "bar {bar_rect:?} button {b:?} {m:?} {r:?}"
                );
            }
            assert!(within(&bar_rect, &mon_rect(&m)), "{m:?} {r:?}");
        }
    }
    assert!(with_bar > 15);
}

#[test]
fn ac_038_13_button_and_popup_windows_never_activate_the_app() {
    use crate::region::non_activating::Activation;
    // A click on either window must not activate the app, or the OS raises the
    // main window hidden behind the app in use (macOS).
    assert_eq!(CONTEXT_BUTTON_WINDOW.activation, Activation::Never);
    assert_eq!(CONTEXT_POPUP_WINDOW.activation, Activation::Never);
}

#[test]
fn ac_038_13_popup_open_and_close_never_show_the_main_window() {
    let (ctl, host, _, _) = controller();
    ctl.on_region(&state(&valid_region(), true, false));
    ctl.open_popup(true);
    ctl.popup_closed();
    assert_eq!(host.count("show_main"), 0);
    assert_eq!(host.count("show_main_context_panel"), 0);
}

struct HideRec(Arc<FakeHost>);
impl crate::region::tooltip::PointerListener for HideRec {
    fn sample(&self, _: Option<(f64, f64)>) {}
    fn owner_hidden(&self, label: &str) {
        self.0.push(format!("owner_hidden:{label}"));
    }
    fn region_changed(&self) {}
    fn owners_changed(&self) {
        self.0.push("owners_changed");
    }
}

/// SPEC-001 AC-001-87 (Q22 = A): the tooltip of the button goes in the same call that hides it.
#[test]
fn ac_001_87_context_button_hide_reasons_tell_the_tooltip_first() {
    let r = valid_region();
    let none = RegionState {
        region: None,
        status: RegionStatus::None,
        frame_visible: true,
        selecting: false,
    };
    let invalid = RegionState {
        status: RegionStatus::Invalid,
        ..state(&r, true, false)
    };
    let no_place = state(&region_px(0, 0, 3024, 1964, &big_monitor()), true, false);
    let cases = [
        ("selecting", state(&r, true, true)),
        ("frame hidden", state(&r, false, false)),
        ("none", none),
        ("invalid", invalid),
        ("no place", no_place),
    ];
    for (name, bad) in cases {
        let (ctl, host, _, _) = controller();
        ctl.set_tooltip(Arc::new(HideRec(host.clone())));
        ctl.on_region(&state(&r, true, false));
        assert!(ctl.is_button_shown(), "{name}");
        ctl.on_region(&bad);
        let log = host.log();
        let at = log
            .iter()
            .position(|l| l == "hide")
            .unwrap_or_else(|| panic!("{name}: {log:?}"));
        assert_eq!(
            log[at - 1],
            "owner_hidden:region-context-button",
            "{name}: {log:?}"
        );
    }
}

/// SPEC-001 AC-001-87 / AC-001-94: the tooltip's owner cache is told after the button is
/// shown and after it is hidden.
#[test]
fn ac_001_94_context_button_show_and_hide_tell_the_tooltip_the_owners_changed() {
    let r = valid_region();
    let (ctl, host, _, _) = controller();
    ctl.set_tooltip(Arc::new(HideRec(host.clone())));
    ctl.on_region(&state(&r, true, false));
    let log = host.log();
    let show = log
        .iter()
        .position(|l| l.starts_with("show:"))
        .unwrap_or_else(|| panic!("{log:?}"));
    assert_eq!(
        log.get(show + 1).map(String::as_str),
        Some("owners_changed"),
        "{log:?}"
    );
    ctl.on_region(&state(&r, false, false)); // frame hidden: the button goes
    let log = host.log();
    let hide = log
        .iter()
        .position(|l| l == "hide")
        .unwrap_or_else(|| panic!("{log:?}"));
    assert_eq!(
        log[hide - 1],
        "owner_hidden:region-context-button",
        "{log:?}"
    );
    assert_eq!(
        log.get(hide + 1).map(String::as_str),
        Some("owners_changed"),
        "{log:?}"
    );
}
