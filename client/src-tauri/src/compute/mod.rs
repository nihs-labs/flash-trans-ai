//! Which device runs the translation model (SPEC-044, phase A: macOS).
//!
//! Everything here is pure or tiny: the setting, the devices `llama-server
//! --list-devices` reports, the table that picks the effective device
//! (`resolve_device`, §6.3) and the mapping of a failed GPU start to a reason.
//! Finding the devices is in [`detect`]; the process side (arguments, restart,
//! fall back to CPU) is in `translate::llama`.

pub mod detect;
pub mod gguf;

use serde::{Deserialize, Serialize};

/// `performance.compute_device` (SPEC-044 AC-044-11/12).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComputeDevice {
    #[default]
    Auto,
    Cpu,
    Gpu,
    Hybrid,
}

/// GPU API, from the prefix of the device id in `--list-devices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuBackend {
    Metal,
    Vulkan,
}

impl GpuBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            GpuBackend::Metal => "metal",
            GpuBackend::Vulkan => "vulkan",
        }
    }
}

/// One GPU of `llama-server --list-devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuDevice {
    pub backend: GpuBackend,
    pub id: String,
    pub name: String,
    pub total_mib: u64,
    pub free_mib: u64,
}

/// A GPU needs at least this much free memory to count (AC-044-03).
pub const GPU_MIN_FREE_MIB: u64 = 1024;
/// Software renderers that are not a GPU (AC-044-02), compared in lower case.
const SOFTWARE_GPUS: [&str; 5] = [
    "llvmpipe",
    "lavapipe",
    "swiftshader",
    "microsoft basic render",
    "dozen",
];
/// Compute buffer on top of the model and the KV cache (ADR-019: 54-83 MiB measured).
pub const COMPUTE_BUFFER_MIB: u64 = 150;
/// The context the app starts every server with.
pub const CTX_TOKENS: u64 = 2048;
/// KV size when the header does not say (ADR-019: 70-155 MiB measured).
const KV_FALLBACK_MIB: u64 = 256;

/// Whether `Auto` may pick this GPU: only Metal on Apple Silicon until a spike
/// shows another one is faster than the CPU (`AUTO_GPU_BACKENDS`, Q3).
pub fn auto_allows(backend: GpuBackend, aarch64: bool) -> bool {
    backend == GpuBackend::Metal && aarch64
}

/// Drops software renderers and GPUs with too little free memory.
pub fn usable_gpus(devices: &[GpuDevice]) -> Vec<GpuDevice> {
    devices
        .iter()
        .filter(|d| {
            let name = d.name.to_lowercase();
            d.free_mib >= GPU_MIN_FREE_MIB && !SOFTWARE_GPUS.iter().any(|s| name.contains(s))
        })
        .cloned()
        .collect()
}

/// The GPU with the most free memory; the first one on a tie (AC-044-42).
pub fn best_gpu(devices: &[GpuDevice]) -> Option<&GpuDevice> {
    let mut best: Option<&GpuDevice> = None;
    for d in devices {
        if best.is_none_or(|b| d.free_mib > b.free_mib) {
            best = Some(d);
        }
    }
    best
}

/// What the running process uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Cpu,
    Gpu,
    Hybrid,
}

/// Why the effective device is not what the setting says (shown in Settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceNote {
    /// `hybrid` and the whole model fits: same as `gpu` (AC-044-23).
    SameAsGpu,
    /// `gpu` but only part of the layers fit (AC-044-24).
    PartialGpu,
    /// `gpu` / `hybrid` but not even one layer fits (AC-044-24).
    GpuOom,
}

/// The device of one `llama-server` process (`resolve_device` result).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveDevice {
    pub kind: DeviceKind,
    pub backend: Option<GpuBackend>,
    /// `--device <id>`; `None` for the CPU.
    pub device_id: Option<String>,
    pub name: String,
    /// Layers on the GPU (`-ngl`; `gpu` always sends 999).
    pub n_gpu_layers: u32,
    /// `block_count + 1`, 0 when the header could not be read.
    pub total_layers: u32,
    pub note: Option<DeviceNote>,
}

