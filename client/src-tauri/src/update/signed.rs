//! Signed version policy and static release notes from the `manifests` release
//! (SPEC-056 §4.4, ADR-023 §3).
//!
//! `version-policy.signed.json` is an Ed25519 envelope (the catalog key signs it)
//! whose payload carries `kind: "version-policy"`. A policy is accepted only when
//! the signature, `kind`, `schema` and fields check out and its `policy_version`
//! is newer than the one already stored (no roll-back).

use std::collections::BTreeMap;

use flashtrans_protocol::{
    LocalizedText, ReleaseItem, ReleaseItemKind, ReleaseNote, SignedCatalog, TrustedKey, Version,
    VersionPolicy, compare, verify_signed,
};
use serde::Deserialize;

/// A policy bigger than this is dropped (AC-056-23).
pub const MAX_POLICY_BYTES: usize = 64 * 1024;
/// `releases.json` bigger than this is dropped (AC-056-30).
pub const MAX_RELEASES_BYTES: usize = 256 * 1024;
pub const POLICY_KIND: &str = "version-policy";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Reject {
    #[error("too large")]
    TooLarge,
    #[error("bad envelope")]
    BadEnvelope,
    #[error("signature: {0}")]
    Signature(String),
    #[error("wrong kind")]
    WrongKind,
    #[error("unsupported schema")]
    Schema,
    #[error("invalid field: {0}")]
    Invalid(&'static str),
    #[error("roll-back: policy_version {got} is not newer than {have}")]
    Rollback { have: u64, got: u64 },
}

#[derive(Debug, Deserialize)]
struct Payload {
    policy_version: u64,
    issued_at: String,
    latest: Version,
    min_supported: Version,
    #[serde(default)]
    blocked: Vec<Version>,
    check_interval_hours: u32,
    #[serde(default)]
    messages: BTreeMap<String, String>,
}

/// A policy that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub policy: VersionPolicy,
    pub policy_version: u64,
    pub blocked: Vec<Version>,
}

/// Verifies and parses `version-policy.signed.json`. `stored` = the
/// `policy_version` already in use (`None` = none yet).
pub fn parse_policy(
    bytes: &[u8],
    keys: &[TrustedKey],
    stored: Option<u64>,
) -> Result<Accepted, Reject> {
    if bytes.len() > MAX_POLICY_BYTES {
        return Err(Reject::TooLarge);
    }
    let env: SignedCatalog = serde_json::from_slice(bytes).map_err(|_| Reject::BadEnvelope)?;
    let payload = verify_signed(&env, keys).map_err(|e| Reject::Signature(e.to_string()))?;
    let value: serde_json::Value =
        serde_json::from_slice(&payload).map_err(|_| Reject::BadEnvelope)?;
    // Domain separation: only a version policy is accepted here (AC-056-72).
    if value.get("kind").and_then(|k| k.as_str()) != Some(POLICY_KIND) {
        return Err(Reject::WrongKind);
    }
    if value.get("schema").and_then(|s| s.as_u64()) != Some(1) {
        return Err(Reject::Schema);
    }
    let p: Payload = serde_json::from_value(value).map_err(|_| Reject::Invalid("fields"))?;
    if p.policy_version < 1 {
        return Err(Reject::Invalid("policy_version"));
    }
    if !(1..=24).contains(&p.check_interval_hours) {
        return Err(Reject::Invalid("check_interval_hours"));
    }
    if p.issued_at.trim().is_empty() || !p.issued_at.contains('T') {
        return Err(Reject::Invalid("issued_at"));
    }
    if compare(&p.min_supported, &p.latest).is_gt() {
        return Err(Reject::Invalid("min_supported"));
    }
    if let Some(have) = stored
        && p.policy_version <= have
    {
        return Err(Reject::Rollback {
            have,
            got: p.policy_version,
        });
    }
    Ok(Accepted {
        policy: VersionPolicy {
            min_supported: p.min_supported,
            latest: Some(p.latest),
            message: LocalizedText(p.messages),
            release_notes: LocalizedText::new(),
            check_interval_hours: p.check_interval_hours,
        },
        policy_version: p.policy_version,
        blocked: p.blocked,
    })
}

