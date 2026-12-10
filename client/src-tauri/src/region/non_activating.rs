//! Windows over the frame that must never bring the app (and with it the main
//! window) to the front (SPEC-038 AC-038-13, SPEC-001 AC-001-38/39/62..68).
//!
//! macOS: a click on an ordinary `NSWindow` activates the whole app, and
//! activating the app raises *every* window of it — including the main window
//! that sits behind the app in use. `focusable(false)` only stops the window
//! from becoming key; it does not stop the activation. The fix is the
//! "non-activating" behaviour (what `NSWindowStyleMaskNonactivatingPanel`
//! gives an `NSPanel`): the window takes clicks and, when it can become key
//! (the context popup), keyboard input, while the app stays inactive. It is set
//! with `_setPreventsActivation:`, which `NSWindow` itself implements (sent only
//! when `respondsToSelector:` says so; no extra crate, no change of class, so
//! Tao's own window class and its state stay untouched).
//! The popup must also be made key *without* `set_focus()`: Tao's `set_focus`
//! ends with `NSApp.activateIgnoringOtherApps(true)`.
//! Windows: activating one window never raises the other windows of the
//! process, and Tao already gives every `focusable(false)` window
//! `WS_EX_NOACTIVATE`, so nothing more is needed. Linux: the window manager
//! decides; there is no standard API, nothing is done.

use tauri::WebviewWindow;

/// What a frame-side window asks of the OS (decided by the window spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    /// Clicks (and keys, if the window can be key) reach the window; the app
    /// is never activated by it.
    Never,
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Sel};
    use tauri::WebviewWindow;

    /// Runs `f` on the main thread with the `NSWindow` of `w` (never null).
    fn with_ns_window(w: &WebviewWindow, f: impl FnOnce(*mut AnyObject) + Send + 'static) {
        let Ok(ptr) = w.ns_window() else { return };
        let addr = ptr as usize;
        let _ = w.run_on_main_thread(move || {
            let obj = addr as *mut AnyObject;
            if !obj.is_null() {
                f(obj);
            }
        });
    }

    pub fn prevent_activation(w: &WebviewWindow) {
        with_ns_window(w, |win| {
            let sel = Sel::register(c"_setPreventsActivation:");
            // SAFETY: `win` is the live NSWindow of this webview window, used on
            // the main thread; the selector is only sent when it responds to it.
            unsafe {
                let ok: bool = msg_send![win, respondsToSelector: sel];
                if ok {
                    let _: () = msg_send![win, _setPreventsActivation: true];
                }
            }
        });
    }

    pub fn make_key(w: &WebviewWindow) {
        with_ns_window(w, |win| {
            // SAFETY: plain NSWindow method on the main thread; unlike Tao's
            // `set_focus` it does not activate the app.
            unsafe {
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _: () = msg_send![win, makeKeyAndOrderFront: nil];
            }
        });
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use tauri::WebviewWindow;

    pub fn prevent_activation(_w: &WebviewWindow) {}

    pub fn make_key(w: &WebviewWindow) {
        let _ = w.set_focus();
    }
}

/// Applies `activation` to a freshly built window (call before showing it).
pub fn apply(w: &WebviewWindow, activation: Activation) {
    match activation {
        Activation::Never => imp::prevent_activation(w),
    }
}

/// Makes `w` the key window (keyboard input) without activating the app on
/// macOS; elsewhere the usual `set_focus`.
pub fn make_key_without_activating(w: &WebviewWindow) {
    imp::make_key(w);
}