impl EffectiveDevice {
    pub fn cpu() -> Self {
        Self {
            kind: DeviceKind::Cpu,
            backend: None,
            device_id: None,
            name: String::new(),
            n_gpu_layers: 0,
            total_layers: 0,
            note: None,
        }
    }

    fn cpu_with(note: DeviceNote) -> Self {
        Self {
            note: Some(note),
            ..Self::cpu()
        }
    }

    /// Two devices that need the same command line (AC-044-30).
    pub fn same_launch(&self, o: &Self) -> bool {
        self.kind == o.kind && self.device_id == o.device_id && self.n_gpu_layers == o.n_gpu_layers
    }
}

impl Default for EffectiveDevice {
    fn default() -> Self {
        Self::cpu()
    }
}

/// What `resolve_device` needs to know about the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelMeta {
    pub file_mib: u64,
    /// `block_count + 1` (b12551 counts the output layer, ADR-019 S1).
    pub n_layers: Option<u32>,
    pub kv_mib: u64,
}

impl ModelMeta {
    /// From the file size and the GGUF header (`None` header = unreadable).
    pub fn new(file_bytes: u64, header: Option<gguf::GgufMeta>) -> Self {
        let file_mib = file_bytes.div_ceil(1024 * 1024);
        let h = header.unwrap_or_default();
        let kv_mib = match (h.block_count, h.head_count_kv, h.head_dim) {
            (Some(l), Some(kv), Some(d)) => kv_mib(l, kv, d),
            _ => KV_FALLBACK_MIB,
        };
        Self {
            file_mib,
            n_layers: h.block_count.map(|b| b + 1),
            kv_mib,
        }
    }

    /// `M`: file + KV cache + compute buffer (MiB).
    pub fn needed_mib(&self) -> u64 {
        self.file_mib + self.kv_mib + COMPUTE_BUFFER_MIB
    }
}

/// KV cache of `-c 2048 -ctk q8_0 -ctv q8_0` in MiB (q8_0 = 34 bytes / 32 values).
pub fn kv_mib(block_count: u32, head_count_kv: u32, head_dim: u32) -> u64 {
    let values =
        2 * u64::from(block_count) * CTX_TOKENS * u64::from(head_count_kv) * u64::from(head_dim);
    (values * 34 / 32).div_ceil(1024 * 1024)
}

/// GPU budget `B` (MiB) of a device with `free_mib` free; may be negative.
pub fn budget_mib(free_mib: u64) -> i64 {
    (free_mib as f64 * 0.9).floor() as i64 - 512
}

/// Per-session flags of the choice (`gpu_disabled` = fell back to CPU).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionFlags {
    pub gpu_disabled: bool,
}