#[derive(Debug, Deserialize)]
struct ReleasesFile {
    schema: u32,
    releases: Vec<ReleaseEntry>,
}
#[derive(Debug, Deserialize)]
struct ReleaseEntry {
    version: Version,
    date: String,
    items: Vec<ItemEntry>,
}
#[derive(Debug, Deserialize)]
struct ItemEntry {
    kind: ReleaseItemKind,
    text: LocalizedText,
}

/// Parses `releases.json` (AC-056-29): `{schema:1, releases:[{version, date, items:[{kind, text}]}]}`,
/// newest first. Plain text only; the UI never renders it as markup.
pub fn parse_releases(bytes: &[u8]) -> Result<Vec<ReleaseNote>, Reject> {
    if bytes.len() > MAX_RELEASES_BYTES {
        return Err(Reject::TooLarge);
    }
    let f: ReleasesFile = serde_json::from_slice(bytes).map_err(|_| Reject::BadEnvelope)?;
    if f.schema != 1 {
        return Err(Reject::Schema);
    }
    let mut out: Vec<ReleaseNote> = f
        .releases
        .into_iter()
        .map(|r| ReleaseNote {
            version: r.version,
            channel: Default::default(),
            date: r.date,
            summary: LocalizedText::new(),
            items: r
                .items
                .into_iter()
                .map(|i| ReleaseItem {
                    kind: i.kind,
                    text: i.text,
                })
                .collect(),
        })
        .collect();
    out.sort_by(|a, b| compare(&b.version, &a.version));
    Ok(out)
}

