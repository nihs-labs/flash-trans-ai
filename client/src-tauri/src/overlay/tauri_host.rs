//! Real overlay window `region-overlay` (SPEC-007 AC-007-01, ADR-003).

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use super::{OVERLAY_LABEL, OverlayHost, OverlayWindowSpec};
use crate::region::tauri_host::place;

pub struct TauriOverlayHost(pub AppHandle);

impl OverlayHost for TauriOverlayHost {
    fn show(&self, spec: &OverlayWindowSpec) {
        let w = match self.0.get_webview_window(spec.label) {
            Some(w) => w,
            None => match WebviewWindowBuilder::new(
                &self.0,
                spec.label,
                WebviewUrl::App("overlay".into()),
            )
            .title(crate::window_titles::window_title(
                &self.0,
                "window.overlay",
            ))
            .decorations(spec.decorations)
            .transparent(spec.transparent)
            .always_on_top(spec.always_on_top)
            .skip_taskbar(spec.skip_taskbar)
            .focused(spec.focused)
            // Never take focus from the game / player, also on every re-show
            // (Windows `SW_SHOW`, macOS `makeKeyAndOrderFront`).
            .focusable(spec.focused)
            .resizable(false)
            .shadow(false)
            .visible(false)
            .build()
            {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("[overlay] cannot create window: {e}");
                    return;
                }
            },
        };
        let _ = place(
            &w,
            spec.x,
            spec.y,
            spec.width,
            spec.height,
            spec.scale_factor,
        );
        let _ = w.set_ignore_cursor_events(spec.ignore_cursor_events);
        let _ = w.set_content_protected(spec.content_protected);
        let _ = w.show();
    }

    fn hide(&self) {
        if let Some(w) = self.0.get_webview_window(OVERLAY_LABEL) {
            let _ = w.hide();
        }
    }

    fn set_capture_hidden(&self, hidden: bool) {
        if let Some(w) = self.0.get_webview_window(OVERLAY_LABEL) {
            let _ = if hidden { w.hide() } else { w.show() };
        }
    }
}
