use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Desktop platform the app is built for (`<os>-<arch>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Platform {
    #[serde(rename = "macos-aarch64")]
    MacosAarch64,
    #[serde(rename = "macos-x86_64")]
    MacosX86_64,
    #[serde(rename = "windows-x86_64")]
    WindowsX86_64,
    #[serde(rename = "linux-x86_64")]
    LinuxX86_64,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown platform {0:?}")]
pub struct ParsePlatformError(pub String);

impl Platform {
    pub const ALL: [Platform; 4] = [
        Platform::MacosAarch64,
        Platform::MacosX86_64,
        Platform::WindowsX86_64,
        Platform::LinuxX86_64,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Platform::MacosAarch64 => "macos-aarch64",
            Platform::MacosX86_64 => "macos-x86_64",
            Platform::WindowsX86_64 => "windows-x86_64",
            Platform::LinuxX86_64 => "linux-x86_64",
        }
    }

    /// The `{{target}}` value the Tauri updater sends (`darwin`, `windows`, `linux`).
    pub const fn tauri_target(self) -> &'static str {
        match self {
            Platform::MacosAarch64 | Platform::MacosX86_64 => "darwin",
            Platform::WindowsX86_64 => "windows",
            Platform::LinuxX86_64 => "linux",
        }
    }

    /// The `{{arch}}` value the Tauri updater sends (`aarch64`, `x86_64`).
    pub const fn arch(self) -> &'static str {
        match self {
            Platform::MacosAarch64 => "aarch64",
            Platform::MacosX86_64 | Platform::WindowsX86_64 | Platform::LinuxX86_64 => "x86_64",
        }
    }

    /// Maps the Tauri updater `{{target}}`/`{{arch}}` pair back to a platform.
    pub fn from_tauri(target: &str, arch: &str) -> Option<Platform> {
        Platform::ALL
            .into_iter()
            .find(|p| p.tauri_target() == target && p.arch() == arch)
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Platform {
    type Err = ParsePlatformError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Platform::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| ParsePlatformError(s.to_owned()))
    }
}

/// Release channel. The app v1 only uses `stable`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown channel {0:?}")]
pub struct ParseChannelError(pub String);

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Stable, Channel::Beta];

    pub const fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Beta => "beta",
        }
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Channel {
    type Err = ParseChannelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Channel::ALL
            .into_iter()
            .find(|c| c.as_str() == s)
            .ok_or_else(|| ParseChannelError(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_012_12_platform_round_trips_through_str_and_serde() {
        for p in Platform::ALL {
            assert_eq!(p.as_str().parse::<Platform>(), Ok(p));
            let json = serde_json::to_string(&p).unwrap();
            assert_eq!(json, format!("\"{}\"", p.as_str()));
            assert_eq!(serde_json::from_str::<Platform>(&json).unwrap(), p);
        }
        assert!("macos-arm64".parse::<Platform>().is_err());
        assert!("".parse::<Platform>().is_err());
    }

    #[test]
    fn ac_012_12_platform_maps_to_tauri_target_and_arch() {
        assert_eq!(
            Platform::from_tauri("darwin", "aarch64"),
            Some(Platform::MacosAarch64)
        );
        assert_eq!(
            Platform::from_tauri("windows", "x86_64"),
            Some(Platform::WindowsX86_64)
        );
        assert_eq!(Platform::from_tauri("linux", "aarch64"), None);
        for p in Platform::ALL {
            assert_eq!(Platform::from_tauri(p.tauri_target(), p.arch()), Some(p));
        }
    }

    #[test]
    fn ac_012_12_channel_defaults_to_stable() {
        assert_eq!(Channel::default(), Channel::Stable);
        assert_eq!("beta".parse::<Channel>(), Ok(Channel::Beta));
        assert!("nightly".parse::<Channel>().is_err());
        assert_eq!(serde_json::to_string(&Channel::Beta).unwrap(), "\"beta\"");
    }
}
