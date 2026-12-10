//! Real windows for region selection: one transparent full-screen selector per
//! monitor (`selector-<index>`) and a click-through frame (`region-frame`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use super::controller::{RegionSink, RegionState, WindowHost};
use super::geometry::{MonitorInfo, PhysicalRegion};
use super::toolbar::{TOOLBAR_LABEL, TOOLBAR_WINDOW, ToolbarHost, ToolbarPlace};

pub const EVENT_CHANGED: &str = "region://changed";
const FRAME_LABEL: &str = "region-frame";
/// Frame border thickness in logical pixels; the frame sits *outside* the region
/// so it never covers the text being read.
pub(crate) const FRAME_BORDER: f64 = 3.0;

pub type OnSelectorClosed = Arc<dyn Fn() + Send + Sync>;

pub struct TauriWindowHost {
    app: AppHandle,
    open: Mutex<Vec<String>>,
    /// Labels are `selector-<generation>-<monitor index>` so a quick re-open
    /// never collides with a window whose close is still pending.
    generation: AtomicU64,
    on_closed: Arc<OnceLock<OnSelectorClosed>>,
}

impl TauriWindowHost {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            open: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            on_closed: Arc::new(OnceLock::new()),
        }
    }

    /// Called when a selector window is destroyed (also when closed from
    /// outside the app, e.g. Cmd+W / Alt+F4) so the controller can cancel.
    pub fn set_on_selector_closed(&self, f: OnSelectorClosed) {
        let _ = self.on_closed.set(f);
    }
}

/// Monitor index encoded in a selector label (`selector-<gen>-<index>`).
pub fn selector_index(label: &str) -> Option<usize> {
    label
        .strip_prefix("selector-")?
        .rsplit('-')
        .next()?
        .parse()
        .ok()
}

/// One window operation of [`place`], in the order it must run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PlaceStep {
    LogicalSize(f64, f64),
    LogicalPosition(f64, f64),
    PhysicalSize(u32, u32),
    PhysicalPosition(i32, i32),
}

/// Pure plan for [`place`]. The **size goes first**: AppKit keeps a window's
/// bottom-left corner fixed when it resizes, so setting the top-left position
/// first and the size afterwards slides the top edge by the height difference
/// (a new window is 800×600, so the frame/selector landed near the screen
/// centre — SPEC-001 AC-001-11 bug, 2026-11-21). On macOS, positions are
/// global points and Tauri converts physical values with the scale of the
/// window's *current* screen, so mixed-DPI setups need logical coordinates
/// computed with the target monitor's own scale (review fix).
pub(crate) fn place_steps(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
    macos: bool,
) -> [PlaceStep; 2] {
    if macos {
        [
            PlaceStep::LogicalSize(width as f64 / scale, height as f64 / scale),
            PlaceStep::LogicalPosition(x as f64 / scale, y as f64 / scale),
        ]
    } else {
        [
            PlaceStep::PhysicalSize(width, height),
            PlaceStep::PhysicalPosition(x, y),
        ]
    }
}

/// Places a window over a physical rectangle (see [`place_steps`]).
pub(crate) fn place(
    w: &WebviewWindow,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
) -> tauri::Result<()> {
    for step in place_steps(x, y, width, height, scale, cfg!(target_os = "macos")) {
        match step {
            PlaceStep::LogicalSize(w_, h) => w.set_size(LogicalSize::new(w_, h))?,
            PlaceStep::LogicalPosition(x, y) => w.set_position(LogicalPosition::new(x, y))?,
            PlaceStep::PhysicalSize(w_, h) => w.set_size(PhysicalSize::new(w_, h))?,
            PlaceStep::PhysicalPosition(x, y) => w.set_position(PhysicalPosition::new(x, y))?,
        }
    }
    Ok(())
}

fn monitor_id(name: &str, x: i32, y: i32) -> String {
    format!("{name}@{x},{y}")
}

