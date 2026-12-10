//! Floating result window `result-float` (SPEC-005 AC-09, AC-10, AC-12, AC-13).
//! Placement maths lives in `region::float_geometry` (unit tested); this file
//! only drives the real window.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::hold::{FloatHost, READER_FOCUSED, drag_result};
use crate::region::RegionController;
use crate::region::controller::WindowHost;
use crate::region::float_geometry::{FloatOffset, Rect, place, push_out};
use crate::region::geometry::{MonitorInfo, PhysicalRegion};
use crate::region::tauri_host::{self, TauriWindowHost};

pub const FLOAT_LABEL: &str = "result-float";

pub struct FloatController {
    app: AppHandle,
    region: Arc<RegionController>,
    host: Arc<TauriWindowHost>,
    path: PathBuf,
    offset: Mutex<Option<FloatOffset>>,
    /// Where the app itself last put the window: `Moved` events for it are
    /// not user drags.
    /// Last position we set ourselves, and when: `Moved` events right after
    /// our own placement are not drags (a resize moves the window first on
    /// macOS, see `tauri_host::place_steps`).
    placed: Mutex<Option<((i32, i32), std::time::Instant)>>,
    /// Debounce for writing the offset file while dragging.
    save_gen: Arc<AtomicU64>,
    /// The translation is frozen: the window may sit over the region
    /// (SPEC-039 AC-039-45).
    held: AtomicBool,
}

impl FloatController {
    pub fn new(
        app: AppHandle,
        region: Arc<RegionController>,
        host: Arc<TauriWindowHost>,
        path: PathBuf,
    ) -> Arc<Self> {
        let offset = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        Arc::new(Self {
            app,
            region,
            host,
            path,
            offset: Mutex::new(offset),
            placed: Mutex::new(None),
            save_gen: Arc::new(AtomicU64::new(0)),
            held: AtomicBool::new(false),
        })
    }

    fn current(&self) -> Option<(PhysicalRegion, MonitorInfo)> {
        let r = self.region.state().region?;
        let m = self
            .host
            .monitors()
            .into_iter()
            .find(|m| m.id == r.monitor_id)?;
        Some((r, m))
    }

    /// Shows the window next to the region (AC-005-09); hidden again by `hide`.
    /// `false` when there is no region or the window cannot be created.
    pub fn show(self: &Arc<Self>) -> bool {
        let Some((r, m)) = self.current() else {
            return false;
        };
        let saved = *self.offset.lock().unwrap_or_else(|p| p.into_inner());
        let rect = place(&r, &m, saved);
        let w = match self.app.get_webview_window(FLOAT_LABEL) {
            Some(w) => w,
            None => {
                let built = WebviewWindowBuilder::new(
                    &self.app,
                    FLOAT_LABEL,
                    WebviewUrl::App("float".into()),
                )
                .title(crate::window_titles::window_title(
                    &self.app,
                    "window.float",
                ))
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(true)
                .shadow(true)
                .focused(READER_FOCUSED)
                .visible(false)
                .build();
                match built {
                    Ok(w) => {
                        let me = Arc::clone(self);
                        w.on_window_event(move |e| match e {
                            WindowEvent::Moved(p) => {
                                me.tooltip(|t| t.owner_moved(FLOAT_LABEL)); // SPEC-001 AC-001-88
                                me.on_moved(p.x, p.y)
                            }
                            WindowEvent::Resized(sz) => {
                                me.tooltip(|t| t.owner_moved(FLOAT_LABEL));
                                me.on_resized(sz.width, sz.height)
                            }
                            // SPEC-001 AC-001-89: the native tooltip serves a key window.
                            WindowEvent::Focused(f) => {
                                me.tooltip(|t| t.focus_changed(FLOAT_LABEL, *f))
                            }
                            // The window is gone / moved to a screen of another scale: the
                            // tooltip's cached owner list is stale.
                            WindowEvent::Destroyed => {
                                me.tooltip(|t| t.owner_hidden_now(FLOAT_LABEL))
                            }
                            WindowEvent::ScaleFactorChanged { .. } => {
                                me.tooltip(|t| t.owner_moved(FLOAT_LABEL))
                            }
                            _ => {}
                        });
                        w
                    }
                    Err(e) => {
                        eprintln!("[float] cannot create window: {e}");
                        return false;
                    }
                }
            }
        };
        self.place_window(&w, rect, r.scale_factor);
        let _ = w.show();
        self.tooltip(|t| t.wake()); // SPEC-001 AC-001-94 b: an owner window appeared
        // tell the page to show the current result; it must not depend on the
        // platform's `visibilitychange` / focus events.
        let _ = tauri::Emitter::emit(&w, EVENT_FLOAT_SHOWN, ());
        true
    }

