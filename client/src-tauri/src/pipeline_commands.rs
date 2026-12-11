//! Glue between the realtime pipeline (SPEC-002), OCR (SPEC-003), the
//! translator (SPEC-004), the result windows (SPEC-005) and Tauri.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::future::BoxFuture;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::float_window::FloatController;
use crate::hold::{HoldAction, HoldFlow, RegionAction, hold_action};
use crate::lang::Lang;
use crate::models::catalog::ModelEntry;
use crate::models::{ModelKind, ModelStore};
use crate::ocr::{Frame, OcrModelSource, OcrOutput, OcrService};
use crate::overlay::{CaptureStrategy, OverlayController, OverlaySnapshot, SnapshotStore};
use crate::pipeline::permission::{Permission, PermissionStatus};
use crate::pipeline::runner::{
    Env, Events, HoldError, OcrEvent, Pipeline, PipelineState, Reader, StartError, Status,
    TranslateStep,
};
use crate::power::{PowerInfo, PowerMonitor, PowerSink};
use crate::region::geometry::PhysicalRegion;
use crate::region::{RegionController, RegionStatus};
use crate::settings::SettingsStore;
use crate::settings::model::{DisplayMode, RealtimeSettings, SourceLang};
use crate::translate::context::{ContextState, PRESETS, Preset};
use crate::translate::context_service::ContextService;
use crate::translate::engine::{ChunkSink, ConfigSource, Done, Engine, Job};
use crate::translate::glossary::{GlossaryEntry, ImportReport};
use crate::translate::llama::{
    ModelEvents, ModelState, SidecarConfig, battery_threads, effective_threads,
};

pub const EVENT_STATE: &str = "pipeline://state";
pub const EVENT_OCR: &str = "pipeline://ocr";
pub const EVENT_CHUNK: &str = "translate://chunk";
pub const EVENT_DONE: &str = "translate://done";
pub const EVENT_ERROR: &str = "translate://error";
/// Overlay mode: one block translated (SPEC-007 AC-007-12).
pub const EVENT_BLOCK: &str = "translate://block";
/// Overlay mode: a block is still streaming (SPEC-007 AC-007-13).
pub const EVENT_BLOCK_CHUNK: &str = "translate://block_chunk";
/// Translation model loaded / loading / unloaded (SPEC-021).
pub const EVENT_MODEL: &str = "translate://model";

#[derive(Serialize, Clone)]
struct ModelPayload {
    state: ModelState,
}

pub struct TauriModelEvents(pub AppHandle);

impl ModelEvents for TauriModelEvents {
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

pub struct TauriPowerSink(pub AppHandle);

impl PowerSink for TauriPowerSink {
    fn changed(&self, info: &PowerInfo) {
        let _ = self.0.emit(crate::power::EVENT_POWER, info);
    }
}

// ---------------------------------------------------------------- adapters

pub struct TauriPipelineEvents {
    pub app: AppHandle,
    pub float: Arc<FloatController>,
    pub overlay: Arc<OverlayController>,
    pub snapshot: Arc<SnapshotStore>,
    /// Newest result for the copy shortcuts / tray items (SPEC-005 AC-005-27).
    pub latest: Arc<crate::copy::LatestResult>,
    /// What the windows do while the translation is frozen (SPEC-039).
    pub hold: Arc<HoldFlow>,
}

#[derive(Serialize, Clone)]
struct BlockPayload<'a> {
    job_id: u64,
    index: usize,
    text: &'a str,
    /// Kept as is: already in the target language (SPEC-036).
    kept: bool,
}

#[derive(Serialize, Clone)]
struct BlockChunkPayload<'a> {
    job_id: u64,
    index: usize,
    text_so_far: &'a str,
}

#[derive(Serialize, Clone)]
struct ChunkPayload<'a> {
    job_id: u64,
    text_so_far: &'a str,
}

#[derive(Serialize, Clone)]
struct ErrorPayload<'a> {
    job_id: u64,
    message: &'a str,
}

impl Events for TauriPipelineEvents {
    fn state(&self, s: &PipelineState) {
        // Any stop (pause, region removed, capture / sidecar error, update
        // gate) also hides the floating window.
        self.hold.on_state(s); // AC-039-45, 83
        // A frozen translation keeps every window and its result (AC-039-40).
        if !s.running && s.status != Status::Held {
            self.float.hide();
            self.snapshot.clear();
        }
        self.overlay.on_pipeline_state(s); // AC-007-06
        let _ = self.app.emit(EVENT_STATE, s);
        if crate::toast::should_announce(s) {
            // SPEC-025 AC-025-19: hidden main window -> system notification.
            crate::toast::announce_stop(&self.app, s.reason.as_deref().unwrap_or("error"));
        }
    }
    fn ocr(&self, e: &OcrEvent) {
        self.hold.on_ocr(e.job_id);
        self.snapshot.ocr(e);
        let keep_ms = self
            .app
            .state::<SettingsStore>()
            .get()
            .realtime
            .keep_result_ms;
        self.latest.remember_ocr(e);
        let original = if e.text.is_empty() {
            ""
        } else {
            e.original.as_deref().unwrap_or(&e.text)
        };
        self.latest.on_ocr(e.job_id, original, keep_ms);
        let _ = self.app.emit(EVENT_OCR, e);
    }
    fn chunk(&self, job_id: u64, text_so_far: &str) {
        let _ = self.app.emit(
            EVENT_CHUNK,
            ChunkPayload {
                job_id,
                text_so_far,
            },
        );
    }
    fn done(&self, d: &Done) {
        self.latest.remember_done(d);
        self.latest.on_done(d.job_id, &d.text);
        let _ = self.app.emit(EVENT_DONE, d);
    }
    fn job_error(&self, job_id: u64, message: &str) {
        self.latest.remember_error(job_id, message);
        let _ = self.app.emit(EVENT_ERROR, ErrorPayload { job_id, message });
    }
    fn finished(&self, job: &Job, done: &Done) {
        crate::history_commands::record(&self.app, job, done);
    }

    fn block_chunk(&self, job_id: u64, index: usize, text_so_far: &str) {
        let _ = self.app.emit(
            EVENT_BLOCK_CHUNK,
            BlockChunkPayload {
                job_id,
                index,
                text_so_far,
            },
        );
    }

    fn block_done(&self, job_id: u64, index: usize, text: &str, kept: bool) {
        self.snapshot.block_done(job_id, index, text, kept);
        let _ = self.app.emit(
            EVENT_BLOCK,
            BlockPayload {
                job_id,
                index,
                text,
                kept,
            },
        );
    }
}

