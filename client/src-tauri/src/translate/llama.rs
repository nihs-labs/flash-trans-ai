//! llama.cpp `llama-server` sidecar (SPEC-004 AC-01..04, AC-14, AC-15).
//!
//! The server only listens on 127.0.0.1 with a random port and a random API
//! key. Process spawning sits behind [`ProcessHost`] so tests can substitute a
//! fake server.

use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::prompt::ChatPayload;
use crate::compute::detect::ComputeService;
use crate::compute::{
    ComputeDevice, DeviceInfo, DeviceKind, EffectiveDevice, FallbackReason, SessionFlags,
    classify_stderr, resolve_device, usable_gpus,
};
use crate::error::{CoreError, Result};
use crate::net::LoopbackClient;
use crate::sandbox::{SandboxBackend, SandboxPolicy, SandboxStatus, SpawnSpec};

pub const CRASH_MESSAGE: &str = "the translation model stopped unexpectedly";
const MAX_RESTARTS_PER_MINUTE: usize = 2;
const PROCESS_NAME: &str = "llama-server";

fn err(msg: impl Into<String>) -> CoreError {
    CoreError::Translate(msg.into())
}

/// What a child wrote when it was started with `capture_output`: all of stdout
/// and the last 64 KiB of stderr (SPEC-044). Never logged or stored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChildOutput {
    pub stdout: String,
    pub stderr_tail: String,
}

/// A running child process.
pub trait ChildProc: Send {
    fn pid(&self) -> u32;
    fn alive(&mut self) -> bool;
    fn kill(&mut self);
    /// Exit code once the process has ended (for the log, SPEC-027 AC-027-21).
    fn exit_code(&mut self) -> Option<i32> {
        None
    }
    /// The captured output (empty when not captured).
    fn output(&mut self) -> ChildOutput {
        ChildOutput::default()
    }
}

pub trait ProcessHost: Send + Sync {
    /// Starts `program` inside the sandbox described by `policy` (SPEC-027).
    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        policy: &SandboxPolicy,
    ) -> Result<Box<dyn ChildProc>>;
    /// What the sandbox can do here. `blocks_start()` = do not spawn at all
    /// (AC-027-14).
    fn sandbox_status(&self) -> SandboxStatus {
        SandboxStatus::active("mock")
    }
    /// Kills a leftover process from a previous run, but only if it really is
    /// `expected_name` (pid files can be stale and pids get reused).
    fn kill_stale(&self, pid: u32, expected_name: &str);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarConfig {
    pub model_id: String,
    /// `prompt_family` of the catalog entry (SPEC-026 AC-026-22).
    pub prompt_family: Option<String>,
    pub model_path: PathBuf,
    /// Threads the next process is started with (lowered by battery saver).
    pub threads: u32,
    /// Threads the user's settings ask for. Only this one — not `threads` —
    /// decides whether a running process must restart, so plugging / unplugging
    /// never reloads the model (SPEC-021 AC-021-38).
    pub threads_setting: u32,
    pub ctx_size: u32,
    /// `performance.compute_device` (SPEC-044). The effective device is worked
    /// out when the process starts (`Sidecar::endpoint`).
    pub compute: ComputeDevice,
}

impl SidecarConfig {
    /// A process started with `self` can serve `other` (AC-004-02, AC-021-38).
    fn same_process(&self, other: &Self) -> bool {
        self.model_id == other.model_id
            && self.model_path == other.model_path
            && self.ctx_size == other.ctx_size
            && self.threads_setting == other.threads_setting
    }
}

/// Threads while battery saver is on: half the physical cores, never more than
/// the user's own choice (AC-021-37).
pub fn battery_threads(setting: u32, physical_cores: u32) -> u32 {
    effective_threads(setting, physical_cores).min((physical_cores / 2).max(1))
}

/// Model load state for the UI (`translate://model`, SPEC-021 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    Unloaded,
    Loading,
    Ready,
}

pub trait ModelEvents: Send + Sync {
    fn state(&self, s: ModelState);
    /// The process is ready, running on `device` (`translate://model`, AC-044-43).
    fn ready(&self, device: &DeviceInfo) {
        let _ = device;
        self.state(ModelState::Ready);
    }
    /// A GPU process was given up for the CPU (`compute://fallback`, AC-044-33).
    fn fallback(&self, reason: FallbackReason, from: DeviceKind) {
        let _ = (reason, from);
    }
    /// The saved choice needs a GPU but none was found (AC-044-56), once per session.
    fn no_gpu(&self) {}
}

/// Speed of the newest answer (`timings.predicted_per_second`, AC-044-46).
/// Lives in RAM only.
#[derive(Debug, Default)]
pub struct SpeedCell {
    /// `f64` bits; 0 = no answer yet.
    bits: std::sync::atomic::AtomicU64,
    /// 0 cpu, 1 gpu, 2 hybrid.
    kind: std::sync::atomic::AtomicU8,
}

impl SpeedCell {
    fn set(&self, tokens_per_s: f64) {
        self.bits
            .store(tokens_per_s.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
    fn set_kind(&self, k: DeviceKind) {
        let v = match k {
            DeviceKind::Cpu => 0,
            DeviceKind::Gpu => 1,
            DeviceKind::Hybrid => 2,
        };
        self.kind.store(v, std::sync::atomic::Ordering::Relaxed);
    }
    fn get(&self) -> Option<(f64, DeviceKind)> {
        let v = f64::from_bits(self.bits.load(std::sync::atomic::Ordering::Relaxed));
        if v <= 0.0 {
            return None;
        }
        let k = match self.kind.load(std::sync::atomic::Ordering::Relaxed) {
            1 => DeviceKind::Gpu,
            2 => DeviceKind::Hybrid,
            _ => DeviceKind::Cpu,
        };
        Some((v, k))
    }
}

impl PartialEq for SpeedCell {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for SpeedCell {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub base_url: String,
    pub api_key: String,
    pub speed: Arc<SpeedCell>,
}

/// `performance.cpu_threads`: 0 = physical cores − 1, at least 1 (AC-004-01).
pub fn effective_threads(setting: u32, physical_cores: u32) -> u32 {
    if setting == 0 {
        physical_cores.saturating_sub(1).max(1)
    } else {
        setting
    }
}

fn random_key() -> String {
    let mut out = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default(),
        );
        h.write_usize(&out as *const _ as usize);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| err(e.to_string()))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| err(e.to_string()))
}

/// Flags that would let `llama-server` fetch a model or write files by itself
/// (AC-027-13). `sidecar_args` never produces them.
pub const FORBIDDEN_FLAGS: [&str; 10] = [
    "-hf",
    "-hfr",
    "-hff",
    "-hft",
    "--hf-repo",
    "--hf-file",
    "--hf-token",
    "-mu",
    "--model-url",
    "--slot-save-path",
];

/// The command line of `llama-server`: always `--host 127.0.0.1`, an absolute
/// model path, no network or file options (AC-027-13), and the device flags of
/// SPEC-044 (AC-044-20..22).
pub fn sidecar_args(
    cfg: &SidecarConfig,
    device: &EffectiveDevice,
    port: u16,
    key: &str,
) -> Result<Vec<String>> {
    if !cfg.model_path.is_absolute() {
        return Err(err("the model path must be absolute"));
    }
    let mut args: Vec<String> = [
        "-m",
        &cfg.model_path.to_string_lossy(),
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--api-key",
        key,
        "-t",
        &cfg.threads.to_string(),
        "-c",
        &cfg.ctx_size.to_string(),
        // KV cache in 8 bits (needs flash attention): about half the RAM
        // of f16 with no measurable quality loss (SPEC-021 Q2).
        "-ctk",
        "q8_0",
        "-ctv",
        "q8_0",
        "-fa",
        "on",
        "-np",
        "1",
        "--no-webui",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    match (device.kind, &device.device_id) {
        (DeviceKind::Gpu, Some(id)) => {
            args.extend(["-ngl".into(), "999".into(), "--device".into(), id.clone()]);
        }
        (DeviceKind::Hybrid, Some(id)) => {
            args.extend([
                "-ngl".into(),
                device.n_gpu_layers.to_string(),
                "--device".into(),
                id.clone(),
            ]);
        }
        // `-ngl 0` alone still pushes the prompt work to the GPU (ADR-019 S1).
        _ => args.extend(["-ngl".into(), "0".into(), "--device".into(), "none".into()]),
    }
    Ok(args)
}

/// What the log says about an unexpected exit (AC-027-21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitNote {
    pub code: Option<i32>,
    pub mechanism: String,
}

