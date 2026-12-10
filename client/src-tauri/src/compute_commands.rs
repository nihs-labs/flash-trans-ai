//! Tauri glue for the device choice (SPEC-044): the commands
//! `compute_devices` / `compute_redetect` / `compute_retry_gpu`, the event
//! `compute://fallback`, the device in `translate://model`, and the restart
//! when the setting changes.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::compute::detect::{ComputeService, DetectError};
use crate::compute::{
    ComputeDevice, DeviceInfo, DeviceKind, DeviceNote, EffectiveDevice, FallbackReason, GpuBackend,
    GpuDevice, usable_gpus,
};
use crate::pipeline_commands::Translation;
use crate::settings::SettingsStore;
use crate::toast::{ToastKind, ToastPayload};
use crate::translate::explainer::ExplainerHost;
use crate::translate::llama::ModelState;

/// A GPU process was given up for the CPU (SPEC-044 AC-044-33).
pub const EVENT_FALLBACK: &str = "compute://fallback";
/// A request may run this long after the setting changed before it is cut and
/// run again on the new process (AC-044-29).
pub const APPLY_GRACE: Duration = Duration::from_millis(30_000);

/// `translate://model` / `explain://model` with the device (AC-044-43).
#[derive(Serialize, Clone)]
struct ReadyPayload<'a> {
    state: ModelState,
    device: &'a DeviceInfo,
}

pub fn emit_ready(app: &AppHandle, event: &str, device: &DeviceInfo) {
    let _ = app.emit(
        event,
        ReadyPayload {
            state: ModelState::Ready,
            device,
        },
    );
}

#[derive(Serialize, Clone)]
struct FallbackPayload {
    reason: &'static str,
    from: DeviceKind,
}

pub fn emit_fallback(app: &AppHandle, reason: FallbackReason, from: DeviceKind) {
    let _ = app.emit(
        EVENT_FALLBACK,
        FallbackPayload {
            reason: reason.code(),
            from,
        },
    );
}

/// "Không tìm thấy GPU — model đang chạy bằng CPU." once per session (AC-044-56).
pub fn emit_no_gpu(app: &AppHandle) {
    crate::toast::emit(
        app,
        &ToastPayload::new(ToastKind::Info, "compute_no_gpu").with_key("compute-no-gpu"),
    );
}

/// What the running process uses, for Settings (AC-044-14, 23, 24).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EffectiveView {
    pub kind: DeviceKind,
    pub backend: Option<GpuBackend>,
    pub name: String,
    pub gpu_layers: u32,
    pub total_layers: u32,
    pub note: Option<DeviceNote>,
}