    /// Runs `f` on the self-drawn tooltip of SPEC-001, when there is one.
    fn tooltip(&self, f: impl FnOnce(&crate::region::tooltip::TooltipTracker)) {
        if let Some(t) = self
            .app
            .try_state::<Arc<crate::region::tooltip::TooltipTracker>>()
        {
            f(&t);
        }
    }

    fn place_window(&self, w: &tauri::WebviewWindow, rect: Rect, scale: f64) {
        *self.placed.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(((rect.x, rect.y), std::time::Instant::now()));
        let _ = tauri_host::place(w, rect.x, rect.y, rect.width, rect.height, scale);
    }

    pub fn is_visible(&self) -> bool {
        self.app
            .get_webview_window(FLOAT_LABEL)
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false)
    }

    /// Re-places a visible window after the region changed (AC-002-10).
    /// Never while a selector is open: `show()` is
    /// `makeKeyAndOrderFront` on macOS and would take the key window from the
    /// selector; the event that ends the selection refreshes it.
    pub fn refresh(self: &Arc<Self>) {
        let state = self.region.state();
        match refresh_action(self.is_visible(), state.region.is_some(), state.selecting) {
            RefreshAction::Show => {
                self.show();
            }
            RefreshAction::Hide => self.hide(),
            RefreshAction::Nothing => {}
        }
    }

    pub fn hide(&self) {
        self.tooltip(|t| t.owner_hidden_now(FLOAT_LABEL)); // SPEC-001 AC-001-87
        if let Some(w) = self.app.get_webview_window(FLOAT_LABEL) {
            let _ = w.hide();
        }
        self.tooltip(|t| t.owners_changed()); // read again after it is really hidden
    }

    pub fn close(&self) {
        self.tooltip(|t| t.owner_hidden_now(FLOAT_LABEL));
        if let Some(w) = self.app.get_webview_window(FLOAT_LABEL) {
            let _ = w.close();
        }
        self.tooltip(|t| t.owners_changed());
    }

    /// User dragged the window: never let it cover the region (AC-005-13),
    /// remember the position relative to the region (AC-005-10).
    fn on_moved(&self, x: i32, y: i32) {
        let Some(w) = self.app.get_webview_window(FLOAT_LABEL) else {
            return;
        };
        let Some((r, m)) = self.current() else {
            return;
        };
        let Ok(size) = w.outer_size() else {
            return;
        };
        let placed = *self.placed.lock().unwrap_or_else(|p| p.into_inner());
        if placed.is_some_and(|(at, when)| is_own_move(at, when.elapsed(), (x, y))) {
            return; // our own placement, not a drag
        }
        let here = Rect {
            x,
            y,
            width: size.width,
            height: size.height,
        };
        let fixed = drag_result(here, &r, &m, self.held.load(Ordering::SeqCst));
        if fixed != here {
            let _ = tauri_host::place(
                &w,
                fixed.x,
                fixed.y,
                fixed.width,
                fixed.height,
                r.scale_factor,
            );
        }
        let kept = *self.offset.lock().unwrap_or_else(|p| p.into_inner());
        let offset = FloatOffset {
            dx: fixed.x - r.x,
            dy: fixed.y - r.y,
            ..kept.unwrap_or(FloatOffset::at(0, 0))
        };
        self.save_offset(offset);
    }

    /// The user dragged the window to a new size: keep it (SPEC-039 AC-039-17).
    fn on_resized(&self, width: u32, height: u32) {
        let Some(w) = self.app.get_webview_window(FLOAT_LABEL) else {
            return;
        };
        let Some((r, m)) = self.current() else {
            return;
        };
        let placed = *self.placed.lock().unwrap_or_else(|p| p.into_inner());
        if placed.is_some_and(|(_, when)| when.elapsed() < OWN_MOVE_WINDOW) {
            return; // our own placement, not a drag of the edge
        }
        let Ok(pos) = w.outer_position() else {
            return;
        };
        // A resize caused by moving to another screen / a scale change is not the user
        // dragging an edge: the window's scale is not the region's (AC-039-17).
        let Ok(ws) = w.scale_factor() else {
            return;
        };
        if (ws - r.scale_factor).abs() > 0.01 {
            return;
        }
        // Limits come from the screen the window is on.
        let screen = self
            .host
            .monitors()
            .into_iter()
            .find(|mon| {
                pos.x >= mon.x
                    && pos.y >= mon.y
                    && (pos.x as i64) < mon.x as i64 + mon.width as i64
                    && (pos.y as i64) < mon.y as i64 + mon.height as i64
            })
            .unwrap_or(m);
        let s = ws.max(0.5);
        let kept = *self.offset.lock().unwrap_or_else(|p| p.into_inner());
        let base = FloatOffset {
            dx: pos.x - r.x,
            dy: pos.y - r.y,
            ..kept.unwrap_or(FloatOffset::at(0, 0))
        };
        self.save_offset(base.with_size(width as f64 / s, height as f64 / s, &screen));
    }

    /// Remembers `offset` and writes the file once the drag has settled.
    fn save_offset(&self, offset: FloatOffset) {
        *self.offset.lock().unwrap_or_else(|p| p.into_inner()) = Some(offset);
        let gen_now = self.save_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let (gen_ref, path) = (self.save_gen.clone(), self.path.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            if gen_ref.load(Ordering::SeqCst) != gen_now {
                return;
            }
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_vec(&offset) {
                let _ = std::fs::write(&path, json);
            }
        });
    }

    /// Moves a visible window off the region (AC-005-13), e.g. right after "Dịch
    /// tiếp" so the first capture does not see it (SPEC-039 AC-039-83).
    pub fn push_out_now(&self) {
        let Some(w) = self.app.get_webview_window(FLOAT_LABEL) else {
            return;
        };
        if !w.is_visible().unwrap_or(false) {
            return;
        }
        let (Some((r, m)), Ok(pos), Ok(size)) =
            (self.current(), w.outer_position(), w.outer_size())
        else {
            return;
        };
        let here = Rect {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        };
        let fixed = push_out(here, &r, &m);
        if fixed != here {
            self.place_window(&w, fixed, r.scale_factor);
        }
    }

    pub fn set_held(&self, held: bool) {
        self.held.store(held, Ordering::SeqCst);
    }
}