/// Active installed OCR model dir for the OCR service.
pub struct ModelsOcrSource(pub ModelStore);

impl OcrModelSource for ModelsOcrSource {
    fn active_ocr_dir(&self) -> Option<PathBuf> {
        self.0.active_installed(ModelKind::Ocr).map(|(_, d)| d)
    }
}

pub struct OcrReader(pub Arc<OcrService>);

impl Reader for OcrReader {
    fn read(&self, frame: &Frame, source: Option<Lang>) -> Result<OcrOutput> {
        self.0.read(frame, source)
    }
}

pub struct EngineStep(pub Arc<Engine>);

impl TranslateStep for EngineStep {
    fn run<'a>(
        &'a self,
        job: &'a Job,
        cancel: &'a CancellationToken,
        sink: &'a dyn ChunkSink,
    ) -> BoxFuture<'a, Result<Option<Done>>> {
        Box::pin(self.0.translate(job, cancel, sink))
    }
    fn forget(&self, text: &str, target: Lang) {
        self.0.forget(text, target);
    }
    fn fingerprint(&self) -> u64 {
        self.0.fingerprint()
    }
    fn warm_up(&self) -> BoxFuture<'static, ()> {
        let engine = self.0.clone();
        Box::pin(async move { engine.warm_up().await })
    }
}

/// Active translation model + thread count for the llama sidecar.
pub struct AppTranslateConfig {
    pub app: AppHandle,
    pub models: ModelStore,
    pub power: Arc<PowerMonitor>,
}

/// Context window of the sidecar (SPEC-021 AC-021-23).
pub const CTX_SIZE: u32 = 2048;

/// The GGUF `llama-server` must be given. A model split into parts
/// (`name-00001-of-0000N.gguf`) is loaded through its first part, whatever the
/// order of the catalog's file list (SPEC-026 AC-026-20).
pub fn gguf_in(dir: &std::path::Path, files: &[String]) -> Option<PathBuf> {
    let mut ggufs = files.iter().filter(|f| f.ends_with(".gguf"));
    let first = ggufs.clone().find(|f| f.contains("-00001-of-"));
    first
        .or_else(|| ggufs.next())
        .map(|f| f.split('/').fold(dir.to_path_buf(), |p, s| p.join(s)))
}

/// The active translation model: every model of the catalog is usable (SPEC-055).
pub fn usable_translate_model(models: &ModelStore) -> Result<(ModelEntry, PathBuf)> {
    models
        .active_installed(ModelKind::Translate)
        .ok_or_else(|| CoreError::Translate("no translation model installed".into()))
}

impl ConfigSource for AppTranslateConfig {
    fn model_sha256(&self) -> String {
        // SHA-256 of the GGUF the catalog names (SPEC-037 key of the disk memory).
        let Some((entry, _)) = self.models.active_installed(ModelKind::Translate) else {
            return String::new();
        };
        let ggufs = || entry.files.iter().filter(|f| f.path.ends_with(".gguf"));
        ggufs()
            .find(|f| f.path.contains("-00001-of-"))
            .or_else(|| ggufs().next())
            .map(|f| f.sha256.clone())
            .unwrap_or_default()
    }
    fn disk_cache_enabled(&self) -> bool {
        self.app.state::<SettingsStore>().get().translate.disk_cache
    }
    fn model_identity(&self) -> Result<(String, String)> {
        let (entry, _) = self
            .models
            .active_installed(ModelKind::Translate)
            .ok_or_else(|| CoreError::Translate("no translation model installed".into()))?;
        Ok((entry.id, self.model_sha256()))
    }
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        let (entry, dir) = usable_translate_model(&self.models)?;
        let files: Vec<String> = entry.files.iter().map(|f| f.path.clone()).collect();
        let model_path = gguf_in(&dir, &files)
            .ok_or_else(|| CoreError::Translate("the translation model has no GGUF file".into()))?;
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
            // Battery saver lowers the threads of the *next* process only (AC-021-38).
            threads: if self.power.saver_active() {
                battery_threads(setting, cores)
            } else {
                wanted
            },
            threads_setting: wanted,
            ctx_size: CTX_SIZE,
            compute: self
                .app
                .state::<SettingsStore>()
                .get()
                .performance
                .compute_device,
        })
    }
}

pub struct AppEnv {
    pub app: AppHandle,
    pub region: Arc<RegionController>,
    pub models: ModelStore,
    pub blocked: Arc<AtomicBool>,
    pub permission: Arc<dyn Permission>,
    /// The bundled `llama-server` was found.
    pub translator_runtime: bool,
    pub power: Arc<PowerMonitor>,
    /// The context popup sits over the region: capture waits (SPEC-038 AC-038-27).
    pub popup_overlap: Arc<AtomicBool>,
    /// Asked on every preflight which fixed source the OCR cannot read (AC-003-17).
    pub ocr: Arc<OcrService>,
}

/// With battery saver the capture rate is at most this (AC-021-36).
pub const SAVER_MAX_FPS: u32 = 2;

/// `(needed MB, free MB)` when free RAM is below what the active model needs.
pub(crate) fn ram_shortfall(models: &ModelStore) -> Option<(u64, u64)> {
    let (entry, _) = models.active_installed(ModelKind::Translate)?;
    let mut sys = sysinfo::System::new().ok()?;
    sys.refresh_memory();
    let free_mb = sys.available_memory() / 1024 / 1024;
    (free_mb < entry.ram_required_mb).then_some((entry.ram_required_mb, free_mb))
}

/// macOS / Windows read text with the OS engine even without a downloaded
/// OCR model (SPEC-003); Linux needs PaddleOCR.
const NATIVE_OCR: bool = cfg!(any(target_os = "macos", target_os = "windows"));

