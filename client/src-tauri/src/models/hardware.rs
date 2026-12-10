//! Hardware checks for models (SPEC-026 §4.3, §4.7): pure functions over a
//! snapshot of the machine and the policy, so they are easy to test.

use serde::Serialize;

use super::catalog::{HardwarePolicy, ModelEntry, Tier};

/// What the machine offers. RAM, architecture, cores and CPU features are read
/// once when the app opens (NFR-026-09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwSnapshot {
    pub ram_mb: u64,
    pub arch: String,
    pub os: String,
    pub physical_cores: u32,
    pub cpu_features: Vec<String>,
}

/// Why a model cannot be downloaded / activated (AC-026-35).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum BlockReason {
    Ram {
        required_mb: u64,
        available_mb: u64,
    },
    Disk {
        needed_bytes: u64,
        available_bytes: u64,
    },
    CpuFeature {
        feature: String,
    },
    Arch {
        arch: String,
    },
}

/// Why a model "may be slow" (AC-026-11, 12, 41). Only a warning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SlowReason {
    /// The machine's tier is below the model's lowest tier.
    Tier {
        machine: Tier,
        model: Tier,
    },
    /// The model needs more than `slow_ram_ratio` of the RAM.
    Ram {
        required_mb: u64,
        total_mb: u64,
    },
    NoCpuFeature {
        feature: String,
    },
    FewCores {
        cores: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub ram_mb: u64,
    pub tier: Tier,
    /// RAM kept free for the system on top of what models need; the UI uses
    /// it to tell whether two models fit together (SPEC-045).
    pub ram_headroom_mb: u64,
    /// Free disk now, and the margins of `disk_needed` (ratio in thousandths),
    /// so the first-run guide can check two downloads together (SPEC-045 AC-045-51).
    pub free_disk_bytes: u64,
    pub disk_margin_permille: u64,
    pub disk_margin_mb: u64,
}

/// (os, arch) pairs the packaged `llama-server` exists for (`fetch-llama.sh`).
const BUILDS: [(&str, &str); 4] = [
    ("macos", "aarch64"),
    ("macos", "x86_64"),
    ("windows", "x86_64"),
    ("linux", "x86_64"),
];

fn runs_on_llama(e: &ModelEntry) -> bool {
    e.runtime == "llama.cpp"
}

/// Reasons that stop a model from being downloaded or activated, disk aside:
/// RAM, CPU features, architecture (AC-026-36, 38).
pub fn hardware_blocks(
    e: &ModelEntry,
    hw: &HwSnapshot,
    policy: &HardwarePolicy,
) -> Vec<BlockReason> {
    let mut out = Vec::new();
    let needed_mb = e.ram_required_mb.saturating_add(policy.ram_headroom_mb);
    if hw.ram_mb < needed_mb {
        out.push(BlockReason::Ram {
            required_mb: needed_mb,
            available_mb: hw.ram_mb,
        });
    }
    if runs_on_llama(e) {
        if !BUILDS.contains(&(hw.os.as_str(), hw.arch.as_str())) {
            out.push(BlockReason::Arch {
                arch: hw.arch.clone(),
            });
        } else {
            let mut required: Vec<&String> = policy
                .required_cpu_features
                .get(&hw.arch)
                .map(|v| v.iter().collect())
                .unwrap_or_default();
            required.extend(e.required_cpu_features.iter());
            // The packaged macOS x86_64 llama-server is built with -march=native
            // (AVX2 + FMA) and has no CPU variants (ADR-008, SPEC-026 Q13).
            let mac_avx2 = "avx2".to_string();
            if hw.os == "macos" && hw.arch == "x86_64" {
                required.push(&mac_avx2);
            }
            let mut seen: Vec<&String> = Vec::new();
            for f in required {
                if !seen.contains(&f) && !hw.cpu_features.contains(f) {
                    out.push(BlockReason::CpuFeature { feature: f.clone() });
                }
                seen.push(f);
            }
        }
    }
    out
}

/// Free disk needed for `remaining` bytes (AC-006-10, margins from the policy).
pub fn disk_needed(remaining: u64, policy: &HardwarePolicy) -> u64 {
    (remaining as f64 * policy.disk_margin_ratio).round() as u64
        + policy.disk_margin_mb.saturating_mul(1024 * 1024)
}

/// Reasons for "may be slow", whether or not the model is suggested.
pub fn slow_reasons(
    e: &ModelEntry,
    hw: &HwSnapshot,
    policy: &HardwarePolicy,
    machine: Tier,
) -> Vec<SlowReason> {
    let mut out = Vec::new();
    let tiers = e.tiers();
    let lowest = tiers.iter().min().copied();
    if let Some(model) = lowest
        && machine < model
    {
        out.push(SlowReason::Tier { machine, model });
    }
    if (e.ram_required_mb as f64) > policy.slow_ram_ratio * hw.ram_mb as f64 {
        out.push(SlowReason::Ram {
            required_mb: e.ram_required_mb,
            total_mb: hw.ram_mb,
        });
    }
    if runs_on_llama(e) && lowest.is_some_and(|t| t >= Tier::Standard) {
        for f in policy
            .slow_without_cpu_features
            .get(&hw.arch)
            .into_iter()
            .flatten()
        {
            if !hw.cpu_features.contains(f) {
                out.push(SlowReason::NoCpuFeature { feature: f.clone() });
            }
        }
        if hw.physical_cores < policy.slow_min_physical_cores {
            out.push(SlowReason::FewCores {
                cores: hw.physical_cores,
            });
        }
    }
    out
}