/// The table of SPEC-044 §6.3.
pub fn resolve_device(
    setting: ComputeDevice,
    devices: &[GpuDevice],
    model: &ModelMeta,
    flags: SessionFlags,
    aarch64: bool,
) -> EffectiveDevice {
    if setting == ComputeDevice::Cpu || flags.gpu_disabled {
        return EffectiveDevice::cpu();
    }
    let usable = usable_gpus(devices);
    let Some(gpu) = best_gpu(&usable) else {
        return EffectiveDevice::cpu();
    };
    let b = budget_mib(gpu.free_mib);
    let fits = b >= model.needed_mib() as i64;
    let total = model.n_layers.unwrap_or(0);
    let on = |kind: DeviceKind, layers: u32, note: Option<DeviceNote>| EffectiveDevice {
        kind,
        backend: Some(gpu.backend),
        device_id: Some(gpu.id.clone()),
        name: gpu.name.clone(),
        n_gpu_layers: layers,
        total_layers: total,
        note,
    };
    match setting {
        ComputeDevice::Cpu => EffectiveDevice::cpu(),
        ComputeDevice::Auto => {
            if fits && auto_allows(gpu.backend, aarch64) {
                on(DeviceKind::Gpu, total, None)
            } else {
                // Metal with `B < M`: split layers were slower than both (ADR-019 S2).
                EffectiveDevice::cpu()
            }
        }
        ComputeDevice::Gpu | ComputeDevice::Hybrid => {
            let hybrid = setting == ComputeDevice::Hybrid;
            if fits {
                return on(
                    DeviceKind::Gpu,
                    total,
                    hybrid.then_some(DeviceNote::SameAsGpu),
                );
            }
            // Not the whole model: as many layers as fit (AC-044-22), which
            // needs the layer count (AC-044-25).
            let Some(n) = model.n_layers.filter(|n| *n > 0) else {
                return EffectiveDevice::cpu_with(DeviceNote::GpuOom);
            };
            let per_layer = model.file_mib.div_ceil(u64::from(n)).max(1) as i64;
            let room = b - model.kv_mib as i64 - COMPUTE_BUFFER_MIB as i64;
            let x = room.div_euclid(per_layer);
            if x < 1 {
                return EffectiveDevice::cpu_with(DeviceNote::GpuOom);
            }
            let x = (x as u64).min(u64::from(n)) as u32;
            on(
                DeviceKind::Hybrid,
                x,
                (!hybrid).then_some(DeviceNote::PartialGpu),
            )
        }
    }
}

/// Why a GPU process was given up for the CPU (`compute://fallback`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackReason {
    GpuOom,
    GpuDriver,
    GpuUnstable,
    GpuUnknown,
}

impl FallbackReason {
    pub fn code(self) -> &'static str {
        match self {
            FallbackReason::GpuOom => "gpu_oom",
            FallbackReason::GpuDriver => "gpu_driver",
            FallbackReason::GpuUnstable => "gpu_unstable",
            FallbackReason::GpuUnknown => "gpu_unknown",
        }
    }
}

/// Maps the stderr of a server that died before `/health` to a reason
/// (AC-044-33/34). Only the code leaves this function (AC-044-39).
pub fn classify_stderr(stderr: &str) -> FallbackReason {
    let s = stderr.to_lowercase();
    let has = |pats: &[&str]| pats.iter().any(|p| s.contains(&p.to_lowercase()));
    if has(&[
        "failed to allocate",
        "out of memory",
        "ErrorOutOfDeviceMemory",
        "kIOGPUCommandBufferCallbackErrorOutOfMemory",
    ]) {
        FallbackReason::GpuOom
    } else if has(&[
        "failed to initialize",
        "no devices",
        "vk::",
        "MTLCreateSystemDefaultDevice",
    ]) {
        FallbackReason::GpuDriver
    } else {
        FallbackReason::GpuUnknown
    }
}

/// What the UI shows for a running process (`translate://model` `device`, AC-044-43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    pub kind: DeviceKind,
    pub backend: Option<GpuBackend>,
    pub name: String,
    pub gpu_layers: u32,
    pub total_layers: u32,
    pub threads: u32,
}

impl DeviceInfo {
    pub fn new(d: &EffectiveDevice, threads: u32) -> Self {
        Self {
            kind: d.kind,
            backend: d.backend,
            name: d.name.clone(),
            gpu_layers: if d.kind == DeviceKind::Cpu {
                0
            } else {
                d.n_gpu_layers
            },
            total_layers: d.total_layers,
            threads,
        }
    }
}

/// Reads `FLASHTRANS_COMPUTE_DEVICE` for `pnpm eval` (AC-044-54). `None` =
/// unset; a wrong value is an error the eval turns into a non-zero exit.
pub fn eval_setting(var: Option<&str>) -> Result<Option<ComputeDevice>, String> {
    match var.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some("auto") => Ok(Some(ComputeDevice::Auto)),
        Some("cpu") => Ok(Some(ComputeDevice::Cpu)),
        Some("gpu") => Ok(Some(ComputeDevice::Gpu)),
        Some("hybrid") => Ok(Some(ComputeDevice::Hybrid)),
        Some(other) => Err(format!(
            "FLASHTRANS_COMPUTE_DEVICE must be auto, cpu, gpu or hybrid (got `{other}`)"
        )),
    }
}

