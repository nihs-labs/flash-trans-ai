use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::version::{Version, compare};

/// Default for [`VersionPolicy::check_interval_hours`].
pub const DEFAULT_CHECK_INTERVAL_HOURS: u32 = 6;

/// Languages tried, in order, when a single text must be picked.
pub const PREFERRED_LANGS: [&str; 2] = ["vi", "en"];

/// Plain text (no HTML/markdown) keyed by language code: `{"vi": "…", "en": "…"}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LocalizedText(pub BTreeMap<String, String>);

impl LocalizedText {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder-style insert.
    pub fn with(mut self, lang: &str, text: &str) -> Self {
        self.0.insert(lang.to_owned(), text.to_owned());
        self
    }

    pub fn get(&self, lang: &str) -> Option<&str> {
        self.0.get(lang).map(String::as_str)
    }

    /// First non-blank text in [`PREFERRED_LANGS`] order (`vi`, then `en`).
    pub fn preferred(&self) -> Option<&str> {
        PREFERRED_LANGS
            .iter()
            .filter_map(|lang| self.get(lang))
            .find(|t| !t.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Version policy of one channel, as served by `GET /v1/app/version-policy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionPolicy {
    /// Clients below this version must update.
    pub min_supported: Version,
    /// Newest published version; `None` when nothing is published.
    pub latest: Option<Version>,
    #[serde(default)]
    pub message: LocalizedText,
    #[serde(default)]
    pub release_notes: LocalizedText,
    #[serde(default = "default_check_interval")]
    pub check_interval_hours: u32,
}

fn default_check_interval() -> u32 {
    DEFAULT_CHECK_INTERVAL_HOURS
}

impl Default for VersionPolicy {
    /// The "nothing configured" policy: blocks nobody, offers nothing.
    fn default() -> Self {
        Self {
            min_supported: Version::zero(),
            latest: None,
            message: LocalizedText::new(),
            release_notes: LocalizedText::new(),
            check_interval_hours: DEFAULT_CHECK_INTERVAL_HOURS,
        }
    }
}

/// What the app should do given its version and the channel policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    /// `current < min_supported`: the app must update before continuing.
    Required,
    /// `current < latest`: a newer version exists, updating is optional.
    Available,
    UpToDate,
}

/// Decides the update status of `current` under `policy` (semver precedence).
pub fn status(current: &Version, policy: &VersionPolicy) -> UpdateStatus {
    if compare(current, &policy.min_supported).is_lt() {
        return UpdateStatus::Required;
    }
    match &policy.latest {
        Some(latest) if compare(current, latest).is_lt() => UpdateStatus::Available,
        _ => UpdateStatus::UpToDate,
    }
}

/// Tauri updater "dynamic server" response (`200` body of `/v1/app/update/...`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: Version,
    pub notes: String,
    /// RFC 3339 timestamp.
    pub pub_date: String,
    pub url: String,
    /// Content of the `.sig` file produced by `tauri signer`.
    pub signature: String,
}

/// Error body of the API: `{"code": "invalid_platform", "message": "…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn policy(min: &str, latest: Option<&str>) -> VersionPolicy {
        VersionPolicy {
            min_supported: v(min),
            latest: latest.map(v),
            ..VersionPolicy::default()
        }
    }

    #[test]
    fn ac_012_12_status_required_available_up_to_date() {
        let p = policy("0.2.0", Some("0.3.1"));
        assert_eq!(status(&v("0.1.9"), &p), UpdateStatus::Required);
        assert_eq!(status(&v("0.2.0-rc.1"), &p), UpdateStatus::Required);
        assert_eq!(status(&v("0.2.0"), &p), UpdateStatus::Available);
        assert_eq!(status(&v("0.3.1-beta.1"), &p), UpdateStatus::Available);
        assert_eq!(status(&v("0.3.1"), &p), UpdateStatus::UpToDate);
        assert_eq!(status(&v("0.4.0"), &p), UpdateStatus::UpToDate);
    }

    #[test]
    fn ac_012_12_default_policy_blocks_nobody() {
        let p = VersionPolicy::default();
        assert_eq!(p.min_supported, Version::zero());
        assert_eq!(p.latest, None);
        assert_eq!(status(&v("0.0.0"), &p), UpdateStatus::UpToDate);
        assert_eq!(status(&v("0.0.1-alpha"), &p), UpdateStatus::UpToDate);
    }

    #[test]
    fn ac_012_12_version_policy_json_shape() {
        let json = r#"{
            "min_supported": "0.2.0",
            "latest": "0.3.1",
            "message": { "vi": "Từ bản 0.2.0…", "en": "From 0.2.0…" },
            "release_notes": { "vi": "Đọc chữ dọc tốt hơn" },
            "check_interval_hours": 6
        }"#;
        let p: VersionPolicy = serde_json::from_str(json).unwrap();
        assert_eq!(p.min_supported, v("0.2.0"));
        assert_eq!(p.latest, Some(v("0.3.1")));
        assert_eq!(p.message.get("en"), Some("From 0.2.0…"));
        assert_eq!(p.check_interval_hours, 6);

        let out = serde_json::to_value(VersionPolicy::default()).unwrap();
        assert_eq!(out["min_supported"], "0.0.0");
        assert!(out["latest"].is_null());
        assert_eq!(out["check_interval_hours"], 6);
    }

    #[test]
    fn ac_012_12_localized_text_prefers_vi_then_en() {
        let both = LocalizedText::new()
            .with("en", "Hello")
            .with("vi", "Xin chào");
        assert_eq!(both.preferred(), Some("Xin chào"));
        let en_only = LocalizedText::new().with("en", "Hello").with("vi", "  ");
        assert_eq!(en_only.preferred(), Some("Hello"));
        assert_eq!(
            LocalizedText::new().with("ja", "こんにちは").preferred(),
            None
        );
    }
}
