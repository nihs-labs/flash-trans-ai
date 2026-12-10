//! Tauri glue for the explanation model (SPEC-045): the app-side
//! `ExplainDeps`, the `explain://support` / `explain://model` events and the
//! commands `explain_support` and `model_set_explainer`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{CoreError, Result};
use crate::models::explainer::{self, ExplainSupport, Reason};
use crate::models::{ModelError, ModelStore};
use crate::pipeline_commands::{Translation, gguf_in};
use crate::power::PowerMonitor;
use crate::settings::SettingsStore;
use crate::translate::explainer::{ExplainDeps, ExplainerHost};
use crate::translate::llama::{
    ModelEvents, ModelState, SidecarConfig, battery_threads, effective_threads,
};

/// The resolved explanation model changed (SPEC-045 AC-045-17).
pub const EVENT_SUPPORT: &str = "explain://support";
/// Load state of the separate explanation process.
pub const EVENT_MODEL: &str = "explain://model";

#[derive(Serialize, Clone)]
struct ModelPayload {
    state: ModelState,
}

pub struct TauriExplainModelEvents(pub AppHandle);

impl ModelEvents for TauriExplainModelEvents {
    fn state(&self, state: ModelState) {
        let _ = self.0.emit(EVENT_MODEL, ModelPayload { state });
    }
    fn ready(&self, device: &crate::compute::DeviceInfo) {
        crate::compute_commands::emit_ready(&self.0, EVENT_MODEL, device);
    }
    fn fallback(&self, reason: crate::compute::FallbackReason, from: crate::compute::DeviceKind) {
        crate::compute_commands::emit_fallback(&self.0, reason, from);
    }
    fn no_gpu(&self) {
        crate::compute_commands::emit_no_gpu(&self.0);
    }
}

/// The resolution Rust last computed, kept so a translation job does not
/// resolve it again (it follows the events of the store, SPEC-045 NFR-045-01).
#[derive(Default)]
pub struct SupportCache(Mutex<Option<ExplainSupport>>);

impl SupportCache {
    pub fn get(&self) -> Option<ExplainSupport> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn set(&self, s: &ExplainSupport) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(s.clone());
    }
}

/// What `ExplainerHost` needs from the app.
pub struct AppExplainDeps {
    pub app: AppHandle,
    pub models: ModelStore,
    pub power: Arc<PowerMonitor>,
    /// The bundled `llama-server` was found; without it nothing runs.
    pub runtime: bool,
    pub cache: Arc<SupportCache>,
}

impl ExplainDeps for AppExplainDeps {
    fn support(&self) -> ExplainSupport {
        if let Some(s) = self.cache.get() {
            return s;
        }
        let s = resolve_now(&self.models, self.runtime);
        self.cache.set(&s);
        s
    }

    fn config_for(&self, id: &str) -> Result<SidecarConfig> {
        let (entry, dir) = self
            .models
            .installed(id)
            .ok_or_else(|| CoreError::Translate("the explanation model is not installed".into()))?;
        let files: Vec<String> = entry.files.iter().map(|f| f.path.clone()).collect();
        let model_path = gguf_in(&dir, &files)
            .ok_or_else(|| CoreError::Translate("the model has no GGUF file".into()))?;
        let setting = self
            .app
            .state::<SettingsStore>()
            .get()
            .performance
            .cpu_threads;
        let cores = crate::commands::physical_cores();
        let wanted = effective_threads(setting, cores);
        Ok(SidecarConfig {
            prompt_family: entry.prompt_family.clone(),
            model_id: entry.id,
            model_path,
            threads: if self.power.saver_active() {
                battery_threads(setting, cores)
            } else {
                wanted
            },
            threads_setting: wanted,
            ctx_size: crate::pipeline_commands::CTX_SIZE,
            // One setting for both processes (SPEC-045 Q10, SPEC-044).
            compute: self
                .app
                .state::<SettingsStore>()
                .get()
                .performance
                .compute_device,
        })
    }

    fn capture_running(&self) -> bool {
        self.app
            .try_state::<Arc<Translation>>()
            .is_some_and(|t| t.pipeline.is_running())
    }

    fn unload_limit(&self) -> Duration {
        explainer::explain_unload_limit(
            self.app
                .state::<SettingsStore>()
                .get()
                .performance
                .unload_after_min,
            self.power.saver_active(),
        )
    }
}

/// Keeps the last announced support and emits `explain://support` when it
/// changes (no polling in the UI, AC-045-17).
pub struct ExplainService {
    sink: Arc<dyn SupportSink>,
    models: ModelStore,
    runtime: bool,
    last: Mutex<Option<ExplainSupport>>,
    cache: Arc<SupportCache>,
}

/// Where `explain://support` goes (Tauri in the app, a recorder in tests).
pub trait SupportSink: Send + Sync {
    fn emit(&self, support: &ExplainSupport);
}

pub struct TauriSupportSink(pub AppHandle);

impl SupportSink for TauriSupportSink {
    fn emit(&self, support: &ExplainSupport) {
        let _ = self.0.emit(EVENT_SUPPORT, support);
    }
}

fn resolve_now(models: &ModelStore, runtime: bool) -> ExplainSupport {
    if !runtime {
        return ExplainSupport {
            reason: Some(Reason::NoModel),
            ..Default::default()
        };
    }
    models.explain_support(true)
}

impl ExplainService {
    pub fn new(
        sink: Arc<dyn SupportSink>,
        models: ModelStore,
        runtime: bool,
        cache: Arc<SupportCache>,
    ) -> Self {
        Self {
            sink,
            models,
            runtime,
            last: Mutex::new(None),
            cache,
        }
    }

    /// Resolves now (and keeps the result for the host).
    pub fn current(&self) -> ExplainSupport {
        let now = resolve_now(&self.models, self.runtime);
        self.cache.set(&now);
        now
    }

    /// Emits when the resolution differs from the last one announced.
    pub fn refresh(&self) {
        let now = self.current();
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        if last.as_ref() == Some(&now) {
            return;
        }
        *last = Some(now.clone());
        drop(last);
        self.sink.emit(&now);
    }

    /// Emits once whatever the previous value was (after `model_set_explainer`).
    pub fn announce(&self) {
        let now = self.current();
        *self.last.lock().unwrap_or_else(|p| p.into_inner()) = Some(now.clone());
        self.sink.emit(&now);
    }
}

/// Re-reads the support from outside the store's lock (its event sink runs
/// while the lock is held).
pub fn refresh_later(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(s) = app.try_state::<Arc<ExplainService>>() {
            s.refresh();
        }
    });
}

#[tauri::command]
pub fn explain_support(svc: State<'_, Arc<ExplainService>>) -> ExplainSupport {
    svc.current()
}

#[tauri::command]
pub async fn model_set_explainer(
    store: State<'_, ModelStore>,
    svc: State<'_, Arc<ExplainService>>,
    host: State<'_, Arc<ExplainerHost>>,
    value: String,
) -> std::result::Result<(), ModelError> {
    store.set_explainer(&value)?;
    // Nothing explains any more: free the separate process.
    if !svc.current().available {
        host.shutdown();
    }
    svc.announce();
    Ok(())
}
