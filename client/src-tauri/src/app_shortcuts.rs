//! Global shortcuts backed by `tauri-plugin-global-shortcut`.

use std::sync::{Arc, OnceLock};

use tauri::{AppHandle, Emitter};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::settings::{ShortcutAction, ShortcutHost};

pub type Dispatch = Arc<dyn Fn(&AppHandle, ShortcutAction) + Send + Sync>;

pub struct TauriShortcuts {
    app: AppHandle,
    /// Set once the handlers (region controller, …) exist; before that the
    /// action is only emitted as an event.
    dispatch: Arc<OnceLock<Dispatch>>,
}

impl TauriShortcuts {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            dispatch: Arc::new(OnceLock::new()),
        }
    }

    pub fn set_dispatch(&self, d: Dispatch) {
        let _ = self.dispatch.set(d);
    }
}

impl ShortcutHost for TauriShortcuts {
    fn register(&self, action: ShortcutAction, accelerator: &str) -> Result<(), String> {
        let dispatch = self.dispatch.clone();
        self.app
            .global_shortcut()
            .on_shortcut(accelerator, move |app, _shortcut, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let _ = app.emit("shortcut://triggered", action);
                if let Some(d) = dispatch.get() {
                    d(app, action);
                }
            })
            .map_err(|e| e.to_string())
    }

    fn unregister(&self, accelerator: &str) {
        let _ = self.app.global_shortcut().unregister(accelerator);
    }
}
