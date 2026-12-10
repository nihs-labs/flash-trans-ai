//! Tauri adapters for SPEC-020: the tray icon, the window / Dock / notification
//! operations, the autostart commands and the event wiring.

use std::sync::Arc;

use serde::Serialize;
use tauri::image::Image;
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, State};
use tauri_plugin_autostart::ManagerExt as _;

use super::{
    AppOps, Background, FileNotice, MenuAction, MenuEntry, Platform, TrayController, TrayHost,
    TraySnapshot, TraySource, TrayState, icons,
};
use crate::i18n::tr;
use crate::models::{ModelKind, ModelStore};
use crate::pipeline_commands::Translation;
use crate::region::RegionController;
use crate::settings::{SettingsStore, ShortcutAction};
use crate::update::UpdateChecker;
use crate::{model_commands, pipeline_commands, region, settings_commands, update_commands};

pub const TRAY_ID: &str = "main";
pub const MAIN_LABEL: &str = "main";
/// The main window listens for this to switch page (payload = route).
pub const EVENT_NAVIGATE: &str = "tray://navigate";

/// AC-020-09: the OS entry wins over the stored flag. `Some(v)` = the stored
/// flag must become `v`.
pub fn reconcile_autostart(stored: bool, os: bool) -> Option<bool> {
    (stored != os).then_some(os)
}

// ------------------------------------------------------------------- host

pub struct TauriTray(pub AppHandle);

impl TrayHost for TauriTray {
    fn set_icon(&self, state: TrayState, template: bool) {
        let app = self.0.clone();
        let raster = icons::render(state, template);
        // Tray / menu objects belong to the main thread on macOS.
        let _ = self.0.clone().run_on_main_thread(move || {
            if let Some(tray) = app.tray_by_id(TRAY_ID) {
                let img = Image::new_owned(raster.rgba, icons::SIZE, icons::SIZE);
                let _ = tray.set_icon(Some(img));
                let _ = tray.set_icon_as_template(template);
            }
        });
    }

    fn set_tooltip(&self, text: &str) {
        let (app, text) = (self.0.clone(), text.to_string());
        let _ = self.0.clone().run_on_main_thread(move || {
            if let Some(tray) = app.tray_by_id(TRAY_ID) {
                let _ = tray.set_tooltip(Some(text));
            }
        });
    }

    fn set_menu(&self, menu: &[MenuEntry]) {
        let (app, menu) = (self.0.clone(), menu.to_vec());
        let _ = self.0.clone().run_on_main_thread(move || {
            if let (Some(tray), Ok(m)) = (app.tray_by_id(TRAY_ID), to_native_menu(&app, &menu)) {
                let _ = tray.set_menu(Some(m));
            }
        });
    }
}

fn to_native_menu(app: &AppHandle, entries: &[MenuEntry]) -> tauri::Result<Menu<tauri::Wry>> {
    let mut b = MenuBuilder::new(app);
    for e in entries {
        match e {
            MenuEntry::Action {
                action,
                label,
                enabled,
            } => {
                b = b.item(
                    &MenuItemBuilder::with_id(action.id(), label)
                        .enabled(*enabled)
                        .build(app)?,
                );
            }
            MenuEntry::Check {
                action,
                label,
                checked,
                enabled,
            } => {
                b = b.item(
                    &CheckMenuItemBuilder::with_id(action.id(), label)
                        .checked(*checked)
                        .enabled(*enabled)
                        .build(app)?,
                );
            }
            MenuEntry::Info(text) => {
                b = b.item(&MenuItemBuilder::new(text).enabled(false).build(app)?);
            }
            MenuEntry::Separator => b = b.separator(),
        }
    }
    b.build()
}

/// Creates the tray icon. Returns `Err` when the system has none (AC-020-13).
fn build_tray(
    app: &AppHandle,
    bg: Arc<Background>,
    platform: Platform,
) -> tauri::Result<tauri::tray::TrayIcon> {
    let raster = icons::render(TrayState::Idle, platform.mac);
    let bg_menu = bg.clone();
    let bg_click = bg;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::new_owned(raster.rgba, icons::SIZE, icons::SIZE))
        .icon_as_template(platform.mac)
        .tooltip("FlashTransAI")
        // Windows: left click toggles the window, right click opens the menu.
        .show_menu_on_left_click(!platform.windows)
        .on_menu_event(move |_app, event| {
            if let Some(action) = MenuAction::from_id(event.id().as_ref()) {
                bg_menu.perform(action);
            }
        })
        .on_tray_icon_event(move |_tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                bg_click.on_tray_left_click();
            }
        });
    if let Ok(empty) = MenuBuilder::new(app).build() {
        builder = builder.menu(&empty);
    }
    builder.build(app)
}

