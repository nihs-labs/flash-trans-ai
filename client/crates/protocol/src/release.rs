use serde::{Deserialize, Serialize};

use crate::platform::Channel;
use crate::policy::LocalizedText;
use crate::version::Version;

/// Kind of a release-note item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseItemKind {
    /// "Mới"
    New,
    /// "Cải thiện"
    Improved,
    /// "Sửa lỗi"
    Fixed,
}

impl ReleaseItemKind {
    pub const ALL: [ReleaseItemKind; 3] = [
        ReleaseItemKind::New,
        ReleaseItemKind::Improved,
        ReleaseItemKind::Fixed,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ReleaseItemKind::New => "new",
            ReleaseItemKind::Improved => "improved",
            ReleaseItemKind::Fixed => "fixed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseItem {
    #[serde(rename = "type")]
    pub kind: ReleaseItemKind,
    pub text: LocalizedText,
}

/// Release notes of one version (plain text only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseNote {
    pub version: Version,
    #[serde(default)]
    pub channel: Channel,
    /// Release date, `YYYY-MM-DD`.
    pub date: String,
    pub summary: LocalizedText,
    #[serde(default)]
    pub items: Vec<ReleaseItem>,
}

/// Body of `GET /v1/app/releases`, newest version first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasesResponse {
    pub releases: Vec<ReleaseNote>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_012_12_release_note_json_shape() {
        let json = r#"{ "releases": [ {
            "version": "0.3.1",
            "channel": "stable",
            "date": "2026-11-18",
            "summary": { "vi": "Đọc chữ dọc tiếng Nhật tốt hơn.", "en": "Better vertical Japanese." },
            "items": [
                { "type": "new", "text": { "vi": "Nhận diện chữ dọc" } },
                { "type": "improved", "text": { "vi": "Dịch nhanh hơn" } },
                { "type": "fixed", "text": { "en": "Overlay offset" } }
            ]
        } ] }"#;
        let r: ReleasesResponse = serde_json::from_str(json).unwrap();
        let note = &r.releases[0];
        assert_eq!(note.version, Version::new(0, 3, 1));
        assert_eq!(note.channel, Channel::Stable);
        assert_eq!(note.items.len(), 3);
        assert_eq!(note.items[0].kind, ReleaseItemKind::New);
        assert_eq!(note.items[2].kind, ReleaseItemKind::Fixed);

        let out = serde_json::to_value(note).unwrap();
        assert_eq!(out["items"][1]["type"], "improved");
        assert_eq!(out["version"], "0.3.1");
    }
}
