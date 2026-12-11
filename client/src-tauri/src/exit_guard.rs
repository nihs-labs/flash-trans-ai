//! Makes "Quit" end the process on Windows.
//!
//! Seen on Windows 11 x64 with 0.1.0-rc.3: after Quit the `flashtrans-ai.exe`
//! process stayed in Task Manager, so the next launch only handed its arguments
//! to that stuck instance (single-instance plugin) and nothing showed up.
//! Where it blocks is not known yet (suspect: ONNX Runtime tearing down its
//! global state while the process exits). Two guards, Windows only:
//!
//! 1. [`arm_quit_watchdog`]: Quit starts a thread that ends the process after
//!    [`QUIT_DEADLINE`] if the normal shutdown is still running by then.
//! 2. [`finish_exit`]: at `RunEvent::Exit`, after the app's own cleanup (llama
//!    processes stopped, windows closed, settings already on disk) and Tauri's
//!    `cleanup_before_exit`, the process ends at once instead of running static
//!    destructors. Not for a restart: Tauri spawns the new process after this event.
//!
//! What is lost: entries still queued in the history writer / translation disk
//! cache threads, exactly as with the normal `ExitProcess` (which also kills
//! those threads); SQLite WAL keeps both files consistent. Not covered: the
//! updater on Windows ends the process itself (`std::process::exit`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Longest time Quit may take before the process is ended.
pub const QUIT_DEADLINE: Duration = Duration::from_secs(8);

/// Ends the process now with exit code 0, skipping static destructors.
pub type Terminator = fn();

/// Starts the watchdog thread: `terminate` runs after `deadline` unless the
/// process has ended before. Returns `false` when the thread could not start.
pub fn spawn_watchdog(deadline: Duration, terminate: Terminator) -> bool {
    std::thread::Builder::new()
        .name("quit-watchdog".into())
        .spawn(move || {
            std::thread::sleep(deadline);
            eprintln!("[exit] shutdown still running after {deadline:?}: ending the process");
            terminate();
        })
        .is_ok()
}

/// Windows: arm the watchdog for a Quit. Other platforms: nothing.
pub fn arm_quit_watchdog() {
    if cfg!(windows) {
        spawn_watchdog(QUIT_DEADLINE, terminate_now);
    }
}

static RESTARTING: AtomicBool = AtomicBool::new(false);

/// `RunEvent::ExitRequested` with this code: a restart (`AppHandle::restart` from
/// another thread). Tauri spawns the new process only after `RunEvent::Exit`,
/// so [`finish_exit`] must let that exit run normally.
pub fn note_exit_requested(code: Option<i32>) {
    if is_restart(code) {
        RESTARTING.store(true, Ordering::SeqCst);
    }
}

/// Is this `ExitRequested` code Tauri's restart?
pub fn is_restart(code: Option<i32>) -> bool {
    code == Some(tauri::RESTART_EXIT_CODE)
}

/// Should [`finish_exit`] end the process (Windows, not a restart)?
pub fn ends_process(windows: bool, restarting: bool) -> bool {
    windows && !restarting
}

/// Windows, not a restart: the app's cleanup for `RunEvent::Exit` is done; run
/// Tauri's own cleanup (tray icons) and end the process. Otherwise nothing.
pub fn finish_exit<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if ends_process(cfg!(windows), RESTARTING.load(Ordering::SeqCst)) {
        app.cleanup_before_exit();
        terminate_now();
    }
}

#[cfg(windows)]
fn terminate_now() {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: the pseudo handle of the current process is always valid.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

#[cfg(not(windows))]
fn terminate_now() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn fake_terminate() {
        CALLS.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn quit_watchdog_ends_the_process_after_the_deadline_only() {
        let start = Instant::now();
        assert!(spawn_watchdog(Duration::from_millis(1000), fake_terminate));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(CALLS.load(Ordering::SeqCst), 0, "not before the deadline");
        while CALLS.load(Ordering::SeqCst) == 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "watchdog never fired"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(start.elapsed() >= Duration::from_millis(1000));
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "fires exactly once");
    }

    #[test]
    fn exit_ends_the_process_on_windows_unless_restarting() {
        assert!(ends_process(true, false));
        assert!(
            !ends_process(true, true),
            "a restart must reach Tauri's respawn"
        );
        assert!(!ends_process(false, false), "macOS / Linux exit normally");
    }

    #[test]
    fn only_the_restart_code_counts_as_a_restart() {
        assert!(is_restart(Some(tauri::RESTART_EXIT_CODE)));
        assert!(!is_restart(Some(0)), "Quit / app_quit");
        assert!(!is_restart(None), "last window closed");
    }
}