struct Running {
    cfg: SidecarConfig,
    device: EffectiveDevice,
    endpoint: Endpoint,
    child: Box<dyn ChildProc>,
}

/// How a start failed (SPEC-044): a process that died before `/health` may be
/// a GPU problem the CPU can answer.
enum Launch {
    Died(String),
    Failed(CoreError),
}

pub struct Sidecar {
    host: Arc<dyn ProcessHost>,
    program: PathBuf,
    pidfile: PathBuf,
    /// Private temp dir of the sidecar, emptied at start-up (SPEC-027 §6.2).
    scratch_dir: PathBuf,
    /// macOS: where the private Metal cache lives (`Some(None)` = none
    /// available); `None` = ask the system (SPEC-027 §4.5). Tests set it.
    user_cache_dir: Option<Option<PathBuf>>,
    /// When set, the model file must live under it (AC-027-13).
    models_root: Option<PathBuf>,
    last_exit: Mutex<Option<ExitNote>>,
    http: LoopbackClient,
    health_timeout: Duration,
    running: Mutex<Option<Running>>,
    crashes: Mutex<VecDeque<Instant>>,
    /// Serialises starts so two jobs never spawn two servers.
    start: tokio::sync::Mutex<()>,
    /// Requests running right now (translate, warm-up, explain).
    inflight: AtomicUsize,
    /// Counts `unload_now` calls: a start that sees it change while it was
    /// loading stops the new process (SPEC-045: the RAM was asked back).
    stops: AtomicUsize,
    last_activity: Mutex<tokio::time::Instant>,
    events: Mutex<Option<Arc<dyn ModelEvents>>>,
    /// Device detection shared with the other process (SPEC-044). `None` = CPU only.
    compute: Option<Arc<ComputeService>>,
    speed: Arc<SpeedCell>,
    /// The device setting the processes were started with. Only
    /// `apply_device_change` moves it (after the running request is done), so a
    /// request that asks for the process again never reloads it half way and a
    /// retry after a cut runs on the new device (SPEC-044 AC-044-29).
    applied: Mutex<Option<ComputeDevice>>,
}

/// Marks the sidecar busy while alive; when dropped the idle timer restarts.
pub struct Busy<'a>(&'a Sidecar);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.inflight.fetch_sub(1, Ordering::SeqCst);
        self.0.touch();
    }
}

impl Sidecar {
    pub fn new(host: Arc<dyn ProcessHost>, program: PathBuf, pidfile: PathBuf) -> Self {
        let scratch_dir = pidfile
            .parent()
            .map(|d| d.join("sidecar-tmp"))
            .unwrap_or_else(|| PathBuf::from("sidecar-tmp"));
        Self {
            host,
            program,
            pidfile,
            scratch_dir,
            user_cache_dir: None,
            models_root: None,
            last_exit: Mutex::new(None),
            http: LoopbackClient::new(),
            health_timeout: Duration::from_secs(60),
            running: Mutex::new(None),
            crashes: Mutex::new(VecDeque::new()),
            start: tokio::sync::Mutex::new(()),
            inflight: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
            last_activity: Mutex::new(tokio::time::Instant::now()),
            events: Mutex::new(None),
            compute: None,
            speed: Arc::new(SpeedCell::default()),
            applied: Mutex::new(None),
        }
    }

    /// Lets the process use a GPU when the setting says so (SPEC-044).
    pub fn with_compute(mut self, service: Arc<ComputeService>) -> Self {
        self.compute = Some(service);
        self
    }

    pub fn compute(&self) -> Option<&Arc<ComputeService>> {
        self.compute.as_ref()
    }

    /// The device of the running process.
    pub fn running_device(&self) -> Option<EffectiveDevice> {
        self.lock().as_ref().map(|r| r.device.clone())
    }

    /// What the UI shows for the running process.
    pub fn running_device_info(&self) -> Option<DeviceInfo> {
        self.lock()
            .as_ref()
            .map(|r| DeviceInfo::new(&r.device, r.cfg.threads))
    }

    /// Tokens per second of the newest answer and the device that gave it.
    pub fn last_speed(&self) -> Option<(f64, DeviceKind)> {
        self.speed.get()
    }

    /// The session turned the GPU off after a failure of either process
    /// (AC-044-35, AC-044-64: one flag for both).
    pub fn gpu_disabled(&self) -> bool {
        self.compute.as_ref().is_some_and(|c| c.gpu_disabled())
    }

    /// "Thử lại GPU" / the user changed the setting: both processes try the
    /// GPU again at their next start (AC-044-35, AC-044-66).
    pub fn clear_gpu_fallback(&self) {
        if let Some(c) = &self.compute {
            c.clear_gpu_fallback();
        }
    }