// -------------------------------------------------------------------- ops

pub struct TauriAppOps {
    pub app: AppHandle,
    pub translation: Arc<Translation>,
    pub region: Arc<RegionController>,
}

impl TauriAppOps {
    fn main(&self) -> Option<tauri::WebviewWindow> {
        self.app.get_webview_window(MAIN_LABEL)
    }
}

impl AppOps for TauriAppOps {
    fn show_main(&self) {
        // Replay only when the window was hidden: a visible page already has it.
        let was_visible = self.main_visible();
        if let Some(w) = self.main() {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        // SPEC-025 AC-025-20: an error that is still there shows as a toast.
        if !was_visible {
            crate::toast::replay_pipeline_error(&self.app, &self.translation.pipeline.state());
        }
    }

    fn hide_main(&self) {
        if let Some(w) = self.main() {
            let _ = w.hide();
        }
    }

    fn main_visible(&self) -> bool {
        self.main()
            .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
            .unwrap_or(false)
    }

    fn open_settings(&self) {
        let _ = self.app.emit_to(MAIN_LABEL, EVENT_NAVIGATE, "/settings");
    }

    fn select_region(&self) {
        // Window creation must not run on the menu callback's thread.
        let region = self.region.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = region.start() {
                eprintln!("[region] {e}");
            }
        });
    }

    fn toggle_frame(&self) {
        let region = self.region.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = region.toggle_frame() {
                eprintln!("[region] {e}");
            }
        });
    }

    fn clear_region(&self) {
        let region = self.region.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = region.clear_if_set() {
                eprintln!("[region] {e}");
            }
        });
    }

    fn toggle_translate(&self) {
        let (t, app) = (self.translation.clone(), self.app.clone());
        tauri::async_runtime::spawn(async move { t.toggle(&app) });
    }

    fn hold_translation(&self) {
        let (t, app) = (self.translation.clone(), self.app.clone());
        tauri::async_runtime::spawn(async move { t.toggle_hold(&app) });
    }

    fn toggle_ocr_only(&self) {
        let (t, app) = (self.translation.clone(), self.app.clone());
        tauri::async_runtime::spawn(async move { t.toggle_ocr_only(&app) });
    }

    fn show_float(&self) {
        let (t, app) = (self.translation.clone(), self.app.clone());
        tauri::async_runtime::spawn(async move { t.show_float(&app) });
    }

    fn copy(&self, kind: crate::copy::CopyKind) {
        // Clipboard + notification off the menu callback's thread.
        if let Some(svc) = crate::copy::service(&self.app) {
            tauri::async_runtime::spawn(async move {
                svc.run(kind);
            });
        }
    }

    fn set_dock_visible(&self, visible: bool) {
        #[cfg(target_os = "macos")]
        {
            let app = self.app.clone();
            let _ = self.app.run_on_main_thread(move || {
                let _ = app.set_dock_visibility(visible);
            });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = visible;
    }

    fn notify_background(&self) {
        let lang = self
            .app
            .state::<SettingsStore>()
            .get()
            .appearance
            .ui_language;
        let place = tr(
            lang,
            if cfg!(target_os = "macos") {
                "notify.place_menu_bar"
            } else {
                "notify.place_tray"
            },
            &[],
        );
        let body = tr(lang, "notify.background", &[("place", &place)]);
        if let Err(e) = crate::sysnotify::show(&self.app, "FlashTransAI", &body) {
            eprintln!("[tray] system notification unavailable: {e}");
        }
    }

    fn shutdown_services(&self) {
        // Idempotent: runs from "Thoát" and again on `RunEvent::Exit`.
        self.translation.pause();
        self.translation.engine.sidecar().shutdown();
        // The explanation process too (SPEC-045): no llama-server is left behind.
        if let Some(h) = self
            .app
            .try_state::<std::sync::Arc<crate::translate::explainer::ExplainerHost>>()
        {
            h.shutdown();
        }
        self.translation.float.close();
        self.translation.overlay.hide();
        // AppKit status items may only be removed (dropped) on the main thread;
        // the restart path (SPEC-002 AC-002-15) runs this from a worker thread
        // and dropping the tray there aborts the process (SIGTRAP in
        // `-[NSStatusBar _removeStatusItem:]`).
        if is_main_thread() {
            let _ = self.app.remove_tray_by_id(TRAY_ID);
        } else {
            let app = self.app.clone();
            let _ = self.app.run_on_main_thread(move || {
                let _ = app.remove_tray_by_id(TRAY_ID);
            });
        }
    }

    fn exit(&self) {
        // Killing the sidecar and closing windows must not block the UI thread
        // (this runs from menu / window-event callbacks).
        let (app, t) = (self.app.clone(), self.translation.clone());
        tauri::async_runtime::spawn(async move {
            t.pause();
            t.engine.sidecar().shutdown();
            t.float.close();
            t.overlay.hide();
            app.exit(0);
        });
    }
}