/// The notes built into this binary from `client/releases/*.json` (build.rs); used until a
/// newer `releases.json` is stored (AC-056-29).
pub fn embedded_releases() -> Vec<ReleaseNote> {
    parse_releases(include_bytes!(concat!(env!("OUT_DIR"), "/releases.json"))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashtrans_protocol::CatalogSigner;
    use serde_json::json;

    fn envelope_text(signer: &CatalogSigner, payload: &serde_json::Value) -> String {
        let env = signer.sign(&serde_json::to_vec(payload).unwrap());
        serde_json::to_string(&env).unwrap()
    }

    fn signer(seed: u8) -> CatalogSigner {
        CatalogSigner::from_seed("rel-1", &[seed; 32])
    }
    fn payload(v: u64, min: &str, latest: &str) -> serde_json::Value {
        json!({
            "kind": "version-policy", "schema": 1, "policy_version": v,
            "issued_at": "2026-12-10T00:00:00Z", "latest": latest, "min_supported": min,
            "blocked": [], "check_interval_hours": 6,
            "messages": {"vi": "Cập nhật", "en": "Update", "ja": "更新"},
        })
    }
    fn parse(
        p: &serde_json::Value,
        s: &CatalogSigner,
        stored: Option<u64>,
    ) -> Result<Accepted, Reject> {
        parse_policy(envelope_text(s, p).as_bytes(), &[s.trusted_key()], stored)
    }

    #[test]
    fn ac_056_21_valid_signed_policy_is_accepted() {
        let s = signer(1);
        let a = parse(&payload(7, "1.0.0", "1.3.0"), &s, None).unwrap();
        assert_eq!(a.policy_version, 7);
        assert_eq!(
            a.policy.latest.as_ref().map(|v| v.to_string()).as_deref(),
            Some("1.3.0")
        );
        assert_eq!(a.policy.min_supported.to_string(), "1.0.0");
        assert_eq!(a.policy.check_interval_hours, 6);
        assert_eq!(a.policy.message.get("ja"), Some("更新"));
    }

    #[test]
    fn ac_056_22_older_policy_version_is_rejected_newer_is_accepted() {
        let s = signer(1);
        // stored policy_version 7 (min_supported 1.3.0): a replay of 6 is refused
        let e = parse(&payload(6, "1.0.0", "1.3.0"), &s, Some(7)).unwrap_err();
        assert_eq!(e, Reject::Rollback { have: 7, got: 6 });
        assert!(matches!(
            parse(&payload(7, "1.0.0", "1.3.0"), &s, Some(7)),
            Err(Reject::Rollback { .. })
        ));
        let a = parse(&payload(8, "1.0.0", "1.3.0"), &s, Some(7)).unwrap();
        assert_eq!(a.policy.min_supported.to_string(), "1.0.0");
    }

    #[test]
    fn ac_056_23_bad_signature_schema_fields_and_size_are_ignored() {
        let s = signer(1);
        let other = signer(2);
        // signature by another key under the same key id
        let forged = envelope_text(&other, &payload(1, "0.0.0", "1.0.0"));
        assert!(matches!(
            parse_policy(forged.as_bytes(), &[s.trusted_key()], None),
            Err(Reject::Signature(_))
        ));
        let mut p = payload(1, "0.0.0", "1.0.0");
        p["schema"] = json!(2);
        assert_eq!(parse(&p, &s, None).unwrap_err(), Reject::Schema);
        let mut p = payload(1, "0.0.0", "1.0.0");
        p.as_object_mut().unwrap().remove("latest");
        assert!(matches!(parse(&p, &s, None), Err(Reject::Invalid(_))));
        for h in [0, 25] {
            let mut p = payload(1, "0.0.0", "1.0.0");
            p["check_interval_hours"] = json!(h);
            assert_eq!(
                parse(&p, &s, None).unwrap_err(),
                Reject::Invalid("check_interval_hours")
            );
        }
        assert_eq!(
            parse(&payload(1, "2.0.0", "1.0.0"), &s, None).unwrap_err(),
            Reject::Invalid("min_supported")
        );
        let big = vec![b' '; MAX_POLICY_BYTES + 1];
        assert_eq!(
            parse_policy(&big, &[s.trusted_key()], None).unwrap_err(),
            Reject::TooLarge
        );
        assert_eq!(
            parse_policy(b"nope", &[s.trusted_key()], None).unwrap_err(),
            Reject::BadEnvelope
        );
    }

    #[test]
    fn ac_056_72_policy_checker_accepts_only_its_own_kind() {
        let s = signer(1);
        let mut p = payload(1, "0.0.0", "1.0.0");
        p["kind"] = json!("model-catalog");
        assert_eq!(parse(&p, &s, None).unwrap_err(), Reject::WrongKind);
        p.as_object_mut().unwrap().remove("kind");
        assert_eq!(parse(&p, &s, None).unwrap_err(), Reject::WrongKind);
    }

    #[test]
    fn ac_056_29_releases_json_is_parsed_as_plain_text_newest_first() {
        let json = json!({"schema": 1, "releases": [
            {"version": "0.2.0", "date": "2026-12-01", "items": [
                {"kind": "new", "text": {"vi": "a", "en": "<script>alert(1)</script>", "ja": "c"}}]},
            {"version": "0.3.0", "date": "2026-12-09", "items": []},
        ]});
        let got = parse_releases(json.to_string().as_bytes()).unwrap();
        assert_eq!(got[0].version.to_string(), "0.3.0");
        assert_eq!(
            got[1].items[0].text.get("en"),
            Some("<script>alert(1)</script>")
        );
    }

    #[test]
    fn ac_056_30_bad_releases_json_is_ignored() {
        assert_eq!(
            parse_releases(&vec![b' '; MAX_RELEASES_BYTES + 1]).unwrap_err(),
            Reject::TooLarge
        );
        assert!(parse_releases(b"{").is_err());
        assert!(parse_releases(br#"{"schema":1,"releases":[{"version":"1.0.0"}]}"#).is_err());
        assert_eq!(
            parse_releases(br#"{"schema":2,"releases":[]}"#).unwrap_err(),
            Reject::Schema
        );
    }

    #[test]
    fn ac_056_29_embedded_notes_are_built_from_the_releases_folder() {
        let notes = embedded_releases();
        assert!(
            !notes.is_empty(),
            "client/releases/*.json is embedded at build time"
        );
        assert!(notes.iter().all(|n| !n.items.is_empty()));
    }
}
