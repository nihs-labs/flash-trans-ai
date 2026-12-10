//! Remember which app had the focus before the context popup opened and give
//! it back when the popup closes (SPEC-038 AC-038-33, §6.7).
//! macOS: `NSWorkspace.frontmostApplication` → `activateWithOptions`.
//! Windows: `GetForegroundWindow` → `SetForegroundWindow`.
//! Linux: nothing (the window manager decides); the token is empty.

/// Opaque handle of the app that had the focus (`None` = unknown / not ours to give back).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FocusToken(pub Option<i64>);

#[cfg(target_os = "macos")]
mod imp {
    use super::FocusToken;
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    /// `NSApplicationActivateIgnoringOtherApps`.
    const ACTIVATE_IGNORING_OTHER_APPS: usize = 1 << 1;

    pub fn remember() -> FocusToken {
        let Some(workspace_class) = AnyClass::get(c"NSWorkspace") else {
            return FocusToken::default();
        };
        // SAFETY: plain Objective-C getters on AppKit singletons; every pointer
        // is checked for null before it is used.
        let pid = unsafe {
            let workspace: *mut AnyObject = msg_send![workspace_class, sharedWorkspace];
            if workspace.is_null() {
                return FocusToken::default();
            }
            let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
            if app.is_null() {
                return FocusToken::default();
            }
            let pid: i32 = msg_send![app, processIdentifier];
            pid
        };
        // Our own app (e.g. the main window) is not something to hand focus back to.
        if pid <= 0 || pid as u32 == std::process::id() {
            return FocusToken::default();
        }
        FocusToken(Some(i64::from(pid)))
    }

    pub fn activate_self() {
        let Some(class) = AnyClass::get(c"NSApplication") else {
            return;
        };
        // SAFETY: `sharedApplication` is a singleton getter (null-checked);
        // called on the main thread by the caller.
        unsafe {
            let app: *mut AnyObject = msg_send![class, sharedApplication];
            if !app.is_null() {
                let _: () = msg_send![app, activateIgnoringOtherApps: true];
            }
        }
    }

    pub fn restore(token: FocusToken) {
        let Some(pid) = token.0 else { return };
        // The popup does not activate our app, so the app is normally still the
        // front one: activating it again would only raise its other windows.
        if remember().0 == Some(pid) {
            return;
        }
        let Some(class) = AnyClass::get(c"NSRunningApplication") else {
            return;
        };
        // SAFETY: `runningApplicationWithProcessIdentifier:` returns nil when
        // the app has quit (checked); `activateWithOptions:` takes an NSUInteger.
        unsafe {
            let app: *mut AnyObject =
                msg_send![class, runningApplicationWithProcessIdentifier: pid as i32];
            if app.is_null() {
                return;
            }
            let _: bool = msg_send![app, activateWithOptions: ACTIVATE_IGNORING_OTHER_APPS];
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::FocusToken;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };

    pub fn remember() -> FocusToken {
        // SAFETY: no arguments; returns a window handle or null.
        let h = unsafe { GetForegroundWindow() };
        if h.0.is_null() {
            FocusToken::default()
        } else {
            let mut pid = 0u32;
            // SAFETY: `h` is a live handle or stale (call then just reports 0);
            // `pid` outlives the call.
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            // SAFETY: no arguments.
            let own = unsafe { GetCurrentProcessId() };
            super::token_unless_own(h.0 as isize as i64, pid, own)
        }
    }

    pub fn activate_self() {}

    pub fn restore(token: FocusToken) {
        let Some(raw) = token.0 else { return };
        let h = HWND(raw as isize as *mut core::ffi::c_void);
        // SAFETY: a stale handle only makes the call fail (return value ignored).
        let _ = unsafe { SetForegroundWindow(h) };
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::FocusToken;

    pub fn remember() -> FocusToken {
        FocusToken::default()
    }

    pub fn activate_self() {}

    pub fn restore(_token: FocusToken) {}
}

/// Our own windows are not something to hand focus back to (the main window
/// may be hidden by then): empty token when the owner is this process.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn token_unless_own(handle: i64, owner_pid: u32, own_pid: u32) -> FocusToken {
    if owner_pid == own_pid {
        FocusToken::default()
    } else {
        FocusToken(Some(handle))
    }
}

/// The app that has the focus right now (call before the popup takes it).
pub fn remember_foreground() -> FocusToken {
    imp::remember()
}

/// Makes our app the active one so a new window can take key focus (macOS,
/// main thread; no-op elsewhere).
pub fn activate_self() {
    imp::activate_self()
}

/// Gives the focus back to the app of `token` (no-op for an empty token).
pub fn restore_foreground(token: FocusToken) {
    imp::restore(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_001_65_own_process_window_gives_an_empty_token() {
        assert_eq!(token_unless_own(77, 10, 10), FocusToken::default());
        assert_eq!(token_unless_own(77, 11, 10), FocusToken(Some(77)));
    }

    #[test]
    fn ac_038_33_an_empty_token_restores_nothing_and_never_panics() {
        restore_foreground(FocusToken::default());
        // Asking for the foreground app must not panic on any OS (headless CI too).
        let _ = remember_foreground();
    }
}
