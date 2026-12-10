//! Real windows for the context button and its popup (SPEC-038): the Tauri
//! implementation of [`ContextButtonHost`] plus the event sink of the context
//! service.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use super::context_button::{
    BUTTON_LABEL, CONTEXT_BUTTON_WINDOW, CONTEXT_POPUP_WINDOW, ContextButtonController,
    ContextButtonHost, ContextWindowSpec, EVENT_FOCUS_PANEL, EVENT_POPUP_FLUSH, POPUP_LABEL,
};
use super::controller::WindowHost;
use super::focus::{self, FocusToken};
use super::geometry::MonitorInfo;
use super::tauri_host::{TauriWindowHost, list_monitors, place};
use super::toolbar::ToolbarPlace;
use crate::translate::context_service::{
    ContextChanged, ContextEvents, ContextFailure, EVENT_CONTEXT_CHANGED, EVENT_CONTEXT_FAILED,
    EVENT_POPUP_STATE, PopupState,
};

/// Sends `context://changed` / `context://failed` to every window (flags only).
pub struct TauriContextEvents(pub AppHandle);

impl ContextEvents for TauriContextEvents {
    fn changed(&self, payload: &ContextChanged) {
        let _ = self.0.emit(EVENT_CONTEXT_CHANGED, payload);
    }
    fn failed(&self, payload: &ContextFailure) {
        let _ = self.0.emit(EVENT_CONTEXT_FAILED, payload);
    }
    fn popup(&self, payload: &PopupState) {
        let _ = self.0.emit(EVENT_POPUP_STATE, payload);
    }
}

pub struct TauriContextButtonHost(pub AppHandle);

fn build(app: &AppHandle, spec: &ContextWindowSpec) -> tauri::Result<WebviewWindow> {
    let w = WebviewWindowBuilder::new(app, spec.label, WebviewUrl::App(spec.route.into()))
        .title(crate::window_titles::window_title(app, spec.title))
        .decorations(spec.decorations)
        .transparent(spec.transparent)
        .always_on_top(spec.always_on_top)
        .skip_taskbar(spec.skip_taskbar)
        .resizable(spec.resizable)
        .shadow(spec.shadow)
        .focusable(spec.focusable)
        .focused(spec.focused)
        .visible(false)
        .build()?;
    // Left out of screen captures where the OS can (macOS / Windows >= 10 2004).
    super::non_activating::apply(&w, spec.activation);
    let _ = w.set_content_protected(spec.content_protected);
    let _ = w.set_ignore_cursor_events(spec.ignore_cursor_events);
    Ok(w)
}

impl ContextButtonHost for TauriContextButtonHost {
    fn monitors(&self) -> Vec<MonitorInfo> {
        list_monitors(&self.0)
    }

    fn show(&self, p: &ToolbarPlace) {
        let w = match self.0.get_webview_window(BUTTON_LABEL) {
            Some(w) => w,
            None => match build(&self.0, &CONTEXT_BUTTON_WINDOW) {
                Ok(w) => w,
                Err(_) => {
                    eprintln!("[context] ctx_button_create_failed");
                    return;
                }
            },
        };
        let _ = place(&w, p.x, p.y, p.width, p.height, p.scale_factor);
        let _ = w.show(); // not focusable: the app in use keeps the focus
    }

    fn hide(&self) {
        if let Some(w) = self.0.get_webview_window(BUTTON_LABEL) {
            let _ = w.hide();
        }
    }

    fn open_popup(&self, p: &ToolbarPlace) -> Result<(), String> {
        if let Some(old) = self.0.get_webview_window(POPUP_LABEL) {
            let _ = old.destroy(); // a closed popup that was not destroyed yet
        }
        let w = build(&self.0, &CONTEXT_POPUP_WINDOW).map_err(|_| "create".to_string())?;
        let _ = place(&w, p.x, p.y, p.width, p.height, p.scale_factor);
        let app = self.0.clone();
        // Some window systems report a focus loss while the window is still
        // being shown: only a loss after the first gain closes the popup.
        let had_focus = Arc::new(AtomicBool::new(false));
        w.on_window_event(move |e| {
            if let WindowEvent::Focused(focused) = e {
                if *focused {
                    had_focus.store(true, Ordering::SeqCst);
                } else if had_focus.load(Ordering::SeqCst)
                    && let Some(ctl) = app.try_state::<Arc<ContextButtonController>>()
                {
                    ctl.request_close(true, false); // AC-038-44: the focus already went to another window
                }
            }
        });
        if w.show().is_err() {
            let _ = w.destroy(); // never leave a half-shown window behind
            return Err("show".to_string());
        }
        // Key window for typing, without activating the app (macOS: no set_focus).
        super::non_activating::make_key_without_activating(&w);
        tracing::debug!("ctx_popup_shown"); // time mark only (NFR-038-02)
        Ok(())
    }

    fn close_popup(&self) {
        if let Some(w) = self.0.get_webview_window(POPUP_LABEL) {
            let _ = w.hide();
        }
    }

    fn destroy_popup(&self) {
        if let Some(w) = self.0.get_webview_window(POPUP_LABEL) {
            let _ = w.destroy();
        }
    }

    fn popup_flush(&self) {
        let _ = self.0.emit_to(POPUP_LABEL, EVENT_POPUP_FLUSH, ());
    }

    fn show_main_context_panel(&self) {
        let host = TauriWindowHost::new(self.0.clone());
        host.show_main();
        host.navigate_main("/");
        let label = crate::tray::tauri_tray::MAIN_LABEL;
        let _ = self.0.emit_to(label, EVENT_FOCUS_PANEL, ());
    }

    fn remember_foreground(&self) -> FocusToken {
        focus::remember_foreground()
    }

    fn restore_foreground(&self, token: FocusToken) {
        focus::restore_foreground(token);
    }
}