pub(crate) fn list_monitors(app: &AppHandle) -> Vec<MonitorInfo> {
    let Ok(list) = app.available_monitors() else {
        return Vec::new();
    };
    list.iter()
        .enumerate()
        .map(|(i, m)| {
            let name = m
                .name()
                .cloned()
                .unwrap_or_else(|| format!("Display {}", i + 1));
            let p = m.position();
            let s = m.size();
            MonitorInfo {
                id: monitor_id(&name, p.x, p.y),
                name,
                x: p.x,
                y: p.y,
                width: s.width,
                height: s.height,
                scale_factor: m.scale_factor(),
            }
        })
        .collect()
}

/// The control bar window (SPEC-001 AC-001-58): created once, then moved.
pub struct TauriToolbarHost(pub AppHandle);

impl ToolbarHost for TauriToolbarHost {
    fn monitors(&self) -> Vec<MonitorInfo> {
        list_monitors(&self.0)
    }

    fn cursor(&self) -> Option<(f64, f64)> {
        self.0.cursor_position().ok().map(|p| (p.x, p.y))
    }

    fn show(&self, p: &ToolbarPlace) {
        let spec = TOOLBAR_WINDOW;
        let w = match self.0.get_webview_window(spec.label) {
            Some(w) => w,
            None => match WebviewWindowBuilder::new(
                &self.0,
                spec.label,
                WebviewUrl::App(spec.route.into()),
            )
            .title(crate::window_titles::window_title(
                &self.0,
                "window.region_controls",
            ))
            .decorations(spec.decorations)
            .transparent(spec.transparent)
            .always_on_top(spec.always_on_top)
            .skip_taskbar(spec.skip_taskbar)
            .resizable(spec.resizable)
            .shadow(spec.shadow)
            .focusable(spec.focusable)
            .focused(spec.focused)
            .visible(false)
            .build()
            {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("[region] cannot create toolbar window: {e}");
                    return;
                }
            },
        };
        super::non_activating::apply(&w, spec.activation);
        let _ = place(&w, p.x, p.y, p.width, p.height, p.scale_factor);
        let _ = w.set_ignore_cursor_events(spec.ignore_cursor_events);
        let _ = w.show(); // not focusable: the app in use keeps the focus
    }

    fn hide(&self) {
        if let Some(w) = self.0.get_webview_window(TOOLBAR_LABEL) {
            let _ = w.hide();
        }
    }
}

impl WindowHost for TauriWindowHost {
    fn monitors(&self) -> Vec<MonitorInfo> {
        list_monitors(&self.app)
    }

    fn open_selectors(&self, monitors: &[MonitorInfo]) -> Result<(), String> {
        let mut open = self.open.lock().unwrap_or_else(|p| p.into_inner());
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        for (i, m) in monitors.iter().enumerate() {
            let label = format!("selector-{generation}-{i}");
            let url = WebviewUrl::App(format!("selector?monitor={i}").into());
            let w = WebviewWindowBuilder::new(&self.app, &label, url)
                .title(crate::window_titles::window_title(
                    &self.app,
                    "window.selector",
                ))
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .shadow(false)
                .visible(false)
                .build()
                .map_err(|e| e.to_string())?;
            // Track it before anything else can fail, so it is always closed.
            open.push(label);
            let on_closed = self.on_closed.clone();
            w.on_window_event(move |e| {
                if let WindowEvent::Destroyed = e
                    && let Some(cb) = on_closed.get()
                {
                    cb();
                }
            });
            place(&w, m.x, m.y, m.width, m.height, m.scale_factor).map_err(|e| e.to_string())?;
            w.show().map_err(|e| e.to_string())?;
            // from the tray / another app we are not active, so
            // `set_focus` alone leaves the overlay without key focus (Esc dead).
            let w2 = w.clone();
            let _ = self.app.run_on_main_thread(move || {
                crate::region::focus::activate_self();
                let _ = w2.set_focus();
            });
        }
        Ok(())
    }