/// `FLASHTRANS_COMPUTE_DEVICE` for the eval binaries: `auto` when unset.
pub fn eval_device() -> Result<ComputeDevice, String> {
    Ok(
        eval_setting(std::env::var("FLASHTRANS_COMPUTE_DEVICE").ok().as_deref())?
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metal(free: u64) -> GpuDevice {
        GpuDevice {
            backend: GpuBackend::Metal,
            id: "MTL0".into(),
            name: "Apple M1".into(),
            total_mib: 12124,
            free_mib: free,
        }
    }

    fn vulkan(id: &str, name: &str, free: u64) -> GpuDevice {
        GpuDevice {
            backend: GpuBackend::Vulkan,
            id: id.into(),
            name: name.into(),
            total_mib: free + 100,
            free_mib: free,
        }
    }

    /// Hy-MT2 1.8B: 1081 MiB file, block_count 32 (33 layers), 70 MiB KV.
    fn hymt() -> ModelMeta {
        ModelMeta {
            file_mib: 1081,
            n_layers: Some(33),
            kv_mib: 70,
        }
    }

    #[test]
    fn ac_044_02_software_gpus_are_dropped() {
        let d = [
            vulkan("Vulkan0", "llvmpipe (LLVM 17.0.6, 256 bits)", 8000),
            vulkan("Vulkan1", "NVIDIA GeForce RTX 3060", 6000),
            vulkan("Vulkan2", "Microsoft Basic Render Driver", 4000),
            vulkan("Vulkan3", "SwiftShader Device", 4000),
        ];
        let u = usable_gpus(&d);
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].id, "Vulkan1");
    }

    #[test]
    fn ac_044_03_a_gpu_needs_1024_mib_free() {
        assert!(usable_gpus(&[metal(1023)]).is_empty());
        assert_eq!(usable_gpus(&[metal(1024)]).len(), 1);
    }

    #[test]
    fn ac_044_19_resolve_table_has_the_right_answer_in_all_16_cells() {
        use ComputeDevice::*;
        let big = [metal(12123)]; // B = 10398
        let small = [metal(1800)]; // B = 1108: room for some layers, not all
        let vk = [vulkan("Vulkan0", "NVIDIA GeForce RTX 3060", 8000)];
        let none: [GpuDevice; 0] = [];
        let m = hymt();
        let run = |s, d: &[GpuDevice]| resolve_device(s, d, &m, SessionFlags::default(), true);
        let kinds = |s, d: &[GpuDevice]| {
            let e = run(s, d);
            (e.kind, e.n_gpu_layers)
        };
        // No GPU: always CPU.
        for s in [Auto, Cpu, Gpu, Hybrid] {
            assert_eq!(kinds(s, &none), (DeviceKind::Cpu, 0), "{s:?} none");
        }
        // Metal, the model fits.
        assert_eq!(kinds(Auto, &big), (DeviceKind::Gpu, 33));
        assert_eq!(kinds(Cpu, &big), (DeviceKind::Cpu, 0));
        assert_eq!(kinds(Gpu, &big), (DeviceKind::Gpu, 33));
        assert_eq!(kinds(Hybrid, &big), (DeviceKind::Gpu, 33));
        // Metal, B < M but at least one layer fits.
        let (k, n) = kinds(Hybrid, &small);
        assert_eq!(k, DeviceKind::Hybrid);
        assert!((1..33).contains(&n), "{n}");
        assert_eq!(kinds(Auto, &small), (DeviceKind::Cpu, 0));
        assert_eq!(kinds(Cpu, &small), (DeviceKind::Cpu, 0));
        assert_eq!(kinds(Gpu, &small), (DeviceKind::Hybrid, n));
        // Vulkan, the model fits: Auto stays on the CPU (Q3).
        assert_eq!(kinds(Auto, &vk), (DeviceKind::Cpu, 0));
        assert_eq!(kinds(Cpu, &vk), (DeviceKind::Cpu, 0));
        assert_eq!(kinds(Gpu, &vk), (DeviceKind::Gpu, 33));
        assert_eq!(kinds(Hybrid, &vk), (DeviceKind::Gpu, 33));
    }

    #[test]
    fn ac_044_19_gpu_disabled_for_the_session_means_cpu() {
        let e = resolve_device(
            ComputeDevice::Gpu,
            &[metal(12123)],
            &hymt(),
            SessionFlags { gpu_disabled: true },
            true,
        );
        assert_eq!(e.kind, DeviceKind::Cpu);
    }

    #[test]
    fn ac_044_22_hybrid_layers_use_the_formula_with_the_output_layer() {
        // block_count 28 -> 29 layers; file 1056 MiB -> 37 MiB per layer.
        let m = ModelMeta {
            file_mib: 1056,
            n_layers: Some(29),
            kv_mib: 121,
        };
        // Free memory chosen so only 20 layers fit: B = 1047, room = B - 121 - 150
        // = 776 = 20 * 37 + 36.
        let free = 1733;
        assert_eq!(budget_mib(free), 1047);
        let e = resolve_device(
            ComputeDevice::Hybrid,
            &[metal(free)],
            &m,
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.kind, DeviceKind::Hybrid);
        assert_eq!(e.n_gpu_layers, 20);
        assert_eq!(e.total_layers, 29);
        // The model fits: all layers = block_count + 1, not block_count.
        let e = resolve_device(
            ComputeDevice::Hybrid,
            &[metal(12123)],
            &m,
            SessionFlags::default(),
            true,
        );
        assert_eq!((e.kind, e.n_gpu_layers), (DeviceKind::Gpu, 29));
    }

    #[test]
    fn ac_044_23_hybrid_that_fits_says_it_runs_like_gpu() {
        let e = resolve_device(
            ComputeDevice::Hybrid,
            &[metal(12123)],
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.note, Some(DeviceNote::SameAsGpu));
        let g = resolve_device(
            ComputeDevice::Gpu,
            &[metal(12123)],
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(g.note, None);
    }

    #[test]
    fn ac_044_24_gpu_that_does_not_fit_runs_the_layers_that_do() {
        let e = resolve_device(
            ComputeDevice::Gpu,
            &[metal(1800)],
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.kind, DeviceKind::Hybrid);
        assert_eq!(e.note, Some(DeviceNote::PartialGpu));
        assert!(e.n_gpu_layers >= 1 && e.n_gpu_layers < 33);
        // Not even one layer (a big model, little memory): CPU with the reason.
        let big_model = ModelMeta {
            file_mib: 8000,
            ..hymt()
        };
        let e = resolve_device(
            ComputeDevice::Gpu,
            &[metal(1024)],
            &big_model,
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.kind, DeviceKind::Cpu);
        assert_eq!(e.note, Some(DeviceNote::GpuOom));
    }

    #[test]
    fn ac_044_25_without_block_count_hybrid_is_gpu_or_cpu() {
        let m = ModelMeta {
            n_layers: None,
            ..hymt()
        };
        let run = |free| {
            resolve_device(
                ComputeDevice::Hybrid,
                &[metal(free)],
                &m,
                SessionFlags::default(),
                true,
            )
            .kind
        };
        assert_eq!(run(12123), DeviceKind::Gpu);
        assert_eq!(run(1800), DeviceKind::Cpu);
        // The reason is kept: the GPU is too small and the layers cannot be counted.
        let e = resolve_device(
            ComputeDevice::Gpu,
            &[metal(1800)],
            &m,
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.note, Some(DeviceNote::GpuOom));
    }

    #[test]
    fn ac_044_26_auto_never_picks_vulkan_or_a_non_arm_metal() {
        let vk = [vulkan("Vulkan0", "NVIDIA GeForce RTX 3060", 8000)];
        let e = resolve_device(
            ComputeDevice::Auto,
            &vk,
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.kind, DeviceKind::Cpu);
        let e = resolve_device(
            ComputeDevice::Auto,
            &[metal(12123)],
            &hymt(),
            SessionFlags::default(),
            false,
        );
        assert_eq!(e.kind, DeviceKind::Cpu);
        // The user can still choose it by hand.
        let e = resolve_device(
            ComputeDevice::Gpu,
            &vk,
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.kind, DeviceKind::Gpu);
        assert_eq!(e.device_id.as_deref(), Some("Vulkan0"));
    }

    #[test]
    fn ac_044_42_the_gpu_with_the_most_free_memory_wins() {
        let d = [
            vulkan("Vulkan0", "Intel UHD", 2048),
            vulkan("Vulkan1", "NVIDIA GeForce RTX 3060", 7800),
        ];
        let e = resolve_device(
            ComputeDevice::Gpu,
            &d,
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.device_id.as_deref(), Some("Vulkan1"));
        assert_eq!(e.name, "NVIDIA GeForce RTX 3060");
        // A tie takes the first.
        let d = [vulkan("Vulkan0", "A", 4000), vulkan("Vulkan1", "B", 4000)];
        let e = resolve_device(
            ComputeDevice::Gpu,
            &d,
            &hymt(),
            SessionFlags::default(),
            true,
        );
        assert_eq!(e.device_id.as_deref(), Some("Vulkan0"));
    }

    #[test]
    fn ac_044_22_kv_cache_matches_what_adr_019_measured() {
        // Qwen3 1.7B: 28 layers, 8 KV heads, head_dim 128 -> 121 MiB measured.
        assert_eq!(kv_mib(28, 8, 128), 119);
        // Qwen3 4B 2507: 36 layers, 8 KV heads, head_dim 128 -> 155 MiB measured.
        assert_eq!(kv_mib(36, 8, 128), 153);
    }

    #[test]
    fn ac_044_67_a_header_without_kv_dimensions_assumes_256_mib_of_kv_cache() {
        let h = gguf::GgufMeta {
            block_count: Some(28),
            head_count_kv: None,
            head_dim: None,
        };
        let m = ModelMeta::new(1100 * 1024 * 1024, Some(h));
        assert_eq!(m.kv_mib, 256);
        assert_eq!(m.needed_mib(), 1100 + 256 + 150);
        assert_eq!(m.n_layers, Some(29));
    }

    #[test]
    fn ac_044_33_stderr_maps_to_a_reason_code() {
        for s in [
            "ggml_metal: failed to allocate buffer",
            "ggml_vulkan: vk::Device::allocateMemory: ErrorOutOfDeviceMemory",
            "kIOGPUCommandBufferCallbackErrorOutOfMemory",
            "CUDA error: out of memory",
        ] {
            assert_eq!(classify_stderr(s), FallbackReason::GpuOom, "{s}");
        }
    }

    #[test]
    fn ac_044_34_driver_errors_and_unknown_ones_have_their_own_codes() {
        for s in [
            "failed to initialize the Vulkan instance",
            "no devices found",
            "ggml_vulkan: vk::createInstance",
            "MTLCreateSystemDefaultDevice returned nil",
        ] {
            assert_eq!(classify_stderr(s), FallbackReason::GpuDriver, "{s}");
        }
        assert_eq!(
            classify_stderr("segmentation fault"),
            FallbackReason::GpuUnknown
        );
        assert_eq!(classify_stderr(""), FallbackReason::GpuUnknown);
    }

    #[test]
    fn ac_044_54_the_eval_variable_is_checked() {
        assert_eq!(eval_setting(None), Ok(None));
        assert_eq!(eval_setting(Some("")), Ok(None));
        assert_eq!(eval_setting(Some("gpu")), Ok(Some(ComputeDevice::Gpu)));
        assert_eq!(
            eval_setting(Some("hybrid")),
            Ok(Some(ComputeDevice::Hybrid))
        );
        assert!(eval_setting(Some("tpu")).is_err());
    }
}