// ----------------------------------------------------------------- source

pub struct AppConfig(pub AppHandle);

impl super::BackgroundConfig for AppConfig {
    fn background(&self) -> crate::settings::model::BackgroundSettings {
        self.0.state::<SettingsStore>().get().background
    }
}

pub struct AppTraySource {
    pub app: AppHandle,
    pub translation: Arc<Translation>,
    pub models: ModelStore,
    pub checker: Arc<UpdateChecker>,
    pub region: Arc<RegionController>,
}

impl TraySource for AppTraySource {
    fn snapshot(&self) -> TraySnapshot {
        let store = self.app.state::<SettingsStore>();
        let s = store.get();
        // AC-020-19: the keys really registered, not the stored text.
        let accel = |a| store.registered(a).unwrap_or_default();
        let copy = crate::copy::service(&self.app)
            .map(|c| c.latest().availability())
            .unwrap_or_default();
        TraySnapshot {
            pipeline: self.translation.pipeline.state(),
            lang: s.appearance.ui_language,
            update_required: super::update_required(&self.checker.view()),
            display: s.effective_display(),
            float_window: s.overlay.float_window,
            model: self
                .models
                .active_installed(ModelKind::Translate)
                .map(|(e, _)| e.name),
            select_region_accel: s.shortcuts.select_region,
            toggle_accel: s.shortcuts.toggle_translate,
            can_hold: copy.source,
            hold_accel: accel(ShortcutAction::HoldTranslation),
            ocr_only: s.translate.ocr_only,
            ocr_only_accel: accel(ShortcutAction::ToggleOcrOnly),
            region: self.region.state(),
            toggle_frame_accel: accel(ShortcutAction::ToggleFrame),
            clear_region_accel: accel(ShortcutAction::ClearRegion),
            copy,
            copy_source_accel: accel(ShortcutAction::CopySource),
            copy_translation_accel: accel(ShortcutAction::CopyTranslation),
        }
    }
}

// ----------------------------------------------------------------- wiring