    fn events(&self) -> Option<Arc<dyn ModelEvents>> {
        self.events
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn disable_gpu(&self, reason: FallbackReason, from: DeviceKind) {
        if let Some(c) = &self.compute {
            c.disable_gpu();
        }
        // The code only (AC-044-39): never the stderr text.
        tracing::warn!(
            reason = reason.code(),
            "GPU not used any more in this session"
        );
        if let Some(e) = self.events() {
            e.fallback(reason, from);
        }
    }

    /// A GPU process died by itself; true when that is the second death of
    /// either process within a minute (AC-044-36, AC-044-65).
    fn gpu_died_twice(&self) -> bool {
        self.compute.as_ref().is_some_and(|c| c.note_gpu_death())
    }

    /// The device `setting` gives on this machine. The flag is true when the
    /// choice needs a GPU and there is none (AC-044-56). Looks for the GPU
    /// only when it has to (a start, Settings, a setting change), never while
    /// a process of the right configuration is serving requests.
    async fn effective_for(
        &self,
        cfg: &SidecarConfig,
        setting: ComputeDevice,
    ) -> (EffectiveDevice, bool) {
        let Some(svc) = &self.compute else {
            return (EffectiveDevice::cpu(), false);
        };
        if setting == ComputeDevice::Cpu || self.gpu_disabled() {
            return (EffectiveDevice::cpu(), false);
        }
        let det = svc.detect().await;
        let meta = svc.model_meta(&cfg.model_path);
        let device = resolve_device(
            setting,
            &det.devices,
            &meta,
            SessionFlags::default(),
            cfg!(target_arch = "aarch64"),
        );
        let wants_gpu = matches!(setting, ComputeDevice::Gpu | ComputeDevice::Hybrid);
        let no_gpu = wants_gpu && usable_gpus(&det.devices).is_empty();
        (device, no_gpu)
    }

    /// The device `cfg` would run on right now (Settings, AC-044-14).
    pub async fn effective_device(&self, cfg: &SidecarConfig) -> EffectiveDevice {
        self.effective_for(cfg, cfg.compute).await.0
    }

    /// Records the setting the next start uses, when nothing has to be moved
    /// (no process running, no model, no config): a later start must not
    /// use an older value. Waits for a start in progress.
    pub async fn set_applied(&self, setting: ComputeDevice) {
        let _start = self.start.lock().await;
        *self.applied.lock().unwrap_or_else(|p| p.into_inner()) = Some(setting);
    }

    /// The setting changed (SPEC-044 AC-044-28..30): when the effective device
    /// is another one, wait until the running request is done (at most
    /// `grace`), then stop the process so the next request (or the warm-up the
    /// caller starts) loads the new one. Requests that come in while waiting
    /// are served by the running process. A request still running after
    /// `grace` is cut; the engine runs it again on the new process
    /// (AC-044-29). Returns whether it stopped a process. A restart for this
    /// reason is not a crash and does not use up the restart budget
    /// (AC-044-32).
    pub async fn apply_device_change(&self, cfg: &SidecarConfig, grace: Duration) -> bool {
        self.clear_gpu_fallback();
        let (wanted, _) = self.effective_for(cfg, cfg.compute).await;
        let differs =
            |s: &Self, w: &EffectiveDevice| s.running_device().is_some_and(|d| !d.same_launch(w));
        let deadline = Instant::now() + grace;
        loop {
            while differs(self, &wanted)
                && self.inflight.load(Ordering::SeqCst) > 0
                && Instant::now() < deadline
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let start = self.start.lock().await;
            // A request may have slipped in while we waited for the lock: let
            // it finish (the lock is released) unless the time is up.
            if differs(self, &wanted)
                && self.inflight.load(Ordering::SeqCst) > 0
                && Instant::now() < deadline
            {
                drop(start);
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
            // From here no start can run: the new setting and the process agree.
            *self.applied.lock().unwrap_or_else(|p| p.into_inner()) = Some(cfg.compute);
            let (wanted, _) = self.effective_for(cfg, cfg.compute).await;
            let stop = differs(self, &wanted);
            let stopped = stop && self.unload_now();
            drop(start);
            return stopped;
        }
    }

    pub fn set_events(&self, e: Arc<dyn ModelEvents>) {
        *self.events.lock().unwrap_or_else(|p| p.into_inner()) = Some(e);
    }

    fn emit(&self, s: ModelState) {
        let e = self
            .events
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(e) = e {
            e.state(s);
        }
    }

    fn touch(&self) {
        *self.last_activity.lock().unwrap_or_else(|p| p.into_inner()) = tokio::time::Instant::now();
    }

    /// Hold while a request is in flight: the sidecar is never unloaded then
    /// (AC-021-17).
    pub fn busy(&self) -> Busy<'_> {
        self.inflight.fetch_add(1, Ordering::SeqCst);
        self.touch();
        Busy(self)
    }

    /// Stops the process after `limit` without any request (AC-021-16). `0`
    /// never unloads (AC-021-18). A deliberate stop is not a crash, so it does
    /// not count towards the restart budget (AC-021-20). Returns whether it
    /// unloaded.
    pub fn unload_if_idle(&self, limit: Duration) -> bool {
        if limit.is_zero() || self.inflight.load(Ordering::SeqCst) > 0 {
            return false;
        }
        let idle = tokio::time::Instant::now()
            .duration_since(*self.last_activity.lock().unwrap_or_else(|p| p.into_inner()));
        if idle < limit {
            return false;
        }
        // A start in progress is a request.
        let Ok(_start) = self.start.try_lock() else {
            return false;
        };
        let mut g = self.lock();
        // Re-check under the start lock: a request may have slipped in.
        if self.inflight.load(Ordering::SeqCst) > 0 {
            return false;
        }
        let Some(mut r) = g.take() else {
            return false;
        };
        drop(g);
        r.child.kill();
        let _ = std::fs::remove_file(&self.pidfile);
        // Emit before releasing `start` so `Loading` never overtakes `Unloaded`.
        self.emit(ModelState::Unloaded);
        drop(_start);
        true
    }

    /// A request (translate, warm-up, explain) is running right now.
    pub fn is_busy(&self) -> bool {
        self.inflight.load(Ordering::SeqCst) > 0
    }

    /// Stops the process now (the other model needs the RAM, SPEC-045). Not a
    /// crash: the restart budget is untouched. Returns whether one was running.
    pub fn unload_now(&self) -> bool {
        // A start in progress notices the counter after it spawned (or while it
        // waits for `/health`) and stops its own process.
        self.stops.fetch_add(1, Ordering::SeqCst);
        let Some(mut r) = self.lock().take() else {
            return false;
        };
        r.child.kill();
        let _ = std::fs::remove_file(&self.pidfile);
        self.emit(ModelState::Unloaded);
        true
    }

    /// How long the unload watcher may sleep before looking again.
    pub fn idle_check_in(&self, limit: Duration) -> Duration {
        const MAX: Duration = Duration::from_secs(30);
        if limit.is_zero() || self.lock().is_none() {
            return MAX;
        }
        if self.inflight.load(Ordering::SeqCst) > 0 {
            return Duration::from_secs(5);
        }
        let idle = tokio::time::Instant::now()
            .duration_since(*self.last_activity.lock().unwrap_or_else(|p| p.into_inner()));
        limit
            .saturating_sub(idle)
            .clamp(Duration::from_millis(10), MAX)
    }

    /// Overrides the per-user cache directory (`DARWIN_USER_CACHE_DIR`).
    pub fn with_user_cache_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.user_cache_dir = Some(dir);
        self
    }

    pub fn with_scratch_dir(mut self, dir: PathBuf) -> Self {
        self.scratch_dir = dir;
        self
    }

    pub fn with_models_root(mut self, root: PathBuf) -> Self {
        self.models_root = Some(root);
        self
    }

    /// What the sandbox can do here (Settings > Security).
    pub fn sandbox_status(&self) -> SandboxStatus {
        self.host.sandbox_status()
    }

    pub fn with_health_timeout(mut self, t: Duration) -> Self {
        self.health_timeout = t;
        self
    }

    pub fn http(&self) -> &LoopbackClient {
        &self.http
    }

