//! Real windows for the self-drawn tooltip (SPEC-001 AC-001-75..98): the Tauri
//! implementation of [`TooltipHost`]. Nothing here activates the app, focuses a
//! window or shows the main window (AC-001-81).

use std::sync::Arc;

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use super::context_button::BUTTON_LABEL;
use super::controller::RegionController;
use super::geometry::{MonitorInfo, PhysicalRegion};
use super::tauri_host::{list_monitors, place};
use super::toolbar::{TOOLBAR_LABEL, ToolbarPlace};
use super::tooltip::{
    EVENT_LEAVE, EVENT_POINTER, EVENT_TEXT, HostFuture, OwnerWindow, TOOLTIP_LABEL,
    TOOLTIP_MAX_WIDTH, TOOLTIP_WINDOW, TooltipHost, TooltipTracker,
};
use crate::float_window::FLOAT_LABEL;

/// Drawn tooltips are on for macOS only; Windows / Linux keep the native
/// tooltip of the WebView (Q23, AC-001-93).
pub const DRAWN_TOOLTIP_ENABLED: bool = cfg!(target_os = "macos");

#[derive(Serialize, Clone)]
struct PointerPayload<'a> {
    owner: &'a str,
    x: f64,
    y: f64,
}

#[derive(Serialize, Clone)]
struct LeavePayload<'a> {
    owner: &'a str,
}

#[derive(Serialize, Clone)]
struct TextPayload<'a> {
    seq: u64,
    text: &'a str,
}

pub struct TauriTooltipHost(pub AppHandle);

impl TauriTooltipHost {
    fn owner(&self, label: &str, can_be_key: bool) -> Option<OwnerWindow> {
        let w = self.0.get_webview_window(label)?;
        if !w.is_visible().unwrap_or(false) {
            return None;
        }
        let p = w.inner_position().ok()?;
        let s = w.inner_size().ok()?;
        Some(OwnerWindow {
            label: label.to_string(),
            x: p.x,
            y: p.y,
            width: s.width,
            height: s.height,
            scale_factor: w.scale_factor().unwrap_or(1.0),
            // The bar and the context button never become key; the float window can.
            key: can_be_key && w.is_focused().unwrap_or(false),
        })
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.0.get_webview_window(TOOLTIP_LABEL)
    }
}

impl TooltipHost for TauriTooltipHost {
    fn cursor(&self) -> Option<(f64, f64)> {
        self.0.cursor_position().ok().map(|p| (p.x, p.y))
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        list_monitors(&self.0)
    }

    fn owners(&self) -> Vec<OwnerWindow> {
        [
            (TOOLBAR_LABEL, false),
            (BUTTON_LABEL, false),
            (FLOAT_LABEL, true),
        ]
        .into_iter()
        .filter_map(|(label, can_be_key)| self.owner(label, can_be_key))
        .collect()
    }

    fn region(&self) -> Option<PhysicalRegion> {
        self.0
            .try_state::<Arc<RegionController>>()
            .and_then(|r| r.state().region)
    }

    fn region_active(&self) -> bool {
        // Read on every tick: a lock and three field reads, no clone of the region.
        self.0
            .try_state::<Arc<RegionController>>()
            .is_some_and(|r| r.tooltip_active())
    }

    fn window_exists(&self) -> bool {
        self.window().is_some()
    }

    fn build_hidden(&self) -> HostFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if self.window().is_some() {
                return Ok(());
            }
            let spec = TOOLTIP_WINDOW;
            let w =
                WebviewWindowBuilder::new(&self.0, spec.label, WebviewUrl::App(spec.route.into()))
                    .title(crate::window_titles::window_title(&self.0, spec.title_key))
                    .decorations(spec.decorations)
                    .transparent(spec.transparent)
                    .always_on_top(spec.always_on_top)
                    .skip_taskbar(spec.skip_taskbar)
                    .resizable(spec.resizable)
                    .shadow(spec.shadow)
                    .focusable(spec.focusable)
                    .focused(spec.focused)
                    // Wide enough for the longest tooltip, so the page lays text out
                    // the same before and after it is sized to fit.
                    .inner_size(TOOLTIP_MAX_WIDTH + 8.0, 80.0)
                    .visible(false)
                    .build()
                    .map_err(|e| e.to_string())?;
            let _ = w.set_content_protected(spec.content_protected);
            let _ = w.set_ignore_cursor_events(spec.ignore_cursor_events);
            let app = self.0.clone();
            w.on_window_event(move |e| {
                if let WindowEvent::Destroyed = e
                    && let Some(t) = app.try_state::<Arc<TooltipTracker>>()
                {
                    t.on_destroyed();
                }
            });
            Ok(())
        })
    }

    fn send_pointer(&self, owner: &str, x: f64, y: f64) {
        let _ = self
            .0
            .emit_to(owner, EVENT_POINTER, PointerPayload { owner, x, y });
    }

    fn send_leave(&self, owner: &str) {
        let _ = self.0.emit_to(owner, EVENT_LEAVE, LeavePayload { owner });
    }

    fn send_text(&self, seq: u64, text: &str) {
        let _ = self
            .0
            .emit_to(TOOLTIP_LABEL, EVENT_TEXT, TextPayload { seq, text });
    }

    fn place_and_show(&self, p: &ToolbarPlace) {
        if let Some(w) = self.window() {
            let _ = place(&w, p.x, p.y, p.width, p.height, p.scale_factor);
            let _ = w.show(); // not focusable, never activating: nothing else to do
        }
    }

    fn hide(&self) {
        if let Some(w) = self.window() {
            let _ = w.hide();
        }
    }

    fn destroy(&self) {
        if let Some(w) = self.window() {
            let _ = w.destroy();
        }
    }
}
