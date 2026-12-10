//! `network.proxy` of the settings file (SPEC-027 §6.8.3, AC-027-53, AC-027-58).
//! The proxy password is never stored here (AC-027-57).

use serde::{Deserialize, Deserializer, Serialize};

use crate::net::proxy::{DEFAULT_BYPASS, ProxyKind};

/// `"system"` (default) | `"none"` | `"manual"`. Anything else read from the
/// file becomes `"system"` and is logged (AC-027-53).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyModeSetting {
    #[default]
    System,
    None,
    Manual,
}

impl<'de> Deserialize<'de> for ProxyModeSetting {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(match v.as_str() {
            Some("system") => Self::System,
            Some("none") => Self::None,
            Some("manual") => Self::Manual,
            _ => {
                tracing::warn!("network.proxy.mode is invalid, using \"system\"");
                Self::System
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProxySettings {
    pub mode: ProxyModeSetting,
    pub kind: ProxyKind,
    pub host: String,
    /// 0 = not set.
    pub port: u32,
    pub username: String,
    pub bypass: String,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            mode: ProxyModeSetting::System,
            kind: ProxyKind::Http,
            host: String::new(),
            port: 0,
            username: String::new(),
            bypass: DEFAULT_BYPASS.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkSettings {
    pub proxy: ProxySettings,
}

/// A rejected field: `field` is `host` / `port` / `username`, `code` is
/// `invalid_host` / `invalid_port` / `invalid_username` (AC-027-58).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProxyFieldError {
    pub field: &'static str,
    pub code: &'static str,
}

fn host_ok(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return inner.parse::<std::net::Ipv6Addr>().is_ok();
    }
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
        && !host.starts_with('.')
        && !host.ends_with('.')
}

impl ProxySettings {
    /// Fields of a manual proxy must be sound; the other modes keep whatever
    /// was typed without checking it.
    pub fn validate(&self) -> Result<(), ProxyFieldError> {
        if self.mode != ProxyModeSetting::Manual {
            return Ok(());
        }
        if !host_ok(self.host.trim()) || self.host != self.host.trim() {
            return Err(ProxyFieldError {
                field: "host",
                code: "invalid_host",
            });
        }
        if self.port == 0 || self.port > 65535 {
            return Err(ProxyFieldError {
                field: "port",
                code: "invalid_port",
            });
        }
        if self.username.chars().count() > 256 {
            return Err(ProxyFieldError {
                field: "username",
                code: "invalid_username",
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manual(host: &str, port: u32, user: &str) -> ProxySettings {
        ProxySettings {
            mode: ProxyModeSetting::Manual,
            host: host.into(),
            port,
            username: user.into(),
            ..ProxySettings::default()
        }
    }

    #[test]
    fn ac_027_53_default_and_unknown_modes_are_system() {
        assert_eq!(
            NetworkSettings::default().proxy.mode,
            ProxyModeSetting::System
        );
        let n: NetworkSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(n.proxy.mode, ProxyModeSetting::System);
        for bad in ["\"auto\"", "\"\"", "5", "null", "{}"] {
            let n: NetworkSettings =
                serde_json::from_str(&format!("{{\"proxy\":{{\"mode\":{bad}}}}}")).unwrap();
            assert_eq!(n.proxy.mode, ProxyModeSetting::System, "{bad}");
        }
        for (s, m) in [
            ("system", ProxyModeSetting::System),
            ("none", ProxyModeSetting::None),
            ("manual", ProxyModeSetting::Manual),
        ] {
            let n: NetworkSettings =
                serde_json::from_str(&format!("{{\"proxy\":{{\"mode\":\"{s}\"}}}}")).unwrap();
            assert_eq!(n.proxy.mode, m);
        }
    }

    #[test]
    fn ac_027_58_bad_manual_fields_are_named() {
        let code = |p: ProxySettings| p.validate().unwrap_err().code;
        assert_eq!(code(manual("", 8080, "")), "invalid_host");
        assert_eq!(code(manual("http://proxy.corp", 8080, "")), "invalid_host");
        assert_eq!(code(manual("proxy.corp/x", 8080, "")), "invalid_host");
        assert_eq!(code(manual("proxy corp", 8080, "")), "invalid_host");
        assert_eq!(code(manual("proxy.corp", 0, "")), "invalid_port");
        assert_eq!(code(manual("proxy.corp", 65536, "")), "invalid_port");
        assert_eq!(
            code(manual("proxy.corp", 8080, &"u".repeat(257))),
            "invalid_username"
        );
        let e = manual("", 8080, "").validate().unwrap_err();
        assert_eq!(e.field, "host");
    }

    #[test]
    fn ac_027_58_good_manual_fields_are_accepted() {
        for h in ["proxy.corp.local", "10.0.0.5", "[fd00::1]"] {
            assert!(manual(h, 8080, "u").validate().is_ok(), "{h}");
        }
        for p in [1, 65535] {
            assert!(manual("proxy.corp", p, "").validate().is_ok());
        }
        assert!(
            manual("proxy.corp", 8080, &"u".repeat(256))
                .validate()
                .is_ok()
        );
        // Other modes do not check the (possibly empty) manual fields.
        assert!(ProxySettings::default().validate().is_ok());
    }
}