/// Creates the tray (or notes that the system has none), shows / hides the
/// main window for this launch and starts following the app state.
pub fn install(
    app: &AppHandle,
    data_dir: &std::path::Path,
    translation: Arc<Translation>,
    models: ModelStore,
    checker: Arc<UpdateChecker>,
    region: Arc<RegionController>,
) {
    let platform = Platform::current();
    let ops = Arc::new(TauriAppOps {
        app: app.clone(),
        translation: translation.clone(),
        region: region.clone(),
    });
    let bg = Arc::new(Background::new(
        ops,
        Arc::new(AppConfig(app.clone())),
        Arc::new(FileNotice(
            data_dir.join("settings").join("background-notice.json"),
        )),
        platform,
    ));
    app.manage(bg.clone());

    let args: Vec<String> = std::env::args().collect();
    let update_required = super::update_required(&checker.view());
    match build_tray(app, bg.clone(), platform) {
        Ok(_) => bg.set_tray_available(true),
        Err(e) => eprintln!("[tray] no tray icon on this system: {e}"),
    }

    let controller = Arc::new(TrayController::new(
        Arc::new(TauriTray(app.clone())),
        Arc::new(AppTraySource {
            app: app.clone(),
            translation,
            models,
            checker,
            region,
        }),
        platform,
    ));
    if bg.tray_available() {
        controller.refresh();
        // AC-020-29: the copy items follow the flags, not the chunks.
        if let Some(svc) = crate::copy::service(app) {
            tauri::async_runtime::spawn(super::follow_copy_availability(
                svc.latest().subscribe(),
                controller.clone(),
            ));
        }
        for event in [
            pipeline_commands::EVENT_STATE,
            region::tauri_host::EVENT_CHANGED,
            settings_commands::EVENT_CHANGED,
            update_commands::EVENT_STATUS,
            model_commands::EVENT_STATE,
            model_commands::EVENT_CATALOG,
        ] {
            // Off the emitting thread: the handler reads state that may be
            // locked while the event is being emitted.
            let c = controller.clone();
            app.listen(event, move |_| {
                let c = c.clone();
                tauri::async_runtime::spawn(async move { c.refresh() });
            });
        }
    }
    let on_settings = bg.clone();
    let handle = app.clone();
    app.listen(settings_commands::EVENT_CHANGED, move |_| {
        let (bg, app) = (on_settings.clone(), handle.clone());
        // I/O (autostart entry) off the emitting thread.
        tauri::async_runtime::spawn(async move {
            bg.on_settings_changed();
            sync_autostart_to_settings(&app);
        });
    });

    // AC-020-09: show what the OS says, not only what the file says. Not in the Store build (AC-057-16).
    if super::launch_at_login_guard(crate::distribution::distribution()).is_ok()
        && let Ok(os) = app.autolaunch().is_enabled()
    {
        let stored = app
            .state::<SettingsStore>()
            .get()
            .background
            .launch_at_login;
        if let Some(v) = reconcile_autostart(stored, os) {
            let _ = app
                .state::<SettingsStore>()
                .update(&serde_json::json!({"background": {"launch_at_login": v}}));
        }
    }

    // The window is created hidden (tauri.conf.json); decide for this launch.
    if super::should_start_hidden(&args, bg.tray_available(), update_required) {
        bg.hide_main();
    } else {
        bg.show_main();
    }
}

/// A reset (or any direct edit) of `background.launch_at_login` reaches the OS.
fn sync_autostart_to_settings(app: &AppHandle) {
    if super::launch_at_login_guard(crate::distribution::distribution()).is_err() {
        return; // AC-057-16: 0 registry writes in the Store build
    }
    let want = app
        .state::<SettingsStore>()
        .get()
        .background
        .launch_at_login;
    let manager = app.autolaunch();
    if manager.is_enabled().ok() != Some(want) {
        let _ = if want {
            manager.enable()
        } else {
            manager.disable()
        };
    }
}

// --------------------------------------------------------------- commands

#[derive(Serialize)]
pub struct BackgroundStatus {
    /// False when the system has no tray (AC-020-13): closing the window quits.
    pub tray_available: bool,
    /// `macos` / `windows` / `linux`.
    pub platform: &'static str,
    /// Autostart entry registered with the OS (AC-020-09).
    pub launch_at_login: bool,
}

#[tauri::command]
pub fn background_status(app: AppHandle, bg: State<'_, Arc<Background>>) -> BackgroundStatus {
    BackgroundStatus {
        tray_available: bg.tray_available(),
        platform: if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "linux"
        },
        launch_at_login: super::launch_at_login_guard(crate::distribution::distribution()).is_ok()
            && app.autolaunch().is_enabled().unwrap_or(false),
    }
}

/// Registers / removes the OS autostart entry and stores what the OS now says.
#[tauri::command]
pub fn background_set_launch_at_login(
    app: AppHandle,
    store: State<'_, SettingsStore>,
    enabled: bool,
) -> Result<bool, String> {
    super::launch_at_login_guard(crate::distribution::distribution()).map_err(str::to_string)?;
    let manager = app.autolaunch();
    let done = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    done.map_err(|e| e.to_string())?;
    let actual = manager.is_enabled().unwrap_or(enabled);
    store
        .update(&serde_json::json!({"background": {"launch_at_login": actual}}))
        .map_err(|e| e.to_string())?;
    Ok(actual)
}

/// `true` on the process's main thread (the one running the event loop).
fn is_main_thread() -> bool {
    std::thread::current().name() == Some("main")
}
