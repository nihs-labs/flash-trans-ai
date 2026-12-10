//! Tauri commands exposed to the frontend.

use serde::Serialize;

use crate::lang::Lang;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub languages: Vec<Lang>,
    /// `macos` | `windows` | `linux` — used to format shortcut hints (AC-001-15).
    pub os: &'static str,
    /// Logical CPU count, upper bound for `performance.cpu_threads` (AC-008-13).
    pub cpu_cores: u32,
    /// Debug build run outside a `.app` bundle: macOS grants Screen Recording to
    /// the terminal instead of the app (SPEC-002 AC-002-20).
    pub dev_unbundled: bool,
}

pub fn cpu_cores() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

/// Physical cores (no hyper-threads); llama.cpp is fastest with these
/// (SPEC-004 AC-01). Falls back to logical cores when unknown.
pub fn physical_cores() -> u32 {
    sysinfo::System::physical_core_count()
        .ok()
        .map(|n| n as u32)
        .filter(|n| *n > 0)
        .unwrap_or_else(cpu_cores)
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "FlashTransAI",
        version: env!("CARGO_PKG_VERSION"),
        languages: Lang::ALL.to_vec(),
        os: std::env::consts::OS,
        cpu_cores: cpu_cores(),
        dev_unbundled: crate::pipeline::permission::running_unbundled_dev(),
    }
}

/// How this copy was installed: `"store"` inside the Microsoft Store package, else `"direct"` (SPEC-057 AC-057-10).
#[tauri::command]
pub fn app_distribution() -> crate::distribution::Distribution {
    crate::distribution::distribution()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `version = "x.y.z"` from the `[package]` table of Cargo.toml.
    fn cargo_toml_version() -> String {
        include_str!("../Cargo.toml")
            .lines()
            .find_map(|l| l.strip_prefix("version = \""))
            .and_then(|rest| rest.split('"').next())
            .expect("Cargo.toml has a package version")
            .to_string()
    }

    #[test]
    fn ac_000_12_app_info_reports_version_and_languages() {
        let info = app_info();
        assert_eq!(info.version, cargo_toml_version());

        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("valid tauri.conf.json");
        assert_eq!(
            conf["version"], info.version,
            "tauri.conf.json version drifted"
        );

        let json = serde_json::to_value(&info).expect("serializable");
        assert_eq!(json["name"], "FlashTransAI");
        assert_eq!(json["languages"], serde_json::json!(["vi", "en", "ja"]));
    }

    #[test]
    fn ac_008_13_app_info_reports_cpu_cores_and_os() {
        let info = app_info();
        assert!(info.cpu_cores >= 1);
        assert_eq!(info.os, std::env::consts::OS);
    }
}