    fn lock(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Kills a sidecar left over by a previous run (AC-004-04).
    pub fn cleanup_stale(&self) {
        if let Some(pid) = std::fs::read_to_string(&self.pidfile)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
        {
            self.host.kill_stale(pid, PROCESS_NAME);
        }
        let _ = std::fs::remove_file(&self.pidfile);
        // The scratch dir starts empty on every app start.
        let _ = crate::sandbox::reset_scratch(&self.scratch_dir);
    }

    /// Stops the sidecar (app exit, model change).
    pub fn shutdown(&self) {
        if let Some(mut r) = self.lock().take() {
            r.child.kill();
        }
        let _ = std::fs::remove_file(&self.pidfile);
    }

    /// True while a sidecar process is up (used after a failed request to
    /// tell a crash from an ordinary error).
    pub fn is_alive(&self) -> bool {
        self.lock().as_mut().is_some_and(|r| r.child.alive())
    }

    /// Process id of the running server (RAM measurement, SPEC-021).
    pub fn pid(&self) -> Option<u32> {
        self.lock().as_ref().map(|r| r.child.pid())
    }

    pub fn running_config(&self) -> Option<SidecarConfig> {
        self.lock().as_ref().map(|r| r.cfg.clone())
    }

    /// Returns a ready endpoint for `cfg`, (re)starting the server when it is
    /// not running, runs another model / thread count (AC-004-02) or another
    /// device (AC-044-30), or crashed (AC-004-03). A GPU process that cannot
    /// start is replaced by a CPU one in the same call (AC-044-33).
    pub async fn endpoint(&self, cfg: &SidecarConfig) -> Result<Endpoint> {
        let _start = self.start.lock().await;
        let stops_at_start = self.stops.load(Ordering::SeqCst);
        // A process that died by itself (AC-004-03). The second GPU death in a
        // minute turns the GPU off for the session (AC-044-36).
        let mut cpu_after_gpu_trouble = false;
        if let Some(kind) = self.reap_dead()
            && kind != DeviceKind::Cpu
            && self.gpu_died_twice()
        {
            self.disable_gpu(FallbackReason::GpuUnstable, kind);
            // The CPU start that follows is always allowed (AC-044-38).
            cpu_after_gpu_trouble = true;
        }
        // A process of the right model and threads serves the request as it
        // is: its device only changes through `apply_device_change`, and
        // nothing is looked up here (SPEC-044 AC-044-29).
        {
            let mut g = self.lock();
            if let Some(r) = g.as_mut() {
                if r.child.alive() && r.cfg.same_process(cfg) {
                    self.touch();
                    return Ok(r.endpoint.clone());
                }
                r.child.kill();
                *g = None;
            }
        }
        let setting = *self
            .applied
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_or_insert(cfg.compute);
        let (device, no_gpu) = self.effective_for(cfg, setting).await;
        // AC-004-03: at most 2 restarts per minute, whatever the path here.
        if !cpu_after_gpu_trouble {
            self.check_budget()?;
        }
        if !cfg.model_path.exists() {
            return Err(err("the translation model file was not found"));
        }
        // Canonical paths, so `..` or a symlink cannot step out of the folder.
        if let Some(root) = &self.models_root
            && !std::fs::canonicalize(&cfg.model_path)
                .ok()
                .zip(std::fs::canonicalize(root).ok())
                .is_some_and(|(m, r)| m.starts_with(r))
        {
            return Err(err("the model is outside the app model folder"));
        }
        let status = self.host.sandbox_status();
        if status.blocks_start() {
            // AC-027-14: no process is created.
            return Err(CoreError::SandboxUnavailable(
                status.detail.unwrap_or_default(),
            ));
        }
        if no_gpu
            && let Some(svc) = &self.compute
            && svc.take_no_gpu_notice()
            && let Some(e) = self.events()
        {
            e.no_gpu();
        }
        self.emit(ModelState::Loading);
        match self.launch(cfg, &device, stops_at_start).await {
            Ok(ep) => Ok(ep),
            Err(Launch::Died(stderr)) if device.kind != DeviceKind::Cpu => {
                // AC-044-33/34: same call, CPU arguments; the failed GPU start
                // counts as one failure (AC-044-38) but the CPU start is
                // always allowed.
                let reason = classify_stderr(&stderr);
                self.disable_gpu(reason, device.kind);
                match self
                    .launch(cfg, &EffectiveDevice::cpu(), stops_at_start)
                    .await
                {
                    Ok(ep) => Ok(ep),
                    Err(Launch::Died(_)) => {
                        self.emit(ModelState::Unloaded);
                        Err(err(CRASH_MESSAGE))
                    }
                    Err(Launch::Failed(e)) => Err(e),
                }
            }
            Err(Launch::Died(_)) => {
                self.emit(ModelState::Unloaded);
                Err(err(CRASH_MESSAGE))
            }
            Err(Launch::Failed(e)) => Err(e),
        }
    }

    /// Removes a process that has died by itself and logs how it ended
    /// (AC-027-21: never anything about the screen content). Returns whether it
    /// ran on a GPU.
    fn reap_dead(&self) -> Option<DeviceKind> {
        let mut g = self.lock();
        let r = g.as_mut()?;
        if r.child.alive() {
            return None;
        }
        let code = r.child.exit_code();
        let kind = r.device.kind;
        *g = None;
        drop(g);
        self.note_exit(code);
        self.note_failure();
        Some(kind)
    }

    /// Spawns one process on `device` and waits for `/health`. Emits `Ready`
    /// (with the device) on success; on failure the caller decides what to emit.
    async fn launch(
        &self,
        cfg: &SidecarConfig,
        device: &EffectiveDevice,
        stops_at_start: usize,
    ) -> std::result::Result<Endpoint, Launch> {
        let fail = |s: &Self, e: CoreError| {
            s.emit(ModelState::Unloaded);
            Launch::Failed(e)
        };
        let port = free_port().map_err(|e| fail(self, e))?;
        let key = random_key();
        let args = sidecar_args(cfg, device, port, &key).map_err(|e| fail(self, e))?;
        let metal_cache = cfg!(target_os = "macos").then(|| {
            let base = match &self.user_cache_dir {
                Some(d) => d.clone(),
                None => crate::sandbox::darwin_user_cache_dir(),
            };
            crate::sandbox::prepare_metal_cache(base.as_deref(), &self.scratch_dir)
        });
        let mut policy = SandboxPolicy::for_llama(
            &self.program,
            &cfg.model_path,
            &self.scratch_dir,
            port,
            metal_cache,
        );
        policy.gpu_access = device.kind != DeviceKind::Cpu;
        // A CPU-only server must not start Metal at all (AC-044-60).
        policy.hide_metal = device.kind == DeviceKind::Cpu;
        // Only the tail of stderr, to tell a GPU failure from a crash (AC-044-39).
        policy.capture_output = true;
        let child = match self.host.spawn(&self.program, &args, &policy) {
            Ok(c) => c,
            Err(e) => {
                self.note_failure();
                return Err(fail(self, e));
            }
        };
        if let Some(dir) = self.pidfile.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.pidfile, child.pid().to_string());
        let endpoint = Endpoint {
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: key,
            speed: self.speed.clone(),
        };
        *self.lock() = Some(Running {
            cfg: cfg.clone(),
            device: device.clone(),
            endpoint: endpoint.clone(),
            child,
        });
        if let Err(e) = self.wait_healthy(&endpoint).await {
            let died = !self.is_alive();
            let stderr = self
                .lock()
                .as_mut()
                .map(|r| r.child.output().stderr_tail)
                .unwrap_or_default();
            self.shutdown();
            self.note_failure();
            return Err(if died {
                Launch::Died(stderr)
            } else {
                fail(self, e)
            });
        }
        if self.stops.load(Ordering::SeqCst) != stops_at_start {
            self.shutdown();
            return Err(fail(
                self,
                err("the model was stopped while it was loading"),
            ));
        }
        self.touch();
        self.speed.set_kind(device.kind);
        if let Some(e) = self.events() {
            e.ready(&DeviceInfo::new(device, cfg.threads));
        }
        Ok(endpoint)
    }

    fn failures(&self) -> MutexGuard<'_, VecDeque<Instant>> {
        let mut c = self.crashes.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        while c
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            c.pop_front();
        }
        c
    }

    /// Records and logs the end of a sidecar that died by itself.
    fn note_exit(&self, code: Option<i32>) {
        let mechanism = self
            .host
            .sandbox_status()
            .mechanism
            .unwrap_or_else(|| "none".into());
        tracing::warn!(?code, %mechanism, "llama-server exited");
        *self.last_exit.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(ExitNote { code, mechanism });
    }

    /// How the last unexpected exit looked (log line content, tests).
    pub fn last_exit(&self) -> Option<ExitNote> {
        self.last_exit
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// A crash, failed start or failed health check.
    fn note_failure(&self) {
        self.failures().push_back(Instant::now());
    }

    /// The first start plus 2 restarts may fail within a minute; after that
    /// no new process is spawned until the window has passed.
    fn check_budget(&self) -> Result<()> {
        if self.failures().len() > MAX_RESTARTS_PER_MINUTE {
            return Err(err(CRASH_MESSAGE));
        }
        Ok(())
    }

    async fn wait_healthy(&self, ep: &Endpoint) -> Result<()> {
        let deadline = Instant::now() + self.health_timeout;
        loop {
            if !self.is_alive() {
                return Err(err(CRASH_MESSAGE));
            }
            let ok = match self.http.get(&format!("{}/health", ep.base_url)) {
                Ok(req) => req
                    .bearer_auth(&ep.api_key)
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success()),
                Err(_) => false,
            };
            if ok {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(err(
                    "the translation model took too long to start (over 60 s)",
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(flatten)]
    payload: &'a ChatPayload,
    stream: bool,
    temperature: f32,
    max_tokens: u32,
    /// Reuse the KV cache of the shared prompt prefix (SPEC-021 AC-021-26).
    cache_prompt: bool,
    /// Only set by `pnpm eval` (SPEC-023 AC-023-26); the app never sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u32>,
}

/// 0 = unset. Sampling seed used by the quality eval so two runs agree
/// (SPEC-023 §6.2). The app leaves it unset: requests are unchanged.
static EVAL_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Fixes the sampling seed of every request sent from now on (eval only).
pub fn set_eval_seed(seed: Option<u32>) {
    let v = seed.map_or(0, |s| u64::from(s) + 1);
    EVAL_SEED.store(v, std::sync::atomic::Ordering::SeqCst);
}

fn eval_seed() -> Option<u32> {
    match EVAL_SEED.load(std::sync::atomic::Ordering::SeqCst) {
        0 => None,
        v => Some((v - 1) as u32),
    }
}

/// Outcome of one streamed completion.
#[derive(Debug, PartialEq, Eq)]
pub enum StreamEnd {
    Done(String),
    Cancelled,
}

/// Streams `/v1/chat/completions`. `on_text` receives the full text so far
/// after each delta. Cancelling drops the connection at once, which makes
/// llama-server stop generating (AC-004-15).
pub async fn stream_chat(
    http: &LoopbackClient,
    ep: &Endpoint,
    payload: &ChatPayload,
    max_tokens: u32,
    cancel: &CancellationToken,
    mut on_text: impl FnMut(&str),
) -> Result<StreamEnd> {
    let body = Body {
        payload,
        stream: true,
        temperature: payload
            .temperature
            .unwrap_or(super::prompt::DEFAULT_TEMPERATURE),
        max_tokens,
        cache_prompt: true,
        seed: eval_seed(),
    };
    let send = http
        .post(&format!("{}/v1/chat/completions", ep.base_url))
        .map_err(|e| err(e.to_string()))?
        .bearer_auth(&ep.api_key)
        .json(&body)
        .send();
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Ok(StreamEnd::Cancelled),
        r = send => r.map_err(|e| err(e.to_string()))?,
    };
    if !resp.status().is_success() {
        return Err(err(format!("llama-server returned {}", resp.status())));
    }
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut text = String::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Ok(StreamEnd::Cancelled),
            c = stream.next() => c,
        };
        let Some(chunk) = chunk else {
            return Err(err("the connection to the translation model was cut"));
        };
        buf.extend_from_slice(&chunk.map_err(|e| err(e.to_string()))?);
        while let Some(nl) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=nl).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.trim().strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                return Ok(StreamEnd::Done(text));
            }
            let v: serde_json::Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => continue,
            };
            // The final chunk carries the speed (AC-044-46); RAM only.
            if let Some(tps) = v["timings"]["predicted_per_second"].as_f64()
                && tps.is_finite()
                && tps > 0.0
            {
                ep.speed.set(tps);
            }
            let choice = &v["choices"][0];
            if let Some(delta) = choice["delta"]["content"].as_str()
                && !delta.is_empty()
            {
                text.push_str(delta);
                on_text(&text);
            }
            if choice["finish_reason"].is_string() {
                return Ok(StreamEnd::Done(text));
            }
        }
    }
}