    fn close_selectors(&self) {
        let mut open = self.open.lock().unwrap_or_else(|p| p.into_inner());
        for label in open.drain(..) {
            if let Some(w) = self.app.get_webview_window(&label) {
                let _ = w.close();
            }
        }
    }

    fn hide_main(&self) {
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.hide();
        }
    }

    fn remember_foreground(&self) -> super::focus::FocusToken {
        super::focus::remember_foreground()
    }

    fn restore_foreground(&self, token: super::focus::FocusToken) {
        super::focus::restore_foreground(token);
    }

    fn show_main(&self) {
        // Like every other way of showing the window (SPEC-020): on macOS the
        // Dock icon comes back (AC-001-69).
        #[cfg(target_os = "macos")]
        {
            let app = self.app.clone();
            let _ = self.app.run_on_main_thread(move || {
                let _ = app.set_dock_visibility(true);
            });
        }
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }

    fn navigate_main(&self, path: &str) {
        let _ = self.app.emit_to(
            crate::tray::tauri_tray::MAIN_LABEL,
            crate::tray::tauri_tray::EVENT_NAVIGATE,
            path,
        );
    }

    fn toast_error(&self, code: &str) {
        crate::toast::emit(
            &self.app,
            &crate::toast::ToastPayload::new(crate::toast::ToastKind::Error, code),
        );
    }

    fn main_visible(&self) -> bool {
        self.app
            .get_webview_window("main")
            .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
            .unwrap_or(false)
    }

    fn show_frame(&self, r: &PhysicalRegion) {
        let pad = (FRAME_BORDER * r.scale_factor).ceil() as i32;
        let frame = match self.app.get_webview_window(FRAME_LABEL) {
            Some(w) => w,
            None => match WebviewWindowBuilder::new(
                &self.app,
                FRAME_LABEL,
                WebviewUrl::App("frame".into()),
            )
            .title(crate::window_titles::window_title(
                &self.app,
                "window.region_frame",
            ))
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .shadow(false)
            .focused(false)
            .visible(false)
            .build()
            {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("[region] cannot create frame window: {e}");
                    return;
                }
            },
        };
        let _ = place(
            &frame,
            r.x - pad,
            r.y - pad,
            r.width + 2 * pad as u32,
            r.height + 2 * pad as u32,
            r.scale_factor,
        );
        let _ = frame.set_ignore_cursor_events(true);
        let _ = frame.show();
    }

    fn hide_frame(&self) {
        if let Some(w) = self.app.get_webview_window(FRAME_LABEL) {
            let _ = w.close();
        }
    }
}

pub struct TauriRegionSink(pub AppHandle);

impl RegionSink for TauriRegionSink {
    fn changed(&self, state: &RegionState) {
        let _ = self.0.emit(EVENT_CHANGED, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_001_07_selector_label_maps_to_monitor_index() {
        assert_eq!(selector_index("selector-0-1"), Some(1));
        assert_eq!(selector_index("selector-12-0"), Some(0));
        assert_eq!(selector_index("main"), None);
        assert_eq!(selector_index("selector-x"), None);
    }

    #[test]
    fn ac_001_11_place_sets_size_before_position_so_macos_keeps_the_top_edge() {
        // Region 1527×306 at (1150, 693) on a 2× screen, frame padded by 6 px.
        let mac = place_steps(1144, 687, 1539, 318, 2.0, true);
        assert_eq!(
            mac,
            [
                PlaceStep::LogicalSize(769.5, 159.0),
                PlaceStep::LogicalPosition(572.0, 343.5),
            ]
        );
        let other = place_steps(-1920, 40, 800, 120, 1.25, false);
        assert_eq!(
            other,
            [
                PlaceStep::PhysicalSize(800, 120),
                PlaceStep::PhysicalPosition(-1920, 40),
            ]
        );
    }
}
