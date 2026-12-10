//! "Khởi động lại FlashTransAI" (SPEC-002 AC-002-13..17): macOS only applies a
//! newly granted Screen Recording permission to a new process.
//!
//! The shutdown sequence is shared with a full quit (SPEC-020 AC-020-07): the
//! services are stopped through [`crate::tray::Background::on_exit`].
//!
//! Single instance (SPEC-020 AC-020-11): called from a thread other than the
//! main one, `AppHandle::restart()` marks `restart_on_exit` and calls
//! `request_exit(RESTART_EXIT_CODE)`; the new process is spawned and the
//! single-instance lock (socket file) is released when the event loop reaches
//! `RunEvent::Exit`. This ordering is only verified by hand (see
//! `tests/manual/SPEC-002-005-translation-flow.md`, AC-002-17).

use std::sync::Arc;

use tauri::AppHandle;

use crate::pipeline_commands::Translation;
use crate::tray::Background;

/// The steps of a restart, in the order [`run`] calls them.
pub trait Restarter: Send + Sync {
    /// Stops the capture loop.
    fn stop_capture(&self);
    /// Writes pending settings / region to disk.
    fn flush_state(&self);
    /// Stops `llama-server` and the helper windows, as on quit.
    fn stop_services(&self);
    /// Starts the new process and leaves.
    fn restart(&self);
}

/// Runs every step, none skipped (AC-002-15).
pub fn run(r: &dyn Restarter) {
    r.stop_capture();
    r.flush_state();
    r.stop_services();
    r.restart();
}

pub struct TauriRestarter {
    pub app: AppHandle,
    pub translation: Arc<Translation>,
    pub background: Arc<Background>,
}

impl Restarter for TauriRestarter {
    fn stop_capture(&self) {
        self.translation.pause();
    }
    fn flush_state(&self) {
        // Settings and the region are written to disk (temp file + rename) at
        // every change, so nothing is pending; kept as a step so the sequence
        // stays complete if writes ever become deferred.
    }
    fn stop_services(&self) {
        self.background.on_exit();
    }
    fn restart(&self) {
        self.app.restart();
    }
}

#[tauri::command]
pub async fn app_restart(
    app: AppHandle,
    translation: tauri::State<'_, Arc<Translation>>,
    background: tauri::State<'_, Arc<Background>>,
) -> Result<(), String> {
    let r = TauriRestarter {
        app,
        translation: translation.inner().clone(),
        background: background.inner().clone(),
    };
    // Off the async worker: killing the sidecar blocks briefly.
    tauri::async_runtime::spawn_blocking(move || run(&r))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use crate::region::{
        MonitorInfo, PhysicalRegion, RegionController, RegionSink, RegionState, RegionStatus,
        WindowHost,
    };
    use crate::settings::shortcut::{ShortcutAction, ShortcutHost};
    use crate::settings::{SettingsSink, SettingsStore};

    #[derive(Default)]
    struct Log(Mutex<Vec<&'static str>>);
    impl Log {
        fn push(&self, s: &'static str) {
            self.0.lock().unwrap_or_else(|p| p.into_inner()).push(s);
        }
        fn get(&self) -> Vec<&'static str> {
            self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
        }
    }
    impl Restarter for Log {
        fn stop_capture(&self) {
            self.push("stop_capture");
        }
        fn flush_state(&self) {
            self.push("flush_state");
        }
        fn stop_services(&self) {
            self.push("stop_services");
        }
        fn restart(&self) {
            self.push("restart");
        }
    }

    #[test]
    fn ac_002_15_restart_runs_every_step_in_order() {
        let log = Log::default();
        run(&log);
        assert_eq!(
            log.get(),
            ["stop_capture", "flush_state", "stop_services", "restart"]
        );
    }

    struct Host;
    impl WindowHost for Host {
        fn monitors(&self) -> Vec<MonitorInfo> {
            vec![MonitorInfo {
                id: "m1".into(),
                name: "Main".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale_factor: 1.0,
            }]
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
    struct NoSink;
    impl RegionSink for NoSink {
        fn changed(&self, _: &RegionState) {}
    }
    impl SettingsSink for NoSink {
        fn changed(&self, _: &crate::settings::model::Settings) {}
    }
    impl ShortcutHost for NoSink {
        fn register(&self, _: ShortcutAction, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn unregister(&self, _: &str) {}
    }

    #[test]
    fn ac_002_16_region_and_settings_files_identical_after_restart() {
        let dir = tempfile::TempDir::new().expect("tmp");
        let (region_path, settings_path) = (
            dir.path().join("region.json"),
            dir.path().join("settings.json"),
        );
        let open = || {
            (
                RegionController::open(&region_path, Arc::new(Host), Arc::new(NoSink)),
                SettingsStore::open(&settings_path, 4, Arc::new(NoSink), Arc::new(NoSink)),
            )
        };
        let (region, settings) = open();
        region
            .apply(PhysicalRegion {
                x: 100,
                y: 800,
                width: 900,
                height: 120,
                monitor_id: "m1".into(),
                monitor_name: "Main".into(),
                scale_factor: 1.0,
            })
            .expect("apply region");
        settings
            .update(&serde_json::json!({"realtime": {"capture_fps": 5}}))
            .expect("update settings");
        let before = (
            std::fs::read(&region_path).expect("region file"),
            std::fs::read(&settings_path).expect("settings file"),
        );

        run(&Log::default()); // the shutdown sequence
        drop((region, settings));
        let (region, settings) = open(); // the new process

        assert_eq!(std::fs::read(&region_path).expect("region file"), before.0);
        assert_eq!(
            std::fs::read(&settings_path).expect("settings file"),
            before.1
        );
        assert_eq!(region.state().status, RegionStatus::Valid);
        assert_eq!(settings.get().realtime.capture_fps, 5);
    }
}