/// Real process host: starts the program through the sandbox backend of this
/// OS; `sysinfo` for stale cleanup.
pub struct OsProcessHost {
    backend: Arc<dyn SandboxBackend>,
}

impl OsProcessHost {
    /// The OS backend, or none in a debug build with `FLASHTRANS_SANDBOX=off`.
    pub fn new() -> Self {
        Self {
            backend: crate::sandbox::default_backend(),
        }
    }

    pub fn with_backend(backend: Arc<dyn SandboxBackend>) -> Self {
        Self { backend }
    }
}

impl Default for OsProcessHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessHost for OsProcessHost {
    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        policy: &SandboxPolicy,
    ) -> Result<Box<dyn ChildProc>> {
        let spec = SpawnSpec {
            program: program.to_path_buf(),
            args: args.to_vec(),
        };
        self.backend.spawn(&spec, policy).map_err(|e| match e {
            crate::sandbox::SandboxError::Unavailable(r) => CoreError::SandboxUnavailable(r),
            crate::sandbox::SandboxError::Spawn(m) => {
                err(format!("could not run {}: {m}", program.display()))
            }
        })
    }

    fn sandbox_status(&self) -> SandboxStatus {
        self.backend.status()
    }

    fn kill_stale(&self, pid: u32, expected_name: &str) {
        let Ok(mut sys) = sysinfo::System::new() else {
            return;
        };
        let pid = sysinfo::Pid::from_u32(pid);
        sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        if let Some(p) = sys.process(pid)
            && p.name().to_string_lossy().starts_with(expected_name)
        {
            p.kill();
        }
    }
}

/// Finds the `llama-server` binary: `FLASHTRANS_LLAMA_SERVER`, next to the app
/// executable (Tauri `externalBin`), then `src-tauri/binaries/` in dev builds.
pub fn locate_binary() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    if let Some(p) = std::env::var_os("FLASHTRANS_LLAMA_SERVER") {
        return Some(PathBuf::from(p));
    }
    let next_to_exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(exe)));
    let dev = cfg!(debug_assertions).then(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join("llama")
            .join(exe)
    });
    [next_to_exe, dev]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

#[cfg(test)]
pub(crate) mod fake {
    //! A fake `llama-server`: an axum app speaking the same health + SSE API.
    use super::*;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[derive(Clone)]
    pub struct Behaviour {
        /// Text the model "generates", split into these pieces.
        pub pieces: Vec<String>,
        pub delay: Duration,
        /// Health endpoint returns 503 this many times before 200.
        pub warmup_polls: usize,
        /// "Glossary-following" model: answers with the targets of the
        /// `- X → Y` lines found in the prompt.
        pub follow_glossary: bool,
        /// The process exits right away (e.g. the model does not load).
        pub die_on_start: bool,
        /// Output of `--list-devices` (SPEC-044); `None` = the probe fails.
        pub list_devices_output: Option<String>,
        /// The probe never ends (AC-044-08).
        pub list_devices_hang: bool,
        /// Exit code of the probe (default 0).
        pub list_devices_exit: Option<i32>,
        /// A process started with `-ngl` other than 0 dies at once with this
        /// stderr (GPU out of memory / driver, AC-044-33).
        pub gpu_fail_stderr: Option<String>,
        /// `timings.predicted_per_second` of the last chunk (AC-044-46).
        pub timings_tps: Option<f64>,
    }

    impl Default for Behaviour {
        fn default() -> Self {
            Self {
                pieces: vec!["Xin ".into(), "chào".into()],
                delay: Duration::ZERO,
                warmup_polls: 0,
                follow_glossary: false,
                die_on_start: false,
                list_devices_output: None,
                list_devices_hang: false,
                list_devices_exit: None,
                gpu_fail_stderr: None,
                timings_tps: None,
            }
        }
    }

    pub struct FakeHost {
        pub behaviour: Mutex<Behaviour>,
        pub spawns: Mutex<Vec<Vec<String>>>,
        /// The sandbox policy of every spawn (SPEC-027).
        pub policies: Mutex<Vec<SandboxPolicy>>,
        /// What `sandbox_status` answers.
        pub status: Mutex<SandboxStatus>,
        pub stale_kills: Mutex<Vec<(u32, String)>>,
        /// Shared with every spawned child: set to simulate a crash.
        pub kill_switch: Mutex<Vec<Arc<AtomicBool>>>,
        /// Requests that were still streaming when the client went away.
        pub aborted: Arc<AtomicUsize>,
        pub last_body: Arc<Mutex<Option<serde_json::Value>>>,
        /// Every chat request body, oldest first.
        pub bodies: Arc<Mutex<Vec<serde_json::Value>>>,
        /// The `--list-devices` probe was killed.
        pub probe_killed: Arc<AtomicBool>,
    }

    impl FakeHost {
        pub fn new(b: Behaviour) -> Arc<Self> {
            Arc::new(Self {
                behaviour: Mutex::new(b),
                spawns: Mutex::new(Vec::new()),
                policies: Mutex::new(Vec::new()),
                status: Mutex::new(SandboxStatus::active("mock")),
                stale_kills: Mutex::new(Vec::new()),
                kill_switch: Mutex::new(Vec::new()),
                aborted: Arc::new(AtomicUsize::new(0)),
                last_body: Arc::new(Mutex::new(None)),
                bodies: Arc::new(Mutex::new(Vec::new())),
                probe_killed: Arc::new(AtomicBool::new(false)),
            })
        }

        pub fn probe_killed(&self) -> bool {
            self.probe_killed.load(Ordering::SeqCst)
        }

        /// Spawns whose arguments ask for the GPU (`-ngl` other than 0).
        pub fn gpu_spawns(&self) -> usize {
            self.spawns
                .lock()
                .unwrap()
                .iter()
                .filter(|a| {
                    a.iter()
                        .position(|x| x == "-ngl")
                        .is_some_and(|i| a.get(i + 1).is_some_and(|n| n != "0"))
                })
                .count()
        }

        pub fn spawn_count(&self) -> usize {
            self.spawns.lock().unwrap().len()
        }

        /// Simulates the newest server process crashing.
        pub fn crash(&self) {
            if let Some(k) = self.kill_switch.lock().unwrap().last() {
                k.store(true, Ordering::SeqCst);
            }
        }
    }

    struct FakeChild {
        pid: u32,
        dead: Arc<AtomicBool>,
        server: tokio::task::JoinHandle<()>,
        stderr: String,
    }

    impl ChildProc for FakeChild {
        fn pid(&self) -> u32 {
            self.pid
        }
        fn alive(&mut self) -> bool {
            !self.dead.load(Ordering::SeqCst)
        }
        fn kill(&mut self) {
            self.dead.store(true, Ordering::SeqCst);
            self.server.abort();
        }
        fn output(&mut self) -> ChildOutput {
            ChildOutput {
                stdout: String::new(),
                stderr_tail: self.stderr.clone(),
            }
        }
    }

    /// The `--list-devices` run.
    struct ProbeChild {
        done: bool,
        hang: bool,
        exit: i32,
        stdout: String,
        killed: Arc<AtomicBool>,
    }

    impl ChildProc for ProbeChild {
        fn pid(&self) -> u32 {
            39_999
        }
        fn alive(&mut self) -> bool {
            self.hang && !self.done
        }
        fn kill(&mut self) {
            self.done = true;
            self.killed.store(true, Ordering::SeqCst);
        }
        fn exit_code(&mut self) -> Option<i32> {
            (!self.alive()).then_some(self.exit)
        }
        fn output(&mut self) -> ChildOutput {
            ChildOutput {
                stdout: self.stdout.clone(),
                stderr_tail: String::new(),
            }
        }
    }