impl Env for AppEnv {
    fn realtime(&self) -> RealtimeSettings {
        self.app.state::<SettingsStore>().get().realtime
    }
    fn source(&self) -> SourceLang {
        self.app.state::<SettingsStore>().get().translate.source
    }
    fn target(&self) -> Lang {
        self.app.state::<SettingsStore>().get().translate.target
    }
    fn ocr_engine(&self) -> String {
        self.models
            .active_installed(ModelKind::Ocr)
            .map(|(e, _)| e.id)
            .unwrap_or_else(|| "native".into())
    }
    fn effective_fps(&self) -> u32 {
        let fps = self.realtime().capture_fps;
        if self.power.saver_active() {
            fps.min(SAVER_MAX_FPS)
        } else {
            fps
        }
    }
    fn warm_up_allowed(&self) -> bool {
        ram_shortfall(&self.models).is_none()
    }
    fn region(&self) -> Option<PhysicalRegion> {
        let s = self.region.state();
        (s.status == RegionStatus::Valid)
            .then_some(s.region)
            .flatten()
    }
    fn display(&self) -> DisplayMode {
        self.app.state::<SettingsStore>().get().effective_display()
    }
    fn ocr_only(&self) -> bool {
        self.app.state::<SettingsStore>().get().translate.ocr_only
    }
    fn saved_display(&self) -> DisplayMode {
        self.app.state::<SettingsStore>().get().translate.display
    }
    fn selecting(&self) -> bool {
        self.region.state().selecting
    }
    fn popup_overlap(&self) -> bool {
        self.popup_overlap.load(Ordering::SeqCst)
    }
    fn preflight(&self) -> std::result::Result<(), StartError> {
        let ocr_only = self.ocr_only();
        preflight_check(
            ocr_only,
            PreflightFacts {
                blocked: self.blocked.load(Ordering::SeqCst),
                permission_denied: self.permission.status() == PermissionStatus::Denied,
                ocr_model_missing: !NATIVE_OCR
                    && self.models.active_installed(ModelKind::Ocr).is_none(),
                ocr_unreadable: self.ocr.unreadable_source(self.source().lang()),
                runtime_missing: !self.translator_runtime,
                translate_model_missing: !ocr_only
                    && self.models.active_installed(ModelKind::Translate).is_none(),
            },
        )
    }
}

/// Refusal for a fixed source language the OCR cannot read (SPEC-003 AC-003-12 / 13).
fn ocr_unreadable_error(lang: Lang) -> StartError {
    let (reason, message) = match lang {
        Lang::Ja => ("ocr_unreadable_ja", "no OCR engine can read Japanese"),
        Lang::En => ("ocr_unreadable_en", "no OCR engine can read English"),
        Lang::Vi => ("ocr_unreadable_vi", "no OCR engine can read Vietnamese"),
    };
    StartError {
        reason,
        message: message.into(),
    }
}

/// What `preflight` looks at (SPEC-002 AC-002-02, SPEC-040 AC-040-10).
pub struct PreflightFacts {
    pub blocked: bool,
    pub permission_denied: bool,
    pub ocr_model_missing: bool,
    /// Windows only: the fixed source language no OCR engine can read (SPEC-003 AC-003-12).
    pub ocr_unreadable: Option<Lang>,
    pub runtime_missing: bool,
    pub translate_model_missing: bool,
}