/// The floating window as the freeze logic sees it (SPEC-039).
pub struct FloatReader(pub Arc<FloatController>);

impl FloatHost for FloatReader {
    fn show_reader(&self) -> bool {
        self.0.show()
    }
    fn hide_reader(&self) {
        self.0.hide();
    }
    fn push_out(&self) {
        self.0.push_out_now();
    }
    fn set_held(&self, held: bool) {
        self.0.set_held(held);
    }
}

/// Sent to the float window each time `show()` runs.
pub const EVENT_FLOAT_SHOWN: &str = "float://shown";

/// What [`FloatController::refresh`] does (pure, so it is unit tested).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefreshAction {
    Nothing,
    Show,
    Hide,
}

fn refresh_action(visible: bool, has_region: bool, selecting: bool) -> RefreshAction {
    if !visible || selecting {
        RefreshAction::Nothing
    } else if has_region {
        RefreshAction::Show
    } else {
        RefreshAction::Hide
    }
}

/// A `Moved` event is ours (not a drag) when it lands on the position we set,
/// or arrives within [`OWN_MOVE_WINDOW`] of our placement (intermediate move
/// while the window is resized first, AC-005-10 / AC-005-13).
const OWN_MOVE_WINDOW: Duration = Duration::from_millis(500);

fn is_own_move(placed: (i32, i32), since: Duration, at: (i32, i32)) -> bool {
    let on_target = (placed.0 - at.0).abs() <= 2 && (placed.1 - at.1).abs() <= 2;
    on_target || since < OWN_MOVE_WINDOW
}

#[cfg(test)]
mod tests {
    #[test]
    fn ac_005_15_flas_212_without_a_region_the_window_is_hidden_not_refreshed() {
        // `show()` returns false without a region; a visible window is then hidden.
        assert_eq!(refresh_action(true, false, false), RefreshAction::Hide);
        assert_eq!(refresh_action(true, true, false), RefreshAction::Show);
    }

    use super::*;

    #[test]
    fn ac_001_35_float_is_not_re_shown_while_a_selector_is_open() {
        // re-showing it would steal the key window from the selector.
        assert_eq!(refresh_action(true, true, true), RefreshAction::Nothing);
        assert_eq!(refresh_action(true, false, true), RefreshAction::Nothing);
        assert_eq!(refresh_action(true, true, false), RefreshAction::Show);
        assert_eq!(refresh_action(true, false, false), RefreshAction::Hide);
        assert_eq!(refresh_action(false, true, false), RefreshAction::Nothing);
    }

    #[test]
    fn ac_005_10_moves_caused_by_our_own_placement_are_not_drags() {
        let placed = (100, 200);
        // On target: ours, whenever it arrives.
        assert!(is_own_move(placed, Duration::from_secs(5), (101, 199)));
        // Intermediate move while resizing (macOS keeps the bottom-left corner).
        assert!(is_own_move(placed, Duration::from_millis(30), (100, 641)));
        // Elsewhere, later: the user dragged it.
        assert!(!is_own_move(placed, Duration::from_secs(2), (400, 641)));
    }
}