    #[derive(Clone)]
    struct App {
        key: String,
        b: Behaviour,
        health_left: Arc<AtomicUsize>,
        dead: Arc<AtomicBool>,
        aborted: Arc<AtomicUsize>,
        last_body: Arc<Mutex<Option<serde_json::Value>>>,
        bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }

    fn authed(app: &App, h: &HeaderMap) -> bool {
        h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {}", app.key))
    }

    async fn health(State(app): State<App>, h: HeaderMap) -> StatusCode {
        if !authed(&app, &h) {
            return StatusCode::UNAUTHORIZED;
        }
        if app
            .health_left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return StatusCode::SERVICE_UNAVAILABLE;
        }
        StatusCode::OK
    }

    struct AbortGuard(Arc<AtomicUsize>, bool);
    impl Drop for AbortGuard {
        fn drop(&mut self) {
            if !self.1 {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    async fn chat(
        State(app): State<App>,
        h: HeaderMap,
        axum::Json(body): axum::Json<serde_json::Value>,
    ) -> axum::response::Response {
        if !authed(&app, &h) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let mut b = app.b.clone();
        if b.follow_glossary {
            let prompt = body["messages"].to_string();
            b.pieces = prompt
                .split("\\n")
                .filter_map(|l| {
                    l.strip_prefix("- ")?
                        .split_once(" → ")
                        .map(|(_, t)| format!("{t} "))
                })
                .collect();
        }
        app.bodies.lock().unwrap().push(body.clone());
        *app.last_body.lock().unwrap() = Some(body);
        let dead = app.dead.clone();
        let aborted = app.aborted.clone();
        let s = async_stream(b, dead, aborted);
        axum::response::Response::builder()
            .header("content-type", "text/event-stream")
            .body(axum::body::Body::from_stream(s))
            .unwrap()
    }

    fn async_stream(
        b: Behaviour,
        dead: Arc<AtomicBool>,
        aborted: Arc<AtomicUsize>,
    ) -> impl futures_util::Stream<Item = std::result::Result<String, std::io::Error>> {
        let (tx, rx) = tokio::sync::mpsc::channel::<std::result::Result<String, std::io::Error>>(4);
        tokio::spawn(async move {
            let mut guard = AbortGuard(aborted, false);
            for p in &b.pieces {
                tokio::time::sleep(b.delay).await;
                if dead.load(Ordering::SeqCst) {
                    let _ = tx.send(Err(std::io::Error::other("crashed"))).await;
                    guard.1 = true;
                    return;
                }
                let ev =
                    serde_json::json!({"choices":[{"delta":{"content":p},"finish_reason":null}]});
                if tx.send(Ok(format!("data: {ev}\n\n"))).await.is_err() {
                    return; // client went away: guard counts the abort
                }
            }
            let mut end = serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}]});
            if let Some(tps) = b.timings_tps {
                end["timings"] = serde_json::json!({ "predicted_per_second": tps });
            }
            let _ = tx
                .send(Ok(format!("data: {end}\n\ndata: [DONE]\n\n")))
                .await;
            guard.1 = true;
        });
        futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) })
    }

    impl ProcessHost for FakeHost {
        fn sandbox_status(&self) -> SandboxStatus {
            self.status.lock().unwrap().clone()
        }

        fn spawn(
            &self,
            _program: &Path,
            args: &[String],
            policy: &SandboxPolicy,
        ) -> Result<Box<dyn ChildProc>> {
            self.spawns.lock().unwrap().push(args.to_vec());
            self.policies.lock().unwrap().push(policy.clone());
            if args == ["--list-devices"] {
                let b = self.behaviour.lock().unwrap().clone();
                return Ok(Box::new(ProbeChild {
                    done: false,
                    hang: b.list_devices_hang,
                    exit: b
                        .list_devices_exit
                        .unwrap_or(if b.list_devices_output.is_some() {
                            0
                        } else {
                            1
                        }),
                    stdout: b.list_devices_output.unwrap_or_default(),
                    killed: self.probe_killed.clone(),
                }));
            }
            let arg = |name: &str| {
                let i = args.iter().position(|a| a == name).unwrap();
                args[i + 1].clone()
            };
            let port: u16 = arg("--port").parse().unwrap();
            let b = self.behaviour.lock().unwrap().clone();
            let on_gpu = args
                .iter()
                .position(|a| a == "-ngl")
                .is_some_and(|i| args.get(i + 1).is_some_and(|n| n != "0"));
            let gpu_fail = on_gpu && b.gpu_fail_stderr.is_some();
            let stderr = if gpu_fail {
                b.gpu_fail_stderr.clone().unwrap_or_default()
            } else {
                String::new()
            };
            let dead = Arc::new(AtomicBool::new(b.die_on_start || gpu_fail));
            self.kill_switch.lock().unwrap().push(dead.clone());
            let app = App {
                key: arg("--api-key"),
                health_left: Arc::new(AtomicUsize::new(b.warmup_polls)),
                b,
                dead: dead.clone(),
                aborted: self.aborted.clone(),
                last_body: self.last_body.clone(),
                bodies: self.bodies.clone(),
            };
            let router = axum::Router::new()
                .route("/health", axum::routing::get(health))
                .route("/v1/chat/completions", axum::routing::post(chat))
                .with_state(app);
            let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let server = tokio::spawn(async move {
                let l = tokio::net::TcpListener::from_std(listener).unwrap();
                let _ = axum::serve(l, router).await;
            });
            Ok(Box::new(FakeChild {
                pid: 40_000 + port as u32,
                dead,
                server,
                stderr,
            }))
        }

        fn kill_stale(&self, pid: u32, expected_name: &str) {
            self.stale_kills
                .lock()
                .unwrap()
                .push((pid, expected_name.to_string()));
        }
    }
}