impl From<&EffectiveDevice> for EffectiveView {
    fn from(d: &EffectiveDevice) -> Self {
        let info = DeviceInfo::new(d, 0);
        Self {
            kind: d.kind,
            backend: d.backend,
            name: d.name.clone(),
            gpu_layers: info.gpu_layers,
            total_layers: d.total_layers,
            note: d.note,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LastSpeed {
    pub tokens_per_s: f64,
    pub kind: DeviceKind,
}

/// Answer of `compute_devices`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ComputeStatus {
    /// GPUs that can be used. Empty = the whole setting row is hidden (AC-044-13).
    pub devices: Vec<GpuDevice>,
    pub selected: ComputeDevice,
    /// The device the translation model uses (or would use); `None` without a model.
    pub effective: Option<EffectiveView>,
    pub detect_error: Option<DetectError>,
    /// The session fell back to the CPU after a GPU failure.
    pub gpu_disabled: bool,
    pub last_speed: Option<LastSpeed>,
}

async fn status(app: &AppHandle, again: bool) -> ComputeStatus {
    let selected = app
        .state::<SettingsStore>()
        .get()
        .performance
        .compute_device;
    let detection = match app.try_state::<Arc<ComputeService>>() {
        Some(svc) if again => svc.redetect().await,
        Some(svc) => svc.detect_for_settings().await,
        None => crate::compute::detect::Detection {
            devices: Vec::new(),
            error: None,
        },
    };
    let mut out = ComputeStatus {
        devices: usable_gpus(&detection.devices),
        selected,
        effective: None,
        detect_error: detection.error,
        gpu_disabled: false,
        last_speed: None,
    };
    if let Some(t) = app.try_state::<Arc<Translation>>() {
        let sidecar = t.engine.sidecar();
        out.gpu_disabled = sidecar.gpu_disabled();
        out.last_speed = sidecar.last_speed().map(|(v, kind)| LastSpeed {
            tokens_per_s: v,
            kind,
        });
        if let Ok(cfg) = t.engine.config().sidecar_config() {
            out.effective = Some((&sidecar.effective_device(&cfg).await).into());
        }
    }
    out
}

/// Opening Settings > Performance: finds the GPUs once (AC-044-05) and says
/// which device the model uses and how fast the last answer was (AC-044-46).
#[tauri::command]
pub async fn compute_devices(app: AppHandle) -> ComputeStatus {
    status(&app, false).await
}

/// "Kiểm tra lại GPU": drops the cache and looks again (AC-044-10).
#[tauri::command]
pub async fn compute_redetect(app: AppHandle) -> ComputeStatus {
    status(&app, true).await
}

/// "Thử lại GPU" in the toast: tries the GPU again after a fallback (AC-044-35).
#[tauri::command]
pub async fn compute_retry_gpu(app: AppHandle) -> ComputeStatus {
    apply_change(&app).await;
    status(&app, false).await
}

/// Last value of the setting the processes were told about.
pub struct ComputeApplied(pub Mutex<ComputeDevice>);

/// `settings://changed`: when the device choice changed, the running processes
/// move to it (AC-044-28..30). Cheap when nothing changed.
pub fn on_settings_changed(app: &AppHandle) {
    let now = app
        .state::<SettingsStore>()
        .get()
        .performance
        .compute_device;
    let Some(applied) = app.try_state::<ComputeApplied>() else {
        return;
    };
    {
        let mut last = applied.0.lock().unwrap_or_else(|p| p.into_inner());
        if *last == now {
            return;
        }
        *last = now;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move { apply_change(&app).await });
}

/// One change at a time: two quick changes must not run side by side, or the
/// one that gets the lock last could write an older setting.
static APPLY_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Runs `run` alone, with the setting read AFTER the gate is taken, so the
/// newest choice always wins whichever task gets the gate first.
async fn serialized<R, Fut>(
    gate: &tokio::sync::Mutex<()>,
    read: impl FnOnce() -> ComputeDevice,
    run: impl FnOnce(ComputeDevice) -> Fut,
) -> R
where
    Fut: std::future::Future<Output = R>,
{
    let _one = gate.lock().await;
    let setting = read();
    run(setting).await
}

/// Moves the translation process, and the explanation one, to the device the
/// setting asks for once their running request is done (AC-044-29), then loads
/// the model again at once when translating is on (AC-044-28).
async fn apply_change(app: &AppHandle) {
    serialized(
        &APPLY_GATE,
        || {
            app.state::<SettingsStore>()
                .get()
                .performance
                .compute_device
        },
        |setting| apply_with(app, setting),
    )
    .await;
}

async fn apply_with(app: &AppHandle, setting: ComputeDevice) {
    let mut moved = false;
    let mut translating = false;
    let mut warm = None;
    if let Some(t) = app.try_state::<Arc<Translation>>() {
        let t: Arc<Translation> = t.inner().clone();
        let sidecar = t.engine.sidecar();
        moved = match t.engine.config().sidecar_config() {
            Ok(mut cfg) => {
                cfg.compute = setting;
                sidecar.apply_device_change(&cfg, APPLY_GRACE).await
            }
            Err(_) => {
                // No model yet: the next start still has to use the new setting.
                sidecar.clear_gpu_fallback();
                sidecar.set_applied(setting).await;
                false
            }
        };
        translating =
            t.pipeline.is_running() && !app.state::<SettingsStore>().get().translate.ocr_only;
        warm = Some(t);
    }
    if let Some(host) = app.try_state::<Arc<ExplainerHost>>() {
        host.apply_device_change(setting, APPLY_GRACE).await;
    }
    if moved
        && translating
        && let Some(t) = warm
    {
        t.engine.warm_up().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn ac_044_29_two_quick_changes_run_one_after_the_other_and_the_newest_wins() {
        let gate = Arc::new(tokio::sync::Mutex::new(()));
        let setting = Arc::new(Mutex::new(ComputeDevice::Gpu));
        let applied = Arc::new(Mutex::new(Vec::<ComputeDevice>::new()));
        let task = |gate: Arc<tokio::sync::Mutex<()>>| {
            let (setting, applied) = (setting.clone(), applied.clone());
            tokio::spawn(async move {
                serialized(
                    &gate,
                    || *setting.lock().unwrap(),
                    |s| async move {
                        // A slow change (a long stream to wait for).
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        applied.lock().unwrap().push(s);
                    },
                )
                .await
            })
        };
        // X is chosen and its change starts; Y is chosen while X waits; Y's
        // task is the one that takes the gate after it.
        let first = task(gate.clone());
        tokio::time::sleep(Duration::from_millis(30)).await;
        *setting.lock().unwrap() = ComputeDevice::Cpu;
        let second = task(gate.clone());
        first.await.unwrap();
        second.await.unwrap();
        let seen = applied.lock().unwrap().clone();
        assert_eq!(seen, [ComputeDevice::Gpu, ComputeDevice::Cpu]);
        assert_eq!(
            seen.last(),
            Some(&ComputeDevice::Cpu),
            "the newest is applied last"
        );
        // A task that waits for the gate reads the setting only after it:
        // chosen while it waited, Hybrid is what it applies.
        let gate2 = gate.clone();
        let held = tokio::spawn(async move {
            let _g = gate2.lock().await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        let third = task(gate.clone());
        tokio::time::sleep(Duration::from_millis(10)).await;
        *setting.lock().unwrap() = ComputeDevice::Hybrid;
        held.await.unwrap();
        third.await.unwrap();
        assert_eq!(applied.lock().unwrap().last(), Some(&ComputeDevice::Hybrid));
    }
}