/// Every precondition except the region. "Read text only" needs neither the
/// translation model, nor `llama-server` (SPEC-040 AC-040-10, 46):
/// it still needs the update gate, the screen permission and an OCR model.
pub fn preflight_check(ocr_only: bool, f: PreflightFacts) -> std::result::Result<(), StartError> {
    if f.blocked {
        return Err(StartError {
            reason: "update_required",
            message: "an app update is required".into(),
        });
    }
    if f.permission_denied {
        return Err(StartError {
            reason: "permission_denied",
            message: "screen recording permission is not granted".into(),
        });
    }
    if f.ocr_model_missing {
        return Err(StartError {
            reason: "missing_ocr_model",
            message: "no OCR model installed".into(),
        });
    }
    if let Some(lang) = f.ocr_unreadable {
        return Err(ocr_unreadable_error(lang));
    }
    if ocr_only {
        return Ok(());
    }
    if f.runtime_missing {
        return Err(StartError {
            reason: "missing_translator_runtime",
            message: "llama-server is missing".into(),
        });
    }
    if f.translate_model_missing {
        return Err(StartError {
            reason: "missing_translate_model",
            message: "no translation model installed".into(),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------- state

pub struct Translation {
    pub pipeline: Pipeline,
    pub ocr: Arc<OcrService>,
    pub engine: Arc<Engine>,
    pub float: Arc<FloatController>,
    pub overlay: Arc<OverlayController>,
    pub snapshot: Arc<SnapshotStore>,
    /// Display mode last applied, so unrelated setting changes do nothing.
    pub applied_display: std::sync::Mutex<Option<DisplayMode>>,
    /// `translate.ocr_only` last handled, so only a real switch acts (SPEC-040).
    pub applied_ocr_only: AtomicBool,
    /// `translate.source` last handled, so a change while running re-checks the OCR
    /// (SPEC-003 AC-003-19).
    pub applied_source: std::sync::Mutex<crate::settings::SourceLang>,
    /// The last switch came from the tray or the shortcut: a refusal then shows the
    /// main window like `toggle_translate` does (SPEC-040 AC-040-07, AC-002-22).
    pub ocr_switch_from_keys: AtomicBool,
    pub region: Arc<RegionController>,
    pub permission: Arc<dyn Permission>,
    /// Shows the main window when a shortcut / tray start needs permission (AC-002-22).
    pub window: Arc<dyn crate::region::WindowHost>,
    pub models: ModelStore,
    pub power: Arc<PowerMonitor>,
    pub hold: Arc<HoldFlow>,
}

impl Translation {
    fn float_wanted(&self, app: &AppHandle) -> bool {
        let s = app.state::<SettingsStore>().get();
        s.effective_display() == DisplayMode::Panel && s.overlay.float_window
    }

    pub fn start(&self, app: &AppHandle) -> std::result::Result<PipelineState, StartError> {
        self.pipeline.start()?;
        self.apply_display(app);
        Ok(self.pipeline.state())
    }

    /// Settings changed: switch windows only when `translate.display` itself
    /// changed while translating (other settings must not re-show a floating
    /// window the user closed, AC-005-12). Never call on the main thread: it may
    /// create a window (deadlocks WebView2 inside a sync command).
    pub fn on_settings_changed(&self, app: &AppHandle) {
        let settings = app.state::<SettingsStore>().get();
        // SPEC-003 AC-003-19: a new fixed source the OCR cannot read pauses the loop.
        let source_changed = {
            let mut g = self
                .applied_source
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut *g, settings.translate.source) != settings.translate.source
        };
        if source_changed && let Err(e) = self.pipeline.source_changed() {
            *self
                .applied_display
                .lock()
                .unwrap_or_else(|p| p.into_inner()) = None;
            let ocr_only_changed = self
                .applied_ocr_only
                .swap(settings.translate.ocr_only, Ordering::SeqCst)
                != settings.translate.ocr_only;
            if ocr_only_changed {
                // AC-040-40: the context button still follows the mode.
                if let Some(svc) = app.try_state::<Arc<ContextService>>() {
                    svc.announce();
                }
            }
            let from_keys = self.ocr_switch_from_keys.swap(false, Ordering::SeqCst);
            self.route_failure(app, &e, ocr_only_changed && from_keys);
            return;
        }
        // SPEC-040: switching "read text only" while running (AC-040-06, 07, 42).
        if self
            .applied_ocr_only
            .swap(settings.translate.ocr_only, Ordering::SeqCst)
            != settings.translate.ocr_only
        {
            // AC-040-40: the context button follows (disabled while reading only).
            if let Some(svc) = app.try_state::<Arc<ContextService>>() {
                svc.announce();
            }
            match self.pipeline.ocr_only_changed() {
                Ok(()) => self.apply_display(app),
                Err(e) => {
                    // Paused: the state event closes the windows; the reason goes the
                    // way of a refused start (AC-040-07, AC-002-22).
                    *self
                        .applied_display
                        .lock()
                        .unwrap_or_else(|p| p.into_inner()) = None;
                    let from_keys = self.ocr_switch_from_keys.swap(false, Ordering::SeqCst);
                    self.route_failure(app, &e, from_keys);
                }
            }
            self.ocr_switch_from_keys.store(false, Ordering::SeqCst);
            return;
        }
        let now = settings.effective_display();
        let before = *self
            .applied_display
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if before != Some(now) {
            // AC-039-75: a frozen translation is released first, then the new mode applies.
            if self.pipeline.is_held() {
                self.pipeline.release_hold();
            }
            self.apply_display(app);
        } else {
            // AC-039-71: a new target language (or model) while frozen re-translates.
            self.pipeline.retranslate_if_held_changed();
        }
    }

    /// The region changed (confirmed, switched, cleared, screen gone): what a
    /// frozen translation does about it (SPEC-039 AC-039-72, 73, 74).
    pub fn on_region_changed(&self, app: &AppHandle) {
        if !self.pipeline.is_held() {
            return;
        }
        let state = self.region.state();
        let valid = (state.status == RegionStatus::Valid)
            .then_some(state.region)
            .flatten();
        match self.hold.region_action(valid.as_ref()) {
            RegionAction::Keep => {}
            RegionAction::Pause => {
                self.pause();
            }
            RegionAction::Release => {
                self.pipeline.release_hold();
                self.apply_display(app);
            }
        }
    }

    /// The `toggle_ocr_only` shortcut and the tray item (SPEC-040 AC-040-04, 05):
    /// flips the setting; the `settings://changed` it emits does the rest. The main
    /// window is shown only when switching off is refused (AC-040-07, like
    /// `toggle_translate`). `ocr_switch_from_keys` is a best-effort hint of where
    /// the change came from, cleared by `on_settings_changed`.
    pub fn toggle_ocr_only(&self, app: &AppHandle) {
        self.ocr_switch_from_keys.store(true, Ordering::SeqCst);
        if let Err(e) = app.state::<SettingsStore>().toggle_ocr_only() {
            // No `settings://changed` follows, so nothing else would clear the hint.
            self.ocr_switch_from_keys.store(false, Ordering::SeqCst);
            eprintln!("[settings] {e}");
        }
    }

    /// "Đóng băng bản dịch" (AC-039-30..34). Never call on the main thread: the
    /// reader window may be created.
    pub fn hold(&self, app: &AppHandle) -> std::result::Result<PipelineState, HoldError> {
        self.pipeline.hold()?;
        let display = app.state::<SettingsStore>().get().effective_display();
        let outcome = self.hold.after_hold(display, self.region.state().region);
        if let Some(code) = outcome.log_code() {
            eprintln!("[hold] {code}"); // AC-039-94: a code only
        }
        Ok(self.pipeline.state())
    }

    /// "Dịch tiếp" (AC-039-80, 85, 93).
    pub fn resume(
        &self,
        app: &AppHandle,
        show_window_on_error: bool,
    ) -> std::result::Result<PipelineState, StartError> {
        // A window left over the region moves off it before the first capture (AC-039-83).
        if self.pipeline.is_held() {
            self.hold.before_resume();
        }
        if let Err(e) = self.pipeline.resume() {
            // AC-039-93: the same route as a refused start (permission guide, toast…).
            if e.reason != "not_held" {
                self.route_failure(app, &e, show_window_on_error);
            }
            return Err(e);
        }
        self.apply_display(app);
        Ok(self.pipeline.state())
    }

    /// The `hold_translation` shortcut and the tray item (AC-039-58): freeze when
    /// something can be frozen, resume when frozen, otherwise nothing.
    pub fn toggle_hold(&self, app: &AppHandle) {
        match hold_action(self.pipeline.is_held(), self.pipeline.can_hold()) {
            HoldAction::Resume => {
                let _ = self.resume(app, false); // like `toggle_translate`: routes its own failure
            }
            HoldAction::Hold => {
                let _ = self.hold(app);
            }
            HoldAction::Nothing => {}
        }
    }

    /// `float_show` / tray "Hiện cửa sổ nổi": overlay mode opens the window only
    /// while frozen (AC-007-01, AC-039-44).
    pub fn show_float(&self, app: &AppHandle) {
        let display = app.state::<SettingsStore>().get().effective_display();
        self.hold.float_show(display, self.pipeline.is_held());
    }

    /// Shows the window the display mode needs while translating: the floating
    /// result window (SPEC-005) or the overlay (SPEC-007 AC-007-01). Also called
    /// when the setting changes mid-run.
    pub fn apply_display(&self, app: &AppHandle) {
        if !self.pipeline.is_running() {
            return;
        }
        let display = app.state::<SettingsStore>().get().effective_display();
        *self
            .applied_display
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(display);
        let overlay = display == DisplayMode::Overlay;
        let region = self.region.state();
        match (overlay, region.region) {
            (true, Some(r)) if region.status == RegionStatus::Valid => {
                self.float.hide();
                self.overlay.show(&r);
            }
            _ => {
                self.overlay.hide();
                if self.float_wanted(app) {
                    self.float.show();
                }
            }
        }
    }

    /// Pause / stop keeps the last result in `LatestResult`: the float window
    /// opened later still replays it, like the Result card and the copy shortcut.
    pub fn pause(&self) -> PipelineState {
        self.pipeline.pause();
        self.float.hide();
        self.overlay.hide(); // AC-007-06
        *self
            .applied_display
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.pipeline.state()
    }

    /// `toggle_translate` shortcut (SPEC-002 AC-01).
    pub fn toggle(&self, app: &AppHandle) {
        if self.pipeline.is_running() || self.pipeline.is_held() {
            self.pause();
        } else {
            self.start_or_route(app, false);
        }
    }

    /// Starts like the `toggle_translate` shortcut; a refusal is routed by
    /// [`failure_route`]. `show_window_on_error` is set by the region UI
    /// (⇧Enter in the selector, AC-001-61; later the toolbar, AC-001-54/55).
    pub fn start_or_route(&self, app: &AppHandle, show_window_on_error: bool) -> StartOutcome {
        start_and_route(
            || self.start(app),
            |e| self.route_failure(app, e, show_window_on_error),
        )
    }

    fn route_failure(&self, app: &AppHandle, e: &StartError, show_window_on_error: bool) {
        eprintln!("[pipeline] {}", e.message);
        match failure_route(e.reason, show_window_on_error) {
            FailureRoute::PermissionGuide => {
                // AC-002-22: missing permission opens the guide in the (shown) main window.
                crate::pipeline::permission::route_start_failure(&*self.window, e.reason, || {
                    let main = crate::tray::tauri_tray::MAIN_LABEL;
                    let _ = app.emit_to(main, crate::tray::tauri_tray::EVENT_NAVIGATE, "/");
                    let _ = app.emit_to(main, crate::pipeline::permission::EVENT_REQUIRED, ());
                });
            }
            FailureRoute::ShowMainWithToast => {
                // AC-001-55: the Translate page, with the error as a toast.
                self.window.show_main();
                let main = crate::tray::tauri_tray::MAIN_LABEL;
                let _ = app.emit_to(main, crate::tray::tauri_tray::EVENT_NAVIGATE, "/");
                crate::toast::emit(app, &start_error_toast(e.reason));
            }
            FailureRoute::Announce => {
                crate::toast::announce_start_refused(app, e.reason); // AC-025-19 / 21
            }
        }
    }

    /// Update gate (SPEC-013): stop translating while an update is required.
    pub fn set_blocked(&self, blocked: bool) {
        if blocked {
            self.pause();
        }
    }

    /// AC-004-05: free RAM below what the model needs.
    pub fn ram_warning(&self) -> Option<crate::i18n::AppError> {
        let (needed, free_mb) = ram_shortfall(&self.models)?;
        Some(
            crate::i18n::AppError::new(crate::i18n::ErrorCode::RamLow)
                .param("needed", needed)
                .param("free", free_mb),
        )
    }
}

/// Pure core of [`Translation::start_or_route`]: start once, route a refusal
/// once, report the outcome (seam so tests need no `AppHandle`).
pub(crate) fn start_and_route(
    start: impl FnOnce() -> std::result::Result<PipelineState, StartError>,
    route: impl FnOnce(&StartError),
) -> StartOutcome {
    let res = start();
    if let Err(e) = &res {
        route(e);
    }
    StartOutcome::of(&res)
}

/// Result of ▶ on the region bar (SPEC-036 AC-036-84): only the reason code,
/// never the technical `message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartOutcome {
    pub started: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

impl StartOutcome {
    pub fn of(res: &std::result::Result<PipelineState, StartError>) -> Self {
        match res {
            Ok(_) => Self {
                started: true,
                reason: None,
            },
            Err(e) => Self {
                started: false,
                reason: Some(e.reason),
            },
        }
    }
}

/// Where a refused start is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureRoute {
    /// Main window + permission guide (SPEC-002 AC-002-22).
    PermissionGuide,
    /// Main window on the Translate page + error toast (SPEC-001 AC-001-55).
    ShowMainWithToast,
    /// Notification only when the main window is hidden (SPEC-025 AC-025-19).
    Announce,
}

pub fn failure_route(reason: &str, show_window_on_error: bool) -> FailureRoute {
    if reason == crate::pipeline::permission::DENIED_REASON {
        FailureRoute::PermissionGuide
    } else if show_window_on_error {
        FailureRoute::ShowMainWithToast
    } else {
        FailureRoute::Announce
    }
}

pub fn start_error_toast(reason: &str) -> crate::toast::ToastPayload {
    crate::toast::ToastPayload::new(crate::toast::ToastKind::Error, reason)
        .with_key(format!("start-{reason}"))
}

type T<'a> = State<'a, Arc<Translation>>;

// ---------------------------------------------------------------- commands

#[tauri::command]
pub async fn pipeline_start(
    app: AppHandle,
    t: T<'_>,
) -> std::result::Result<PipelineState, StartError> {
    t.start(&app)
}

#[tauri::command]
pub async fn pipeline_pause(t: T<'_>) -> std::result::Result<PipelineState, String> {
    Ok(t.pause())
}

/// "Đóng băng bản dịch" (SPEC-039 AC-039-30..34).
#[tauri::command]
pub async fn pipeline_hold(
    app: AppHandle,
    t: T<'_>,
) -> std::result::Result<PipelineState, HoldError> {
    t.hold(&app)
}

/// "Dịch tiếp" (SPEC-039 AC-039-80, 85).
#[tauri::command]
pub async fn pipeline_resume(
    app: AppHandle,
    t: T<'_>,
) -> std::result::Result<PipelineState, StartError> {
    t.resume(&app, true) // the button: a refusal shows the main window
}

/// The overlay page reports whether any block is cut (SPEC-039 AC-039-07). Flags only.
#[tauri::command]
pub fn overlay_truncated(t: T<'_>, job_id: u64, any: bool) {
    t.hold.on_truncated(job_id, any);
}

#[tauri::command]
pub async fn pipeline_state(t: T<'_>) -> std::result::Result<PipelineState, String> {
    Ok(t.pipeline.state())
}

/// The result on screen, for a floating window that opened or refreshed after the
/// events: it shows it at once instead of waiting for a new frame.
#[tauri::command]
pub fn pipeline_last_result(
    latest: tauri::State<'_, Arc<crate::copy::LatestResult>>,
) -> Option<crate::copy::ResultReplay> {
    latest.replay()
}

#[tauri::command]
pub async fn pipeline_retranslate(t: T<'_>) -> std::result::Result<bool, String> {
    Ok(t.pipeline.retranslate())
}

#[tauri::command]
pub fn power_status(t: T<'_>) -> PowerInfo {
    t.power.info()
}

#[tauri::command]
pub async fn translate_ram_warning(
    t: T<'_>,
) -> std::result::Result<Option<crate::i18n::AppError>, String> {
    Ok(t.ram_warning())
}

/// AC-003-02: e.g. `ocr_no_vietnamese` (this computer can't read Vietnamese diacritics).
#[tauri::command]
pub async fn ocr_capability_warning(
    app: AppHandle,
    t: T<'_>,
) -> std::result::Result<Option<Vec<crate::i18n::AppError>>, String> {
    let source = app.state::<SettingsStore>().get().translate.source.lang();
    Ok(t.ocr.capability_warning(source))
}

/// The page the "Mở cài đặt ngôn ngữ Windows" button opens; only on Windows
/// (SPEC-003 AC-003-12, Q3).
pub fn language_settings_uri(windows: bool) -> Option<&'static str> {
    windows.then_some(crate::ocr::select::WINDOWS_LANGUAGE_SETTINGS_URI)
}

/// Opens Windows Settings → Language & region; does nothing elsewhere.
#[tauri::command]
pub fn ocr_open_language_settings(app: AppHandle) -> std::result::Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    match language_settings_uri(cfg!(windows)) {
        Some(uri) => app
            .opener()
            .open_url(uri, None::<&str>)
            .map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

#[tauri::command]
pub fn permission_status(t: T<'_>) -> PermissionStatus {
    t.permission.status()
}

#[tauri::command]
pub fn permission_open_settings(t: T<'_>) {
    t.permission.open_settings();
}

#[derive(Serialize)]
pub struct OverlaySupport {
    /// The overlay is left out of captures by the OS (no flicker, AC-007-08).
    pub excluded: bool,
}

#[tauri::command]
pub fn overlay_capture_support(t: T<'_>) -> OverlaySupport {
    OverlaySupport {
        excluded: t.overlay.strategy() == CaptureStrategy::Exclude,
    }
}

/// Last overlay blocks + finished translations, for an overlay page that opened
/// after they were announced (AC-007-02).
#[tauri::command]
pub fn overlay_snapshot(t: T<'_>) -> Option<OverlaySnapshot> {
    t.snapshot.get()
}

#[tauri::command]
pub async fn float_show(app: AppHandle, t: T<'_>) -> std::result::Result<(), String> {
    // AC-007-01: no floating result window in overlay mode, except while the
    // translation is frozen (AC-039-44).
    let display = app.state::<SettingsStore>().get().effective_display();
    t.hold.float_show(display, t.pipeline.is_held());
    Ok(())
}

#[tauri::command]
pub async fn float_hide(t: T<'_>) -> std::result::Result<(), String> {
    t.float.hide();
    Ok(())
}

#[tauri::command]
pub fn context_get(t: T<'_>) -> ContextState {
    t.engine.context.get()
}

#[tauri::command]
pub fn context_presets() -> Vec<Preset> {
    PRESETS.to_vec()
}

/// Saves the context and re-translates the line on screen (AC-004-08). The one
/// save path for every window (SPEC-038 AC-038-61): it also announces the change.
#[tauri::command]
pub async fn context_set(
    svc: State<'_, Arc<ContextService>>,
    text: String,
) -> std::result::Result<ContextState, String> {
    svc.set(&text)
}

#[tauri::command]
pub fn glossary_list(t: T<'_>) -> Vec<GlossaryEntry> {
    t.engine.glossary.list()
}

/// Async: a held translation is translated again on the tokio runtime (`tokio::spawn`);
/// a sync command runs on the main thread, where that panics and aborts the app.
#[tauri::command]
pub async fn glossary_upsert(
    t: T<'_>,
    entry: GlossaryEntry,
) -> std::result::Result<GlossaryEntry, String> {
    let out = t.engine.glossary.upsert(entry).map_err(|e| e.to_string());
    t.pipeline.retranslate_if_held_changed(); // AC-039-71
    out
}

/// Async for the same reason as [`glossary_upsert`].
#[tauri::command]
pub async fn glossary_delete(t: T<'_>, id: u64) -> std::result::Result<(), String> {
    let out = t.engine.glossary.delete(id).map_err(|e| e.to_string());
    t.pipeline.retranslate_if_held_changed();
    out
}

/// Async for the same reason as [`glossary_upsert`]: an import changes the
/// glossary like an edit, so a held translation is translated again (AC-039-71).
#[tauri::command]
pub async fn glossary_import_csv(
    t: T<'_>,
    csv: String,
) -> std::result::Result<ImportReport, String> {
    let out = t
        .engine
        .glossary
        .import_csv(&csv)
        .map_err(|e| e.to_string());
    t.pipeline.retranslate_if_held_changed();
    out
}

#[tauri::command]
pub fn glossary_export_csv(t: T<'_>) -> String {
    t.engine.glossary.export_csv()
}

#[cfg(test)]
mod tests {

    /// a sync `#[tauri::command]` runs on the main thread, where
    /// `Pipeline::retranslate` (`tokio::spawn`) panics and the release build aborts.
    /// Every command that translates again must be `async`.
    #[test]
    fn ac_039_71_flas_233_commands_that_retranslate_are_async() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut checked = 0;
        let mut sync_offenders = Vec::new();
        for f in files {
            let src = std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
            let mut rest = src.as_str();
            // Only the attribute at the start of a line (not this test's own text).
            const ATTR: &str = "\n#[tauri::command]\n";
            while let Some(at) = rest.find(ATTR) {
                rest = &rest[at + ATTR.len()..];
                let head_end = rest.find('{').unwrap_or(rest.len());
                let head = &rest[..head_end];
                // Body: from the first `{` to its matching `}`.
                let (mut depth, mut end) = (0usize, rest.len());
                for (i, c) in rest[head_end..].char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = head_end + i;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let body = &rest[head_end..end];
                if body.contains("retranslate") {
                    checked += 1;
                    if !head.contains("async fn") {
                        sync_offenders.push(format!("{}: {}", f.display(), head.trim()));
                    }
                }
            }
        }
        assert!(
            checked >= 3,
            "expected the retranslate commands to be found, got {checked}"
        );
        assert!(
            sync_offenders.is_empty(),
            "sync commands that retranslate: {sync_offenders:#?}"
        );
    }
    use super::*;

    /// every command that changes the glossary (add / edit, delete, CSV import)
    /// asks for a re-translation of the held line, like the other cases of AC-039-71.
    #[test]
    fn ac_039_71_every_glossary_change_retranslates_the_held_line() {
        let src = include_str!("pipeline_commands.rs").replace("\r\n", "\n");
        for name in ["glossary_upsert", "glossary_delete", "glossary_import_csv"] {
            let head = format!("pub async fn {name}(");
            let at = src
                .find(&head)
                .unwrap_or_else(|| panic!("{name} must be an async command"));
            let body = &src[at..];
            let end = body.find("\n}\n").expect("end of the command");
            assert!(
                body[..end].contains("retranslate_if_held_changed()"),
                "{name} must call retranslate_if_held_changed"
            );
        }
    }

    #[test]
    fn ac_004_01_model_path_is_the_gguf_file_of_the_active_model() {
        let dir = std::path::Path::new("/m/qwen");
        let files = ["README.md".to_string(), "sub/model.gguf".to_string()];
        assert_eq!(
            gguf_in(dir, &files),
            Some(dir.join("sub").join("model.gguf"))
        );
        assert_eq!(gguf_in(dir, &files[..1]), None);
    }

    #[test]
    fn ac_001_61_refused_start_from_the_selector_shows_main_with_a_toast() {
        use FailureRoute::*;
        // Missing permission always opens the guide (AC-001-54 / AC-002-22).
        assert_eq!(failure_route("permission_denied", true), PermissionGuide);
        assert_eq!(failure_route("permission_denied", false), PermissionGuide);
        // Model / region / update problems from the region UI (AC-001-55).
        for r in ["missing_translate_model", "no_region", "update_required"] {
            assert_eq!(failure_route(r, true), ShowMainWithToast, "{r}");
            // The plain shortcut keeps its notification behaviour.
            assert_eq!(failure_route(r, false), Announce, "{r}");
        }
        let t = start_error_toast("no_region");
        assert_eq!(t.kind, crate::toast::ToastKind::Error);
        assert_eq!(t.key.as_deref(), Some("start-no_region"));
    }

    #[test]
    fn ac_036_84_and_ac_036_101_toolbar_start_outcome_carries_only_the_reason_code() {
        let ok = StartOutcome::of(&Ok(PipelineState {
            status: Status::Watching,
            reason: None,
            message: None,
            last_change_ms: None,
            running: true,
        }));
        assert_eq!(
            serde_json::to_value(&ok).unwrap(),
            serde_json::json!({ "started": true })
        );
        for reason in [
            "no_region",
            "missing_translate_model",
            "permission_denied",
            "update_required",
        ] {
            let e = StartError {
                reason,
                message: "MOI_LOI_RIENG_TU_927".into(),
            };
            let out = StartOutcome::of(&Err(e));
            let v = serde_json::to_value(&out).unwrap();
            assert_eq!(v, serde_json::json!({ "started": false, "reason": reason }));
            assert!(!v.to_string().contains("MOI_LOI"), "no message in payload");
        }
    }

    #[test]
    fn ac_036_84_start_and_route_starts_once_and_routes_only_a_refusal() {
        let ok_state = || PipelineState {
            status: Status::Watching,
            reason: None,
            message: None,
            last_change_ms: None,
            running: true,
        };
        let (mut starts, mut routes) = (0, 0);
        let out = start_and_route(
            || {
                starts += 1;
                Ok(ok_state())
            },
            |_| routes += 1,
        );
        assert_eq!((starts, routes), (1, 0));
        assert!(out.started);
        let out = start_and_route(
            || {
                starts += 1;
                Err(StartError {
                    reason: "no_region",
                    message: "x".into(),
                })
            },
            |e| {
                routes += 1;
                assert_eq!(e.reason, "no_region");
            },
        );
        assert_eq!((starts, routes), (2, 1));
        assert_eq!(out.reason, Some("no_region"));
    }

    #[test]
    fn ac_001_54_toolbar_start_without_screen_permission_opens_the_permission_guide() {
        use FailureRoute::PermissionGuide;
        // The bar asks for the main window (`show_window_on_error = true`), but a
        // missing permission is routed to the guide exactly like the shortcut.
        assert_eq!(
            failure_route(crate::pipeline::permission::DENIED_REASON, true),
            PermissionGuide
        );
        assert_eq!(
            failure_route(crate::pipeline::permission::DENIED_REASON, false),
            PermissionGuide
        );
    }

    #[test]
    fn ac_001_55_toolbar_start_refusals_show_the_main_window_with_the_matching_error() {
        use FailureRoute::{Announce, ShowMainWithToast};
        for reason in ["missing_translate_model", "no_region", "update_required"] {
            assert_eq!(failure_route(reason, true), ShowMainWithToast, "{reason}");
            // The bar is not the shortcut: the error toast is keyed by the reason.
            let t = start_error_toast(reason);
            assert_eq!(t.kind, crate::toast::ToastKind::Error);
            assert_eq!(t.code, reason);
            assert_eq!(t.key, Some(format!("start-{reason}")));
            assert_eq!(failure_route(reason, false), Announce, "{reason}");
        }
    }
}

#[cfg(test)]
mod ocr_only_tests {
    use super::*;
    use crate::overlay::{OverlayController, OverlayHost, OverlayWindowSpec};
    use std::sync::atomic::AtomicUsize;

    fn facts() -> PreflightFacts {
        PreflightFacts {
            blocked: false,
            permission_denied: false,
            ocr_model_missing: false,
            ocr_unreadable: None,
            runtime_missing: false,
            translate_model_missing: false,
        }
    }

    type Tweak = fn(&mut PreflightFacts);

    fn reason(ocr_only: bool, f: PreflightFacts) -> Option<&'static str> {
        preflight_check(ocr_only, f).err().map(|e| e.reason)
    }

    /// AC-040-10: three missing translation pieces do not stop "read text only";
    /// the update gate, the screen permission and the OCR model still do.
    #[test]
    fn ac_040_10_ocr_only_needs_no_translation_model_or_runtime() {
        let cases: [(&str, Tweak); 2] = [
            ("missing_translator_runtime", |f| f.runtime_missing = true),
            ("missing_translate_model", |f| {
                f.translate_model_missing = true
            }),
        ];
        for (want, set) in cases {
            let mut f = facts();
            set(&mut f);
            assert_eq!(reason(false, f), Some(want), "translating still refuses");
            let mut f = facts();
            set(&mut f);
            assert_eq!(reason(true, f), None, "{want} does not stop reading text");
        }
        let still: [(&str, Tweak); 3] = [
            ("update_required", |f| f.blocked = true),
            ("permission_denied", |f| f.permission_denied = true),
            ("missing_ocr_model", |f| f.ocr_model_missing = true),
        ];
        for (want, set) in still {
            let mut f = facts();
            set(&mut f);
            assert_eq!(reason(true, f), Some(want));
        }
    }

    /// AC-003-12 / 13: an unreadable fixed source refuses, with the language in the
    /// reason, also for "read text only".
    #[test]
    fn ac_003_12_unreadable_source_refuses_translate_and_ocr_only() {
        for (lang, want) in [
            (Lang::Ja, "ocr_unreadable_ja"),
            (Lang::En, "ocr_unreadable_en"),
            (Lang::Vi, "ocr_unreadable_vi"),
        ] {
            for ocr_only in [false, true] {
                let mut f = facts();
                f.ocr_unreadable = Some(lang);
                assert_eq!(reason(ocr_only, f), Some(want), "ocr_only={ocr_only}");
            }
        }
        assert_eq!(reason(false, facts()), None);
    }

    #[test]
    fn ac_003_13_refusal_reasons_are_start_refusal_reasons() {
        for r in [
            "ocr_unreadable_ja",
            "ocr_unreadable_en",
            "ocr_unreadable_vi",
        ] {
            assert!(crate::toast::START_REFUSAL_REASONS.contains(&r), "{r}");
        }
    }

    /// AC-003-12: the Windows-only settings page for the button.
    #[test]
    fn ac_003_12_language_settings_uri_only_on_windows() {
        assert_eq!(
            language_settings_uri(true),
            Some("ms-settings:regionlanguage")
        );
        assert_eq!(language_settings_uri(false), None);
    }

    /// AC-003-20: the order of the refusals.
    #[test]
    fn ac_003_20_preflight_order_puts_unreadable_after_ocr_model_before_translation() {
        let all = || PreflightFacts {
            blocked: true,
            permission_denied: true,
            ocr_model_missing: true,
            ocr_unreadable: Some(Lang::Ja),
            runtime_missing: true,
            translate_model_missing: true,
        };
        let mut f = all();
        assert_eq!(reason(false, all()), Some("update_required"));
        f.blocked = false;
        assert_eq!(reason(false, f), Some("permission_denied"));
        let mut f = all();
        f.blocked = false;
        f.permission_denied = false;
        assert_eq!(reason(false, f), Some("missing_ocr_model"));
        let mut f = all();
        f.blocked = false;
        f.permission_denied = false;
        f.ocr_model_missing = false;
        assert_eq!(reason(false, f), Some("ocr_unreadable_ja"));
        let mut f = all();
        f.blocked = false;
        f.permission_denied = false;
        f.ocr_model_missing = false;
        f.ocr_unreadable = None;
        assert_eq!(reason(false, f), Some("missing_translator_runtime"));
        let mut f = all();
        f.blocked = false;
        f.permission_denied = false;
        f.ocr_model_missing = false;
        f.ocr_unreadable = None;
        f.runtime_missing = false;
        assert_eq!(reason(false, f), Some("missing_translate_model"));
    }

    /// AC-040-46: reading text needs no translation model.
    #[test]
    fn ac_040_46_ocr_only_runs_without_a_translation_model() {
        let mut f = facts();
        f.translate_model_missing = true;
        assert_eq!(reason(true, f), None);
    }

    #[derive(Default)]
    struct CountingHost {
        shows: AtomicUsize,
        hides: AtomicUsize,
    }
    impl OverlayHost for CountingHost {
        fn show(&self, _spec: &OverlayWindowSpec) {
            self.shows.fetch_add(1, Ordering::SeqCst);
        }
        fn hide(&self) {
            self.hides.fetch_add(1, Ordering::SeqCst);
        }
        fn set_capture_hidden(&self, _hidden: bool) {}
    }

    fn region() -> PhysicalRegion {
        PhysicalRegion {
            x: 0,
            y: 0,
            width: 100,
            height: 50,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: 1.0,
        }
    }

    /// What `apply_display` does with the mode in effect.
    fn apply(ctl: &OverlayController, s: &crate::settings::Settings) {
        if s.effective_display() == DisplayMode::Overlay {
            ctl.show(&region());
        } else {
            ctl.hide();
        }
    }

    /// AC-040-22: with `display = overlay` and "read text only" on, the mode in
    /// effect is the panel (no overlay opens, an open one closes once) and the
    /// saved `translate.display` is not touched.
    #[test]
    fn ac_040_22_ocr_only_never_opens_the_overlay_and_keeps_the_saved_display() {
        let mut s = crate::settings::Settings::default();
        s.translate.display = DisplayMode::Overlay;
        assert_eq!(s.effective_display(), DisplayMode::Overlay);
        let host = Arc::new(CountingHost::default());
        let ctl = OverlayController::new(host.clone(), CaptureStrategy::Exclude);
        apply(&ctl, &s); // overlay mode: opens
        assert_eq!(host.shows.load(Ordering::SeqCst), 1);
        s.translate.ocr_only = true;
        assert_eq!(s.effective_display(), DisplayMode::Panel);
        assert_eq!(s.translate.display, DisplayMode::Overlay, "file unchanged");
        apply(&ctl, &s); // switched on while open: hides once
        apply(&ctl, &s);
        assert_eq!(host.hides.load(Ordering::SeqCst), 1);
        assert_eq!(host.shows.load(Ordering::SeqCst), 1, "no new show");
        // Started in "read text only": the overlay never opens.
        let host2 = Arc::new(CountingHost::default());
        let ctl2 = OverlayController::new(host2.clone(), CaptureStrategy::Exclude);
        apply(&ctl2, &s);
        assert_eq!(host2.shows.load(Ordering::SeqCst), 0);
    }
}

#[cfg(test)]
mod gguf_tests {
    use super::*;

    #[test]
    fn ac_026_20_split_gguf_is_loaded_through_its_first_part() {
        let dir = std::path::Path::new("/m/x");
        let files: Vec<String> = [
            "m-00002-of-00003.gguf",
            "m-00003-of-00003.gguf",
            "m-00001-of-00003.gguf",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            gguf_in(dir, &files),
            Some(dir.join("m-00001-of-00003.gguf"))
        );
        let single = vec!["model.gguf".to_string()];
        assert_eq!(gguf_in(dir, &single), Some(dir.join("model.gguf")));
        assert_eq!(gguf_in(dir, &["a.onnx".to_string()]), None);
    }
}