#[cfg(test)]
mod device_tests;

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;
    use crate::translate::prompt::Message;

    fn cfg(dir: &Path, model: &str, threads: u32) -> SidecarConfig {
        let path = dir.join(format!("{model}.gguf"));
        std::fs::write(&path, b"gguf").unwrap();
        SidecarConfig {
            model_id: model.into(),
            prompt_family: None,
            model_path: path,
            threads,
            threads_setting: threads,
            ctx_size: 2048,
            compute: ComputeDevice::Auto,
        }
    }

    fn sidecar(host: Arc<FakeHost>, dir: &Path) -> Sidecar {
        Sidecar::new(
            host,
            PathBuf::from("llama-server"),
            dir.join("llama-server.pid"),
        )
        .with_health_timeout(Duration::from_secs(5))
    }

    fn payload() -> ChatPayload {
        ChatPayload {
            messages: vec![Message {
                role: "user",
                content: "hi".into(),
            }],
            chat_template_kwargs: None,
            response_format: None,
            temperature: None,
        }
    }

    #[test]
    fn ac_027_13_args_never_let_llama_fetch_models_or_save_slots() {
        let d = tempfile::TempDir::new().unwrap();
        let c = cfg(d.path(), "m1", 4);
        let args = sidecar_args(&c, &EffectiveDevice::cpu(), 8123, "key").unwrap();
        for f in FORBIDDEN_FLAGS {
            assert!(
                !args
                    .iter()
                    .any(|a| a == f || a.starts_with(&format!("{f}="))),
                "{f}"
            );
        }
        assert!(!args.iter().any(|a| a.starts_with("--hf")));
        let host = args.iter().position(|a| a == "--host").unwrap();
        assert_eq!(args[host + 1], "127.0.0.1");
        let m = args.iter().position(|a| a == "-m").unwrap();
        assert!(Path::new(&args[m + 1]).is_absolute());
        // A relative model path is refused.
        let mut rel = c.clone();
        rel.model_path = PathBuf::from("model.gguf");
        assert!(sidecar_args(&rel, &EffectiveDevice::cpu(), 1, "k").is_err());
    }

    #[tokio::test]
    async fn ac_027_13_model_outside_the_models_root_is_refused() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let root = d.path().join("models");
        std::fs::create_dir_all(&root).unwrap();
        let s = sidecar(host.clone(), d.path()).with_models_root(root);
        let c = cfg(d.path(), "m1", 2); // lives in `d`, not in `models/`
        assert!(s.endpoint(&c).await.is_err());
        assert_eq!(host.spawn_count(), 0);
    }

    #[tokio::test]
    async fn ac_027_14_no_process_when_the_sandbox_is_unavailable() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        *host.status.lock().unwrap() = SandboxStatus::unavailable("macOS has no sandbox-exec");
        let s = sidecar(host.clone(), d.path());
        let e = s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap_err();
        assert_eq!(
            e,
            CoreError::SandboxUnavailable("macOS has no sandbox-exec".into())
        );
        assert_eq!(host.spawn_count(), 0, "not a single process");
        assert_eq!(
            e.to_string(),
            "cannot run the translation model in isolation: macOS has no sandbox-exec; translating is off to protect data"
        );
        // Asking again does not eat the restart budget (nothing was started).
        for _ in 0..5 {
            assert!(matches!(
                s.endpoint(&cfg(d.path(), "m1", 2)).await,
                Err(CoreError::SandboxUnavailable(_))
            ));
        }
        assert_eq!(host.spawn_count(), 0);
    }

    #[tokio::test]
    async fn ac_027_15_partial_sandbox_still_starts() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        *host.status.lock().unwrap() = SandboxStatus::partial(
            "linux_seccomp",
            "unsupported",
            "Kernel 5.4 không hỗ trợ Landlock",
        );
        let s = sidecar(host.clone(), d.path());
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        assert_eq!(host.spawn_count(), 1);
        let st = s.sandbox_status();
        assert_eq!(
            (st.network.as_str(), st.files.as_str()),
            ("isolated", "unsupported")
        );
        assert_eq!(
            st.detail.as_deref(),
            Some("Kernel 5.4 không hỗ trợ Landlock")
        );
    }

    #[tokio::test]
    async fn ac_027_08_policy_covers_binary_model_dir_and_private_scratch() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let c = cfg(d.path(), "m1", 2);
        s.endpoint(&c).await.unwrap();
        let p = host.policies.lock().unwrap()[0].clone();
        assert_eq!(p.program, PathBuf::from("llama-server"));
        assert_eq!(p.read_paths, vec![d.path().to_path_buf()]);
        assert_eq!(p.scratch_dir, d.path().join("sidecar-tmp"));
    }

    #[tokio::test]
    async fn ac_027_21_sandbox_kill_is_handled_like_a_crash_and_logged_without_content() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let c = cfg(d.path(), "m1", 2);
        s.endpoint(&c).await.unwrap();
        // The sandbox kills the process (a denied syscall).
        for k in host.kill_switch.lock().unwrap().iter() {
            k.store(true, Ordering::SeqCst);
        }
        // Same budget as AC-004-03: a restart now, then at most 2 per minute.
        let mut starts = 1;
        for _ in 0..5 {
            for k in host.kill_switch.lock().unwrap().iter() {
                k.store(true, Ordering::SeqCst);
            }
            if s.endpoint(&c).await.is_ok() {
                starts += 1;
            }
        }
        assert!(starts <= 3, "{starts} starts within a minute");
        let note = s.last_exit().expect("exit logged");
        assert_eq!(note.mechanism, "mock");
        assert!(
            !format!("{note:?}").contains("hi"),
            "no screen content in the log"
        );
    }

    #[test]
    fn ac_004_01_threads_default_to_cores_minus_one() {
        assert_eq!(effective_threads(0, 8), 7);
        assert_eq!(effective_threads(0, 1), 1);
        assert_eq!(effective_threads(3, 8), 3);
    }

    #[tokio::test]
    async fn ac_004_01_starts_on_localhost_with_random_key_and_waits_for_health() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour {
            warmup_polls: 3,
            ..Default::default()
        });
        let s = sidecar(host.clone(), d.path());
        let c = cfg(d.path(), "m1", 3);
        let ep = s.endpoint(&c).await.unwrap();
        assert!(ep.base_url.starts_with("http://127.0.0.1:"));
        assert_eq!(ep.api_key.len(), 32);
        let args = host.spawns.lock().unwrap()[0].clone();
        let pos = |a: &str| args.iter().position(|x| x == a).unwrap();
        assert_eq!(args[pos("--host") + 1], "127.0.0.1");
        assert_eq!(args[pos("-t") + 1], "3");
        assert_eq!(args[pos("--api-key") + 1], ep.api_key);
        assert!(d.path().join("llama-server.pid").exists());
        // Reused while config is unchanged.
        assert_eq!(s.endpoint(&c).await.unwrap(), ep);
        assert_eq!(host.spawn_count(), 1);
        let other = sidecar(host.clone(), d.path());
        assert_ne!(
            other.endpoint(&c).await.unwrap().api_key,
            ep.api_key,
            "fresh key per start"
        );
    }

    #[tokio::test]
    async fn ac_004_02_restarts_when_model_or_threads_change() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        s.endpoint(&cfg(d.path(), "m1", 4)).await.unwrap();
        s.endpoint(&cfg(d.path(), "m2", 4)).await.unwrap();
        assert_eq!(host.spawn_count(), 3);
        assert_eq!(s.running_config().unwrap().model_id, "m2");
    }

    #[tokio::test]
    async fn ac_004_03_restarts_after_crash_at_most_twice_per_minute() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let c = cfg(d.path(), "m1", 2);
        s.endpoint(&c).await.unwrap();
        for _ in 0..2 {
            host.crash();
            assert!(!s.is_alive());
            s.endpoint(&c).await.unwrap();
        }
        host.crash();
        assert_eq!(s.endpoint(&c).await.unwrap_err(), err(CRASH_MESSAGE));
        assert_eq!(host.spawn_count(), 3);
        // Later jobs must not respawn either (review fix).
        assert_eq!(s.endpoint(&c).await.unwrap_err(), err(CRASH_MESSAGE));
        assert_eq!(host.spawn_count(), 3);
    }

    #[tokio::test]
    async fn ac_004_03_failed_starts_count_towards_the_limit() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour {
            die_on_start: true,
            ..Default::default()
        });
        let s = sidecar(host.clone(), d.path());
        let c = cfg(d.path(), "m1", 2);
        for _ in 0..5 {
            assert_eq!(s.endpoint(&c).await.unwrap_err(), err(CRASH_MESSAGE));
        }
        assert_eq!(host.spawn_count(), 3, "first start + 2 restarts, then stop");
    }

    #[tokio::test]
    async fn ac_004_04_shutdown_kills_and_stale_pid_is_cleaned() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        s.shutdown();
        assert!(!s.is_alive());
        assert!(!d.path().join("llama-server.pid").exists());

        std::fs::write(d.path().join("llama-server.pid"), "4242").unwrap();
        s.cleanup_stale();
        assert_eq!(
            host.stale_kills.lock().unwrap().as_slice(),
            [(4242, "llama-server".to_string())]
        );
        assert!(!d.path().join("llama-server.pid").exists());
    }

    #[tokio::test]
    async fn ac_004_14_streams_text_so_far_then_done() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour {
            pieces: vec!["Hôm ".into(), "nay ".into(), "trời đẹp".into()],
            ..Default::default()
        });
        let s = sidecar(host.clone(), d.path());
        let ep = s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        let mut seen = Vec::new();
        let end = stream_chat(
            s.http(),
            &ep,
            &payload(),
            64,
            &CancellationToken::new(),
            |t| seen.push(t.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(end, StreamEnd::Done("Hôm nay trời đẹp".into()));
        assert_eq!(seen, ["Hôm ", "Hôm nay ", "Hôm nay trời đẹp"]);
        let body = host.last_body.lock().unwrap().clone().unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 64);
    }

    #[tokio::test]
    async fn ac_004_15_cancel_drops_stream_quickly() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour {
            pieces: (0..50).map(|i| format!("w{i} ")).collect(),
            delay: Duration::from_millis(30),
            ..Default::default()
        });
        let s = sidecar(host.clone(), d.path());
        let ep = s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            c2.cancel();
        });
        let t0 = Instant::now();
        let end = stream_chat(s.http(), &ep, &payload(), 64, &cancel, |_| {})
            .await
            .unwrap();
        assert_eq!(end, StreamEnd::Cancelled);
        assert!(t0.elapsed() < Duration::from_millis(200));
        // The fake server notices the closed connection and stops generating.
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(host.aborted.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn ac_004_03_crash_mid_stream_is_an_error() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour {
            pieces: (0..20).map(|i| format!("w{i} ")).collect(),
            delay: Duration::from_millis(20),
            ..Default::default()
        });
        let s = sidecar(host.clone(), d.path());
        let ep = s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        let h = host.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            h.crash();
        });
        let r = stream_chat(
            s.http(),
            &ep,
            &payload(),
            64,
            &CancellationToken::new(),
            |_| {},
        )
        .await;
        assert!(r.is_err());
        assert!(!s.is_alive());
    }

    // ------------------------------------------------ SPEC-021 §4.3

    #[derive(Default)]
    struct States(Mutex<Vec<ModelState>>);
    impl ModelEvents for States {
        fn state(&self, s: ModelState) {
            self.0.lock().unwrap().push(s);
        }
    }

    fn min(n: u64) -> Duration {
        Duration::from_secs(n * 60)
    }

    #[tokio::test]
    async fn ac_021_23_spawn_args_have_small_context_and_quantized_kv_cache() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        s.endpoint(&cfg(d.path(), "any-model", 2)).await.unwrap();
        let args = host.spawns.lock().unwrap()[0].clone();
        let val = |flag: &str| {
            let i = args.iter().position(|a| a == flag).unwrap();
            args[i + 1].clone()
        };
        assert_eq!(val("-c"), "2048");
        assert_eq!(val("-ctk"), "q8_0");
        assert_eq!(val("-ctv"), "q8_0");
        assert_eq!(val("-fa"), "on");
    }

    #[tokio::test]
    async fn ac_021_16_idle_sidecar_is_unloaded_and_reports_it() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let states = Arc::new(States::default());
        s.set_events(states.clone());
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        tokio::time::pause();
        tokio::time::advance(min(10) - Duration::from_secs(1)).await;
        assert!(!s.unload_if_idle(min(10)));
        assert!(s.is_alive());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(s.unload_if_idle(min(10)));
        assert!(!s.is_alive());
        assert!(!d.path().join("llama-server.pid").exists());
        assert_eq!(
            *states.0.lock().unwrap(),
            [ModelState::Loading, ModelState::Ready, ModelState::Unloaded]
        );
    }

    #[tokio::test]
    async fn ac_021_17_a_running_request_postpones_the_unload_until_it_ends() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        tokio::time::pause();
        let busy = s.busy();
        tokio::time::advance(min(15)).await;
        assert!(!s.unload_if_idle(min(10)), "busy: never unloaded");
        drop(busy); // the clock restarts now
        tokio::time::advance(min(10) - Duration::from_secs(1)).await;
        assert!(!s.unload_if_idle(min(10)), "counted again from the end");
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(s.unload_if_idle(min(10)));
    }

    #[tokio::test]
    async fn ac_021_18_zero_means_never_unload() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        tokio::time::pause();
        tokio::time::advance(min(60)).await;
        assert!(!s.unload_if_idle(Duration::ZERO));
        assert!(s.is_alive());
    }

    #[tokio::test]
    async fn ac_021_19_unloaded_sidecar_restarts_on_the_next_job() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let states = Arc::new(States::default());
        s.set_events(states.clone());
        let c = cfg(d.path(), "m1", 2);
        s.endpoint(&c).await.unwrap();
        tokio::time::pause();
        tokio::time::advance(min(10)).await;
        assert!(s.unload_if_idle(min(10)));
        tokio::time::resume();
        let ep = s.endpoint(&c).await.unwrap();
        let end = stream_chat(
            s.http(),
            &ep,
            &payload(),
            8,
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(end, StreamEnd::Done("Xin chào".into()));
        assert_eq!(host.spawn_count(), 2);
        assert_eq!(
            states.0.lock().unwrap()[2..],
            [ModelState::Unloaded, ModelState::Loading, ModelState::Ready]
        );
    }

    #[tokio::test]
    async fn ac_021_20_deliberate_unloads_do_not_use_up_the_restart_budget() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let c = cfg(d.path(), "m1", 2);
        for _ in 0..3 {
            s.endpoint(&c).await.unwrap();
            tokio::time::pause();
            tokio::time::advance(min(10)).await;
            assert!(s.unload_if_idle(min(10)));
            tokio::time::resume();
        }
        s.endpoint(&c).await.expect("4th load is still allowed");
        assert_eq!(host.spawn_count(), 4);
    }

    #[tokio::test]
    async fn ac_021_38_changing_only_the_battery_threads_does_not_restart() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let full = SidecarConfig {
            threads_setting: 7,
            ..cfg(d.path(), "m1", 7)
        };
        s.endpoint(&full).await.unwrap();
        let saver = SidecarConfig {
            threads: 4, // battery saver: fewer threads, same setting
            ..full.clone()
        };
        s.endpoint(&saver).await.unwrap();
        assert_eq!(host.spawn_count(), 1, "no reload for the power source");
        // The user's own setting still restarts it (AC-004-02).
        let changed = SidecarConfig {
            threads: 3,
            threads_setting: 3,
            ..full
        };
        s.endpoint(&changed).await.unwrap();
        assert_eq!(host.spawn_count(), 2);
        let args = host.spawns.lock().unwrap()[1].clone();
        let i = args.iter().position(|a| a == "-t").unwrap();
        assert_eq!(args[i + 1], "3");
    }

    #[test]
    fn ac_021_37_battery_threads_are_half_the_cores_at_most_the_user_choice() {
        assert_eq!(battery_threads(0, 8), 4, "8 cores, automatic → 4");
        assert_eq!(battery_threads(2, 8), 2, "user asked for 2 → 2");
        assert_eq!(battery_threads(8, 8), 4);
        assert_eq!(battery_threads(0, 1), 1);
        assert_eq!(battery_threads(0, 2), 1);
        assert_eq!(battery_threads(0, 4), 2);
    }

    #[tokio::test]
    async fn ac_021_26_requests_ask_for_prompt_caching() {
        let d = tempfile::TempDir::new().unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path());
        let ep = s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        stream_chat(
            s.http(),
            &ep,
            &payload(),
            8,
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
        let body = host.last_body.lock().unwrap().clone().unwrap();
        assert_eq!(body["cache_prompt"], true);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn ac_027_73_spawn_gets_the_private_cache_dir_and_env() {
        let d = tempfile::TempDir::new().unwrap();
        let user = d.path().join("C");
        std::fs::create_dir_all(&user).unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path()).with_user_cache_dir(Some(user.clone()));
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        let p = host.policies.lock().unwrap()[0].clone();
        let want =
            std::fs::canonicalize(user.join("io.github.nihs-labs.flashtransai.sidecar")).unwrap();
        assert!(want.is_dir());
        assert_eq!(p.metal_cache_dir, Some(want.clone()));
        assert!(!want.starts_with(&p.scratch_dir));
        let env = crate::sandbox::clean_env(&p);
        assert!(env.iter().any(|(k, v)| k == "DIRHELPER_USER_DIR_SUFFIX"
            && v == "io.github.nihs-labs.flashtransai.sidecar"));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn ac_027_77_unusable_cache_dir_does_not_block_the_start() {
        let d = tempfile::TempDir::new().unwrap();
        let blocked = d.path().join("C");
        std::fs::write(&blocked, b"file").unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path()).with_user_cache_dir(Some(blocked));
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        let p = host.policies.lock().unwrap()[0].clone();
        let got = p.metal_cache_dir.unwrap();
        assert!(got.ends_with("sidecar-tmp/metal-cache"), "{got:?}");
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn ac_027_78_the_app_leaves_the_cache_alone_and_never_reports_it() {
        let d = tempfile::TempDir::new().unwrap();
        let user = d.path().join("C");
        std::fs::create_dir_all(&user).unwrap();
        let host = FakeHost::new(Behaviour::default());
        let s = sidecar(host.clone(), d.path()).with_user_cache_dir(Some(user.clone()));
        s.endpoint(&cfg(d.path(), "m1", 2)).await.unwrap();
        let cache = user.join("io.github.nihs-labs.flashtransai.sidecar");
        std::fs::write(cache.join("secret-shader-name"), b"x").unwrap();
        let json = serde_json::to_string(&host.sandbox_status()).unwrap();
        assert!(
            !json.contains("io.github.nihs-labs.flashtransai.sidecar")
                && !json.contains("secret-shader")
        );
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
        // Static guard: the backend only creates and passes the path.
        let src = include_str!("../sandbox/macos.rs");
        assert!(!src.contains("read_dir") && !src.contains("read_to_string(&metal"));
    }
}
