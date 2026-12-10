//! Screen Recording permission (SPEC-002 AC-09). Only macOS asks for it.

use std::path::Path;

use serde::Serialize;

use crate::region::WindowHost;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionStatus {
    Granted,
    Denied,
}

pub trait Permission: Send + Sync {
    fn status(&self) -> PermissionStatus;
    /// Shows the OS prompt (first time) and opens the settings page.
    fn open_settings(&self);
}

pub struct OsPermission;

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

impl Permission for OsPermission {
    fn status(&self) -> PermissionStatus {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: plain CoreGraphics query without arguments.
            if unsafe { CGPreflightScreenCaptureAccess() } {
                PermissionStatus::Granted
            } else {
                PermissionStatus::Denied
            }
        }
        #[cfg(not(target_os = "macos"))]
        PermissionStatus::Granted
    }

    fn open_settings(&self) {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: registers the app for the permission and shows the prompt once.
            unsafe { CGRequestScreenCaptureAccess() };
            let _ = std::process::Command::new("open")
                .arg(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
                )
                .spawn();
        }
    }
}

/// True for a debug build whose executable is not inside `*.app/Contents/MacOS/`
/// (`pnpm tauri dev`): macOS then grants Screen Recording to the terminal app
/// that launched it, not to FlashTransAI (SPEC-002 AC-002-20).
pub fn is_unbundled_dev(debug_assertions: bool, exe: &Path) -> bool {
    if !debug_assertions {
        return false;
    }
    let comps: Vec<_> = exe
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let in_bundle = comps.windows(3).any(|w| {
        w[0].to_ascii_lowercase().ends_with(".app") && w[1] == "Contents" && w[2] == "MacOS"
    });
    !in_bundle
}

/// [`is_unbundled_dev`] for the running process.
pub fn running_unbundled_dev() -> bool {
    std::env::current_exe()
        .map(|exe| is_unbundled_dev(cfg!(debug_assertions), &exe))
        .unwrap_or(false)
}

/// Event the main window listens to: show the permission guide (AC-002-22).
pub const EVENT_REQUIRED: &str = "permission://required";
/// `StartError::reason` of a start refused for lack of permission.
pub const DENIED_REASON: &str = "permission_denied";

/// A start from the shortcut / tray was refused with `reason`. For
/// `permission_denied` the main window is shown (and focused) and `show_guide`
/// asks it to open the Translate page with the guide; returns `true` then, so
/// the caller sends no other notice (the window is visible).
pub fn route_start_failure(host: &dyn WindowHost, reason: &str, show_guide: impl FnOnce()) -> bool {
    if reason != DENIED_REASON {
        return false;
    }
    host.show_main();
    show_guide();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{MonitorInfo, PhysicalRegion};
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[test]
    fn ac_002_20_unbundled_dev_only_for_debug_outside_app_bundle() {
        let dev = PathBuf::from("/opt/x/FlashTransAI/client/src-tauri/target/debug/flashtrans");
        let app = PathBuf::from("/Applications/FlashTransAI.app/Contents/MacOS/FlashTransAI");
        assert!(is_unbundled_dev(true, &dev));
        assert!(!is_unbundled_dev(false, &app));
        assert!(!is_unbundled_dev(true, &app)); // debug build inside a .app
        assert!(!is_unbundled_dev(false, &dev));
    }

    #[derive(Default)]
    struct Host(Mutex<Vec<&'static str>>);
    impl WindowHost for Host {
        fn monitors(&self) -> Vec<MonitorInfo> {
            vec![]
        }
        fn open_selectors(&self, _: &[MonitorInfo]) -> Result<(), String> {
            Ok(())
        }
        fn close_selectors(&self) {}
        fn hide_main(&self) {}
        fn show_main(&self) {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push("show_main");
        }
        fn main_visible(&self) -> bool {
            true
        }
        fn show_frame(&self, _: &PhysicalRegion) {}
        fn hide_frame(&self) {}
    }

    #[test]
    fn ac_002_22_permission_denied_shows_main_window_and_guide() {
        let host = Host::default();
        let mut guide = 0;
        assert!(route_start_failure(&host, "permission_denied", || guide += 1));
        assert_eq!(guide, 1);
        assert_eq!(*host.0.lock().unwrap(), ["show_main"]);
    }

    #[test]
    fn ac_002_22_other_reasons_are_left_to_the_generic_path() {
        let host = Host::default();
        assert!(!route_start_failure(&host, "no_region", || panic!(
            "no guide"
        )));
        assert!(host.0.lock().unwrap().is_empty());
        assert_eq!(EVENT_REQUIRED, "permission://required");
    }
}
