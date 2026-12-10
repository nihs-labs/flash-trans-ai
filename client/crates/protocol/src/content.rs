//! Content channel manifest (SPEC-015): the signed description of the latest
//! data pack and the deltas that lead to it.
//!
//! The envelope is the same as the model catalog's ([`SignedCatalog`]): the
//! signature covers the exact payload bytes, so no JSON canonicalisation is
//! needed. The content signing key is **not** the catalog or update key
//! (AC-015-10): the app trusts it through its own list of keys.

use serde::{Deserialize, Serialize};

use crate::catalog::{
    CatalogSigner, SignatureError, SignedCatalog, TrustedKey, host_matches, https_host,
    valid_segment, valid_sha256, verify_signed,
};

/// Largest manifest envelope the app accepts.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Deltas listed per manifest (the publisher emits 1–3).
pub const MAX_DELTAS: usize = 8;
/// A delta bigger than this share of the full pack is not worth it (AC-015-09/16).
pub const MAX_DELTA_PERCENT: u64 = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentFile {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentDelta {
    /// Version of the local pack this delta applies to (target = `latest`).
    pub from: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentManifest {
    pub channel: String,
    pub latest: String,
    /// `sha256:<hex>` over the data tables of the finished pack.
    pub content_hash: String,
    /// `sha256:<hex>` over the pack files a delta does not touch (`unidic/`, `LICENSES/`).
    pub aux_hash: String,
    pub full: ContentFile,
    #[serde(default)]
    pub deltas: Vec<ContentDelta>,
    pub min_app_version: String,
    pub published_at: String,
}

/// `sha256:` + 64 lowercase hex digits.
pub fn valid_hash(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(valid_sha256)
}

/// Structure and URL rules. `hosts` is the allow-list of file hosts;
/// `loopback_http` additionally accepts `http://127.0.0.1` / `localhost`
/// (tests and local development only).
pub fn validate_manifest(
    m: &ContentManifest,
    hosts: &[String],
    loopback_http: bool,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let url_ok = |url: &str| -> bool {
        if let Some(h) = https_host(url) {
            return host_matches(&h, hosts);
        }
        if loopback_http && let Ok(u) = url::Url::parse(url) {
            return u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "localhost"))
                && u.username().is_empty();
        }
        false
    };
    if !valid_segment(&m.channel) {
        errors.push(format!("invalid channel {:?}", m.channel));
    }
    if m.latest.is_empty() || m.latest.len() > 64 || !valid_segment(&m.latest) {
        errors.push(format!("invalid latest {:?}", m.latest));
    }
    if !valid_hash(&m.content_hash) {
        errors.push("invalid content_hash".into());
    }
    if !valid_hash(&m.aux_hash) {
        errors.push("invalid aux_hash".into());
    }
    if semver::Version::parse(&m.min_app_version).is_err() {
        errors.push(format!("invalid min_app_version {:?}", m.min_app_version));
    }
    if m.full.size == 0 || !valid_sha256(&m.full.sha256) || !url_ok(&m.full.url) {
        errors.push("invalid full (size, sha256 or url not allowed)".into());
    }
    if m.deltas.len() > MAX_DELTAS {
        errors.push(format!("more than {MAX_DELTAS} deltas"));
    }
    for d in &m.deltas {
        if !valid_segment(&d.from) || d.from == m.latest {
            errors.push(format!("invalid delta.from {:?}", d.from));
        }
        if d.size == 0 || !valid_sha256(&d.sha256) || !url_ok(&d.url) {
            errors.push(format!(
                "invalid delta from {} (size, sha256 or url not allowed)",
                d.from
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// The delta the app should use for a local pack at `local`, if any: one that
/// starts at that version and is at most [`MAX_DELTA_PERCENT`] of the full pack.
pub fn pick_delta<'a>(m: &'a ContentManifest, local: &str) -> Option<&'a ContentDelta> {
    m.deltas
        .iter()
        .find(|d| d.from == local && d.size.saturating_mul(100) <= m.full.size * MAX_DELTA_PERCENT)
}

/// Signs the manifest (publisher side).
pub fn sign_manifest(signer: &CatalogSigner, m: &ContentManifest) -> SignedCatalog {
    signer.sign(&serde_json::to_vec(m).expect("manifest serializes"))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest too large")]
    TooLarge,
    #[error("bad envelope: {0}")]
    Envelope(String),
    #[error("signature: {0}")]
    Signature(#[from] SignatureError),
    #[error("bad manifest: {0}")]
    Json(String),
}

/// Envelope bytes → verified manifest. Checks size and signature, then
/// parses; the caller still runs [`validate_manifest`] and the channel check.
pub fn verify_manifest(
    bytes: &[u8],
    keys: &[TrustedKey],
) -> Result<ContentManifest, ManifestError> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestError::TooLarge);
    }
    let env: SignedCatalog =
        serde_json::from_slice(bytes).map_err(|e| ManifestError::Envelope(e.to_string()))?;
    let payload = verify_signed(&env, keys)?;
    serde_json::from_slice(&payload).map_err(|e| ManifestError::Json(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ContentManifest {
        ContentManifest {
            channel: "dictionary".into(),
            latest: "2026.12.0".into(),
            content_hash: format!("sha256:{}", "a".repeat(64)),
            aux_hash: format!("sha256:{}", "b".repeat(64)),
            full: ContentFile {
                url: "https://cdn.example.com/full.tar.zst".into(),
                size: 1000,
                sha256: "c".repeat(64),
            },
            deltas: vec![ContentDelta {
                from: "2026.11.0".into(),
                url: "https://cdn.example.com/d.zst".into(),
                size: 100,
                sha256: "d".repeat(64),
            }],
            min_app_version: "0.1.0".into(),
            published_at: "2026-12-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn ac_015_10_manifest_round_trips_and_validates() {
        let hosts = vec!["example.com".to_string()];
        let m = sample();
        validate_manifest(&m, &hosts, false).unwrap();
        let signer = CatalogSigner::from_seed("k1", &[7; 32]);
        let env = serde_json::to_vec(&sign_manifest(&signer, &m)).unwrap();
        assert_eq!(verify_manifest(&env, &[signer.trusted_key()]).unwrap(), m);
        let other = CatalogSigner::from_seed("k1", &[8; 32]).trusted_key();
        assert!(verify_manifest(&env, &[other]).is_err());
    }

    #[test]
    fn ac_015_14_manifest_rejects_foreign_host_and_bad_fields() {
        let hosts = vec!["example.com".to_string()];
        let mut m = sample();
        m.full.url = "https://evil.test/x".into();
        m.content_hash = "xxh3:1".into();
        let e = validate_manifest(&m, &hosts, false).unwrap_err();
        assert_eq!(e.len(), 2, "{e:?}");
    }

    #[test]
    fn ac_015_16_pick_delta_needs_matching_from_and_small_size() {
        let mut m = sample();
        assert!(pick_delta(&m, "2026.11.0").is_some());
        assert!(pick_delta(&m, "2026.10.0").is_none());
        m.deltas[0].size = 501;
        assert!(pick_delta(&m, "2026.11.0").is_none());
    }
}
