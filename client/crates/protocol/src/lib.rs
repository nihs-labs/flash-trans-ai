//! Wire types and version logic of the signed catalogs, version policy and release notes
//! the FlashTransAI app reads from GitHub Releases (SPEC-012, ADR-004).
//!
//! This crate must stay free of server/runtime dependencies (no tokio, axum,
//! sqlx): the desktop app depends on it too (SPEC-013).

mod catalog;
mod content;
mod platform;
mod policy;
mod release;
mod version;

pub use catalog::{
    CATALOG_SCHEMA, CatalogFile, CatalogModel, CatalogSigner, HardwarePolicy, KNOWN_ARCHS,
    KNOWN_CPU_FEATURES, KeyError as CatalogKeyError, MAX_NAME_LEN, MAX_SIGNED_CATALOG_BYTES,
    MAX_URLS_PER_FILE, ModelCatalog, ModelStatus, PROMPT_FAMILIES, SignatureError, SignedCatalog,
    Tier, TrustedKey, check_replaced_by, host_matches, https_host, parse_trusted_keys, valid_id,
    valid_rel_path, valid_segment, valid_sha256, validate_catalog, validate_catalog_with,
    validate_model, validate_model_fields, validate_model_with, verify_signed,
};
pub use content::{
    ContentDelta, ContentFile, ContentManifest, MAX_DELTA_PERCENT, MAX_DELTAS, MAX_MANIFEST_BYTES,
    ManifestError, pick_delta, sign_manifest, valid_hash, validate_manifest, verify_manifest,
};
pub use platform::{Channel, ParseChannelError, ParsePlatformError, Platform};
pub use policy::{
    DEFAULT_CHECK_INTERVAL_HOURS, ErrorBody, LocalizedText, PREFERRED_LANGS, UpdateManifest,
    UpdateStatus, VersionPolicy, status,
};
pub use release::{ReleaseItem, ReleaseItemKind, ReleaseNote, ReleasesResponse};
pub use version::{Version, VersionError, compare, compare_str};
