//! Host facts the store needs (RAM, free disk). Behind a trait so tests can fake them.

use std::path::Path;

/// CPU features checked against the hardware policy (SPEC-026 AC-026-47).
pub const ALL_CPU_FEATURES: [&str; 6] = ["sse4.2", "avx", "avx2", "fma", "f16c", "neon"];

pub trait SystemInfo: Send + Sync {
    fn total_ram_mb(&self) -> u64;
    /// `"macos"` / `"windows"` / `"linux"`.
    fn os(&self) -> String {
        std::env::consts::OS.to_string()
    }
    /// `"x86_64"` / `"aarch64"` / …
    fn arch(&self) -> String {
        std::env::consts::ARCH.to_string()
    }
    /// Physical cores (not hyper-threads).
    fn physical_cores(&self) -> u32 {
        8
    }
    /// Names from [`ALL_CPU_FEATURES`] the CPU supports. Default: all of them.
    fn cpu_features(&self) -> Vec<String> {
        ALL_CPU_FEATURES.iter().map(|s| s.to_string()).collect()
    }
    /// Free bytes on the volume containing `path` (which may not exist yet).
    fn free_disk_bytes(&self, path: &Path) -> u64;
}

/// Real implementation backed by `sysinfo`. When a value cannot be read it is
/// reported as unlimited, so a detection failure never blocks the user.
pub struct RealSystem;

/// Architecture, cores and CPU features never change while the app runs: read once.
struct CpuFacts {
    arch: String,
    cores: u32,
    features: Vec<String>,
}

fn cpu_facts() -> &'static CpuFacts {
    static FACTS: std::sync::OnceLock<CpuFacts> = std::sync::OnceLock::new();
    FACTS.get_or_init(|| {
        let mut features: Vec<String> = Vec::new();
        #[cfg(target_arch = "x86_64")]
        {
            macro_rules! probe {
                ($($name:tt),*) => {$(
                    if std::arch::is_x86_feature_detected!($name) {
                        features.push($name.to_string());
                    }
                )*};
            }
            probe!("sse4.2", "avx", "avx2", "fma", "f16c", "avx512f");
        }
        #[cfg(target_arch = "aarch64")]
        {
            // NEON is part of the aarch64 baseline.
            features.push("neon".to_string());
            if std::arch::is_aarch64_feature_detected!("dotprod") {
                features.push("dotprod".to_string());
            }
            if std::arch::is_aarch64_feature_detected!("i8mm") {
                features.push("i8mm".to_string());
            }
        }
        let cores = sysinfo::System::physical_core_count()
            .ok()
            .or_else(|| std::thread::available_parallelism().ok().map(|n| n.get()))
            .unwrap_or(4) as u32;
        CpuFacts {
            arch: std::env::consts::ARCH.to_string(),
            cores,
            features,
        }
    })
}

impl SystemInfo for RealSystem {
    fn arch(&self) -> String {
        cpu_facts().arch.clone()
    }

    fn physical_cores(&self) -> u32 {
        cpu_facts().cores
    }

    fn cpu_features(&self) -> Vec<String> {
        cpu_facts().features.clone()
    }

    fn total_ram_mb(&self) -> u64 {
        match sysinfo::System::new() {
            Ok(mut s) => {
                s.refresh_memory();
                s.total_memory() / 1024 / 1024
            }
            Err(_) => u64::MAX,
        }
    }

    fn free_disk_bytes(&self, path: &Path) -> u64 {
        let existing = path
            .ancestors()
            .find(|p| p.exists())
            .and_then(|p| p.canonicalize().ok());
        let Some(existing) = existing else {
            return u64::MAX;
        };
        let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
            return u64::MAX;
        };
        disks
            .iter()
            .filter(|d| existing.starts_with(d.mount_point()))
            .max_by_key(|d| d.mount_point().as_os_str().len())
            .map(|d| d.available_space())
            .unwrap_or(u64::MAX)
    }
}
