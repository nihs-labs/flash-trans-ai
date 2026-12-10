//! Finding the GPUs `llama-server` can use (SPEC-044 §4.1, §6.2).
//!
//! One run of `llama-server --list-devices` in the same sandbox as the sidecar,
//! never at app start (AC-044-04), remembered in RAM and in
//! `<app_data>/compute-devices.json` until the app, the binary or the OS
//! changes (AC-044-06/07). No network, no model needed (AC-044-41).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::{GpuBackend, GpuDevice, ModelMeta, gguf};
use crate::sandbox::SandboxPolicy;
use crate::translate::llama::ProcessHost;

/// File the cache lives in. Only this module knows the name (AC-044-53).
const CACHE_FILE: &str = "compute-devices.json";
/// Metal compiles its shaders on the first run after an install or an OS
/// upgrade, 12-14 s on an M1 (ADR-019): the timeout must outlast that.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(30_000);
const POLL: Duration = Duration::from_millis(10);

/// Why no device list is available (`detect_error`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectError {
    Timeout,
    Failed,
    SandboxUnavailable,
}

/// The answer of one detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    /// Every GPU the server listed (software renderers included; `usable_gpus` filters).
    pub devices: Vec<GpuDevice>,
    pub error: Option<DetectError>,
}

impl Detection {
    fn none(error: Option<DetectError>) -> Self {
        Self {
            devices: Vec::new(),
            error,
        }
    }
}

/// Parses the output of `llama-server --list-devices` (b12551, ADR-019 S1):
/// lines `  <ID>: <name> (<total> MiB, <free> MiB free)`. The backend comes from the
/// id prefix: `MTL` = Metal, `Vulkan` = Vulkan; `BLAS`, `CPU` and anything
/// unknown are not GPUs (AC-044-58). Other lines are skipped.
pub fn parse_list_devices(text: &str) -> Vec<GpuDevice> {
    text.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<GpuDevice> {
    let (id, rest) = line.trim().split_once(": ")?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let prefix = id.trim_end_matches(|c: char| c.is_ascii_digit());
    let backend = match prefix {
        "MTL" => GpuBackend::Metal,
        "Vulkan" => GpuBackend::Vulkan,
        _ => return None,
    };
    let (name, mem) = rest.trim_end().strip_suffix(')')?.rsplit_once(" (")?;
    let (total, free) = mem.split_once(" MiB, ")?;
    let free = free.strip_suffix(" MiB free")?;
    Some(GpuDevice {
        backend,
        id: id.to_string(),
        name: name.trim().to_string(),
        total_mib: total.trim().parse().ok()?,
        free_mib: free.trim().parse().ok()?,
    })
}

/// What decides whether a cached list is still valid (AC-044-06/07).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheKey {
    pub app_version: String,
    pub llama_binary_size: u64,
    pub llama_binary_mtime: u64,
    pub os_version: String,
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    key: CacheKey,
    devices: Vec<GpuDevice>,
}

#[derive(Default)]
struct State {
    result: Option<Detection>,
    /// The probe failed or timed out: "not detected" is kept in RAM for the
    /// rest of the session for the starts of the processes (AC-044-68).
    failed: Option<Detection>,
}

/// Detection and the per-session facts of the device choice, shared by the
/// translation and the explanation process.
pub struct ComputeService {
    host: Arc<dyn ProcessHost>,
    program: PathBuf,
    scratch_dir: PathBuf,
    user_cache_dir: Option<Option<PathBuf>>,
    cache_file: Option<PathBuf>,
    /// Phase A looks for a GPU on macOS only: the other OSes still ship the
    /// CPU-only build, so there is nothing to find (SPEC-044 §6.7).
    supported: bool,
    os_version: String,
    app_version: String,
    timeout: Duration,
    state: tokio::sync::Mutex<State>,
    meta: Mutex<HashMap<PathBuf, (u64, ModelMeta)>>,
    no_gpu_noted: AtomicBool,
    /// One flag for the translation and the explanation process: a GPU failure
    /// of either turns the GPU off for both until "Thử lại GPU" or a change
    /// of the setting (SPEC-044 §4.10, AC-044-63..66).
    gpu_disabled: AtomicBool,
    /// When a GPU process died on its own, both processes together (AC-044-65).
    gpu_deaths: Mutex<std::collections::VecDeque<Instant>>,
}

impl ComputeService {
    pub fn new(host: Arc<dyn ProcessHost>, program: PathBuf, scratch_dir: PathBuf) -> Self {
        Self {
            host,
            program,
            scratch_dir,
            user_cache_dir: None,
            cache_file: None,
            supported: cfg!(target_os = "macos"),
            os_version: sysinfo::System::os_version().unwrap_or_default(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            timeout: PROBE_TIMEOUT,
            state: tokio::sync::Mutex::new(State::default()),
            meta: Mutex::new(HashMap::new()),
            no_gpu_noted: AtomicBool::new(false),
            gpu_disabled: AtomicBool::new(false),
            gpu_deaths: Mutex::new(std::collections::VecDeque::new()),
        }
    }

    /// Keeps the list in `<dir>/compute-devices.json` between runs.
    pub fn with_data_dir(mut self, dir: &Path) -> Self {
        self.cache_file = Some(dir.join(CACHE_FILE));
        self
    }

    /// Tests and eval: run the probe whatever the OS is.
    pub fn with_supported(mut self, yes: bool) -> Self {
        self.supported = yes;
        self
    }

    pub fn with_user_cache_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.user_cache_dir = Some(dir);
        self
    }

    pub fn with_versions(mut self, app: &str, os: &str) -> Self {
        self.app_version = app.to_string();
        self.os_version = os.to_string();
        self
    }

    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    fn key(&self) -> CacheKey {
        let m = std::fs::metadata(&self.program).ok();
        CacheKey {
            app_version: self.app_version.clone(),
            llama_binary_size: m.as_ref().map_or(0, |m| m.len()),
            llama_binary_mtime: m
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs()),
            os_version: self.os_version.clone(),
        }
    }

    fn read_cache(&self) -> Option<Vec<GpuDevice>> {
        let path = self.cache_file.as_ref()?;
        let f: CacheFile = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (f.key == self.key()).then_some(f.devices)
    }

    fn write_cache(&self, devices: &[GpuDevice]) {
        let Some(path) = &self.cache_file else {
            return;
        };
        let Ok(json) = serde_json::to_vec(&CacheFile {
            key: self.key(),
            devices: devices.to_vec(),
        }) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// The devices of this machine for a process about to start: from RAM,
    /// from the file when its key still fits, else one probe run
    /// (AC-044-05..08). Never fails: a probe that cannot run answers "no GPU"
    /// with the reason, and that answer is kept in RAM for the rest of the
    /// session so later starts do not wait for the probe again (AC-044-68).
    pub async fn detect(&self) -> Detection {
        self.detect_inner(false).await
    }

    /// The same for Settings > Performance: a remembered failure is tried
    /// again once (AC-044-05 (a), AC-044-68).
    pub async fn detect_for_settings(&self) -> Detection {
        self.detect_inner(true).await
    }

    async fn detect_inner(&self, settings: bool) -> Detection {
        let mut st = self.state.lock().await;
        if let Some(d) = &st.result {
            return d.clone();
        }
        if !settings && let Some(d) = &st.failed {
            return d.clone();
        }
        let d = self.fresh().await;
        if d.error.is_none() {
            st.result = Some(d.clone());
            st.failed = None;
        } else {
            st.failed = Some(d.clone());
        }
        d
    }

    /// A session-wide flag: the GPU gave trouble (AC-044-35, §4.10).
    pub fn gpu_disabled(&self) -> bool {
        self.gpu_disabled.load(Ordering::SeqCst)
    }

    pub fn disable_gpu(&self) {
        self.gpu_disabled.store(true, Ordering::SeqCst);
    }

    /// "Thử lại GPU" or a changed setting: both processes may use the GPU at
    /// their next start (AC-044-66).
    pub fn clear_gpu_fallback(&self) {
        self.gpu_disabled.store(false, Ordering::SeqCst);
        self.gpu_deaths
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    /// A GPU process died on its own; true when this is the second death of
    /// either process within 60 s (AC-044-36, AC-044-65).
    pub fn note_gpu_death(&self) -> bool {
        let mut d = self.gpu_deaths.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        while d
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            d.pop_front();
        }
        d.push_back(now);
        d.len() >= 2
    }

    /// "Kiểm tra lại GPU": forget the cache and probe again (AC-044-10).
    pub async fn redetect(&self) -> Detection {
        {
            let mut st = self.state.lock().await;
            *st = State::default();
        }
        if let Some(path) = &self.cache_file {
            let _ = std::fs::remove_file(path);
        }
        self.detect().await
    }

    async fn fresh(&self) -> Detection {
        if !self.supported {
            return Detection::none(None);
        }
        if let Some(devices) = self.read_cache() {
            return Detection {
                devices,
                error: None,
            };
        }
        match self.probe().await {
            Ok(devices) => {
                self.write_cache(&devices);
                Detection {
                    devices,
                    error: None,
                }
            }
            Err(e) => {
                tracing::warn!(error = ?e, "GPU detection did not finish");
                Detection::none(Some(e))
            }
        }
    }

    /// Runs `llama-server --list-devices` once (AC-044-05).
    async fn probe(&self) -> Result<Vec<GpuDevice>, DetectError> {
        if self.host.sandbox_status().blocks_start() {
            return Err(DetectError::SandboxUnavailable);
        }
        let metal_cache = cfg!(target_os = "macos").then(|| {
            let base = match &self.user_cache_dir {
                Some(d) => d.clone(),
                None => crate::sandbox::darwin_user_cache_dir(),
            };
            crate::sandbox::prepare_metal_cache(base.as_deref(), &self.scratch_dir)
        });
        // No model, no listening port; the environment keeps Metal visible
        // (AC-044-59) and the policy is the CPU one (AC-044-47).
        let policy = SandboxPolicy {
            program: self.program.clone(),
            read_paths: Vec::new(),
            scratch_dir: self.scratch_dir.clone(),
            listen_port: Some(1),
            metal_cache_dir: metal_cache,
            gpu_access: false,
            hide_metal: false,
            capture_output: true,
        };
        let args = vec!["--list-devices".to_string()];
        let mut child = match self.host.spawn(&self.program, &args, &policy) {
            Ok(c) => c,
            Err(crate::error::CoreError::SandboxUnavailable(_)) => {
                return Err(DetectError::SandboxUnavailable);
            }
            Err(_) => return Err(DetectError::Failed),
        };
        let deadline = Instant::now() + self.timeout;
        loop {
            if !child.alive() {
                break;
            }
            let now = Instant::now();
            if now >= deadline {
                child.kill();
                return Err(DetectError::Timeout);
            }
            tokio::time::sleep(POLL.min(deadline - now)).await;
        }
        if child.exit_code() != Some(0) {
            return Err(DetectError::Failed);
        }
        Ok(parse_list_devices(&child.output().stdout))
    }

    /// Size and layers of a model file, read once per file (header only).
    pub fn model_meta(&self, path: &Path) -> ModelMeta {
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        let mut cache = self.meta.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((s, m)) = cache.get(path)
            && *s == size
        {
            return *m;
        }
        let header = gguf::read_meta(path);
        let h = header.unwrap_or_default();
        if h.block_count.is_none() {
            // AC-044-25: one line, no path.
            tracing::warn!("GGUF header has no block_count; layer split not available");
        } else if h.head_count_kv.is_none() || h.head_dim.is_none() {
            // AC-044-67: the KV size falls back to 256 MiB.
            tracing::warn!("GGUF header has no KV dimensions; assuming a 256 MiB KV cache");
        }
        let m = ModelMeta::new(size, header);
        cache.insert(path.to_path_buf(), (size, m));
        m
    }

    /// True once per session: tells the caller to show the "no GPU" notice
    /// (AC-044-56, Q19: never again, whatever the user changes).
    pub fn take_no_gpu_notice(&self) -> bool {
        !self.no_gpu_noted.swap(true, Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translate::llama::fake::{Behaviour, FakeHost};

    const M1: &str = include_str!("../../tests/fixtures/compute/list-devices-macos-m1.txt");

    #[test]
    fn ac_044_01_the_m1_fixture_has_exactly_one_metal_gpu() {
        let d = parse_list_devices(M1);
        assert_eq!(
            d,
            vec![GpuDevice {
                backend: GpuBackend::Metal,
                id: "MTL0".into(),
                name: "Apple M1".into(),
                total_mib: 12124,
                free_mib: 12123,
            }]
        );
    }

    #[test]
    fn ac_044_01_vulkan_lists_and_odd_lines_are_parsed_without_panic() {
        let text = "Available devices:\n  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 11000 MiB free)\n  Vulkan1: Intel(R) UHD Graphics (Mesa) (8000 MiB, 4000 MiB free)\n  Vulkan2: llvmpipe (LLVM 17.0.6, 256 bits) (30000 MiB, 30000 MiB free)\ngarbage\n: x (1 MiB, 1 MiB free)\n  Vulkan3: broken (a MiB, b MiB free)\n\u{0}\n";
        let d = parse_list_devices(text);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].id, "Vulkan0");
        assert_eq!(d[0].backend, GpuBackend::Vulkan);
        assert_eq!(d[1].name, "Intel(R) UHD Graphics (Mesa)");
        assert_eq!(d[2].name, "llvmpipe (LLVM 17.0.6, 256 bits)");
        assert!(parse_list_devices("").is_empty());
        assert!(parse_list_devices("Available devices:\n").is_empty());
    }

    #[test]
    fn ac_044_58_blas_and_cpu_lines_are_not_gpus() {
        let text = "Available devices:\n  BLAS: Accelerate (0 MiB, 0 MiB free)\n  CPU: Apple M1 (16384 MiB, 9000 MiB free)\n";
        assert!(parse_list_devices(text).is_empty());
        // With Metal hidden (GGML_METAL_DEVICES=0) only BLAS is left: no GPU.
        assert!(
            parse_list_devices("Available devices:\n  BLAS: Accelerate (0 MiB, 0 MiB free)\n")
                .is_empty()
        );
        // The M1 fixture has a BLAS line too and still gives one device.
        assert!(M1.contains("BLAS"));
        assert_eq!(parse_list_devices(M1).len(), 1);
    }

    fn service(host: Arc<FakeHost>, dir: &Path) -> ComputeService {
        ComputeService::new(host, PathBuf::from("llama-server"), dir.join("scratch"))
            .with_supported(true)
            .with_data_dir(dir)
            .with_user_cache_dir(Some(dir.join("cache")))
            .with_versions("1.0.0", "26.0")
    }

    fn host_with(out: &str) -> Arc<FakeHost> {
        FakeHost::new(Behaviour {
            list_devices_output: Some(out.to_string()),
            ..Behaviour::default()
        })
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_04_nothing_runs_until_somebody_asks() {
        let d = tempfile::tempdir().unwrap();
        let host = host_with(M1);
        let _svc = service(host.clone(), d.path());
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(host.spawn_count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_05_one_probe_with_only_list_devices_in_the_cpu_policy() {
        let d = tempfile::tempdir().unwrap();
        let host = host_with(M1);
        let svc = service(host.clone(), d.path());
        let det = svc.detect().await;
        assert_eq!(det.devices.len(), 1);
        assert_eq!(det.error, None);
        assert_eq!(
            host.spawns.lock().unwrap().clone(),
            vec![vec!["--list-devices".to_string()]]
        );
        for flag in crate::translate::llama::FORBIDDEN_FLAGS {
            assert!(!host.spawns.lock().unwrap()[0].contains(&flag.to_string()));
        }
        assert!(!host.spawns.lock().unwrap()[0].contains(&"-m".to_string()));
        // A second ask uses the answer: still one run.
        svc.detect().await;
        assert_eq!(host.spawn_count(), 1);
        // The file was written.
        assert!(d.path().join("compute-devices.json").is_file());
        // AC-044-47: the probe policy is the CPU one.
        let p = host.policies.lock().unwrap()[0].clone();
        assert!(!p.gpu_access && !p.hide_metal && p.capture_output);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_59_the_probe_environment_does_not_hide_metal() {
        let d = tempfile::tempdir().unwrap();
        let host = host_with(M1);
        let svc = service(host.clone(), d.path());
        svc.detect().await;
        let p = host.policies.lock().unwrap()[0].clone();
        let env = crate::sandbox::clean_env(&p);
        assert!(!env.iter().any(|(k, _)| k == "GGML_METAL_DEVICES"));
        for (k, _) in &env {
            assert!(crate::sandbox::ALLOWED_ENV.contains(&k.to_str().unwrap()));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_06_a_matching_cache_means_no_run_in_ten_asks() {
        let d = tempfile::tempdir().unwrap();
        let first = host_with(M1);
        service(first.clone(), d.path()).detect().await;
        assert_eq!(first.spawn_count(), 1);
        let host = host_with(M1);
        for _ in 0..10 {
            // A fresh service each time = a new app run, same key.
            let det = service(host.clone(), d.path()).detect().await;
            assert_eq!(det.devices.len(), 1);
        }
        assert_eq!(host.spawn_count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_07_another_key_probes_again_and_overwrites() {
        let d = tempfile::tempdir().unwrap();
        service(host_with(M1), d.path()).detect().await;
        let host = host_with("Available devices:\n  BLAS: Accelerate (0 MiB, 0 MiB free)\n");
        let svc = service(host.clone(), d.path()).with_versions("1.0.1", "26.0");
        let det = svc.detect().await;
        assert!(det.devices.is_empty());
        assert_eq!(host.spawn_count(), 1);
        let again = service(host.clone(), d.path()).with_versions("1.0.1", "26.0");
        again.detect().await;
        assert_eq!(host.spawn_count(), 1, "the new key is cached");
        // A new OS version is another key.
        let os = service(host.clone(), d.path()).with_versions("1.0.1", "27.0");
        os.detect().await;
        assert_eq!(host.spawn_count(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_08_a_hanging_probe_is_killed_at_30_seconds_and_not_cached() {
        let d = tempfile::tempdir().unwrap();
        let host = FakeHost::new(Behaviour {
            list_devices_hang: true,
            ..Behaviour::default()
        });
        let svc = Arc::new(service(host.clone(), d.path()));
        let s2 = svc.clone();
        let task = tokio::spawn(async move { s2.detect().await });
        tokio::time::sleep(Duration::from_millis(29_999)).await;
        assert!(!host.probe_killed(), "alive at 29 999 ms");
        tokio::time::sleep(Duration::from_millis(5)).await;
        let det = task.await.unwrap();
        assert!(host.probe_killed(), "killed at 30 000 ms");
        assert_eq!(det.error, Some(DetectError::Timeout));
        assert!(det.devices.is_empty());
        assert!(!d.path().join("compute-devices.json").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_09_a_failing_probe_or_a_missing_sandbox_means_no_gpu() {
        let d = tempfile::tempdir().unwrap();
        let host = FakeHost::new(Behaviour {
            list_devices_exit: Some(1),
            ..Behaviour::default()
        });
        let det = service(host.clone(), d.path()).detect().await;
        assert_eq!(det.error, Some(DetectError::Failed));
        assert!(!d.path().join("compute-devices.json").exists());

        let host = host_with(M1);
        *host.status.lock().unwrap() = crate::sandbox::SandboxStatus::unavailable("no sandbox");
        let det = service(host.clone(), d.path()).detect().await;
        assert_eq!(det.error, Some(DetectError::SandboxUnavailable));
        assert_eq!(host.spawn_count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_10_redetect_drops_the_cache_and_runs_exactly_once() {
        let d = tempfile::tempdir().unwrap();
        let host = host_with(M1);
        let svc = service(host.clone(), d.path());
        svc.detect().await;
        assert_eq!(host.spawn_count(), 1);
        let det = svc.redetect().await;
        assert_eq!(host.spawn_count(), 2);
        assert_eq!(det.devices.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_41_detection_needs_no_model() {
        // The probe never gets `-m`; a service built with no model path works.
        let d = tempfile::tempdir().unwrap();
        let host = host_with(M1);
        service(host.clone(), d.path()).detect().await;
        assert!(!host.spawns.lock().unwrap()[0].iter().any(|a| a == "-m"));
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_13_other_os_than_macos_never_spawns() {
        let d = tempfile::tempdir().unwrap();
        let host = host_with(M1);
        let svc = service(host.clone(), d.path()).with_supported(false);
        let det = svc.detect().await;
        assert!(det.devices.is_empty());
        assert_eq!(det.error, None);
        assert_eq!(host.spawn_count(), 0);
    }

    #[test]
    fn ac_044_53_only_this_module_names_the_cache_file() {
        // Static check: no other source file under src/ mentions the file name.
        fn walk(dir: &Path, hits: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, hits);
                } else if p.extension().is_some_and(|x| x == "rs")
                    && std::fs::read_to_string(&p)
                        .unwrap()
                        .contains(&["compute-", "devices.json"].concat())
                {
                    hits.push(p);
                }
            }
        }
        let mut hits = Vec::new();
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut hits,
        );
        assert!(
            hits.iter()
                .all(|p| p.components().any(|c| c.as_os_str() == "compute")),
            "{hits:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_08_a_failed_probe_is_remembered_in_ram_and_only_settings_probes_again() {
        let d = tempfile::tempdir().unwrap();
        let host = FakeHost::new(Behaviour {
            list_devices_hang: true,
            ..Behaviour::default()
        });
        let svc = service(host.clone(), d.path());
        assert_eq!(svc.detect().await.error, Some(DetectError::Timeout));
        // The starts that follow in the session do not wait for the probe again,
        // and keep the original code.
        for _ in 0..3 {
            assert_eq!(svc.detect().await.error, Some(DetectError::Timeout));
        }
        assert_eq!(host.spawn_count(), 1);
        assert!(!d.path().join("compute-devices.json").exists());
        // Opening Settings looks once more; an exit code is `failed`, not `timeout`.
        *host.behaviour.lock().unwrap() = Behaviour {
            list_devices_exit: Some(1),
            ..Behaviour::default()
        };
        assert_eq!(
            svc.detect_for_settings().await.error,
            Some(DetectError::Failed)
        );
        assert_eq!(svc.detect().await.error, Some(DetectError::Failed));
        assert_eq!(host.spawn_count(), 2);
        // Once it works it is remembered like any answer.
        *host.behaviour.lock().unwrap() = Behaviour {
            list_devices_output: Some(M1.to_string()),
            ..Behaviour::default()
        };
        assert_eq!(svc.detect_for_settings().await.devices.len(), 1);
        svc.detect().await;
        svc.detect_for_settings().await;
        assert_eq!(host.spawn_count(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ac_044_65_deaths_of_both_processes_count_together_within_60_seconds() {
        let d = tempfile::tempdir().unwrap();
        let svc = service(host_with(M1), d.path());
        assert!(!svc.note_gpu_death(), "the first death is restarted");
        tokio::time::sleep(Duration::from_secs(40)).await;
        assert!(svc.note_gpu_death(), "second one at 40 s: given up");
        svc.clear_gpu_fallback();
        assert!(!svc.note_gpu_death());
        tokio::time::sleep(Duration::from_secs(61)).await;
        assert!(!svc.note_gpu_death(), "the one at 61 s starts a new window");
    }
}
