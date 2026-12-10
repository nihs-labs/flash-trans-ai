//! Model catalog schema 2 and its Ed25519-signed envelope (SPEC-017, ADR-005).
//!
//! The server stores and signs the catalog; the app verifies the signature over
//! the exact payload bytes before parsing them, so no JSON canonicalisation is
//! needed. Validation rules live here so app and server agree on them.

use std::collections::{BTreeMap, HashSet};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Schema of the online catalog (the built-in catalog may still be schema 1).
pub const CATALOG_SCHEMA: u32 = 2;
/// Sources per file (primary + fallbacks).
pub const MAX_URLS_PER_FILE: usize = 4;
/// Largest envelope the app accepts (NFR-017-01).
pub const MAX_SIGNED_CATALOG_BYTES: usize = 1024 * 1024;
/// Longest id / relative path (Windows path length, SPEC-006 §6.4).
pub const MAX_NAME_LEN: usize = 64;

/// Lifecycle of a catalog model (SPEC-017 §4.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelStatus {
    #[default]
    Active,
    /// Still downloadable; the UI suggests `replaced_by`.
    Deprecated,
    /// No new downloads; installed copies keep working.
    Retired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// Ordered sources: primary first, then fallbacks.
    pub urls: Vec<String>,
}

/// One model. Fields the server does not need to understand (name, kind,
/// languages, …) are kept verbatim in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogModel {
    pub id: String,
    pub version: String,
    pub license: String,
    #[serde(default)]
    pub status: ModelStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
    /// Names of license files shipped with mirrored copies (`NOTICE`, `TERMS`…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub license_files: Vec<String>,
    pub files: Vec<CatalogFile>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub schema: u32,
    /// Monotonic; assigned by the server. The app refuses to go backwards.
    pub catalog_version: u64,
    pub allowed_hosts: Vec<String>,
    /// Hosts of the project's cold mirror (subset of `allowed_hosts`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirror_hosts: Vec<String>,
    pub models: Vec<CatalogModel>,
    /// Hardware thresholds managed by the server (SPEC-026 §6.7). Optional:
    /// older catalogs have none and the app falls back to its built-in policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_policy: Option<HardwarePolicy>,
}

impl ModelCatalog {
    pub fn get(&self, id: &str) -> Option<&CatalogModel> {
        self.models.iter().find(|m| m.id == id)
    }
}

// ------------------------------------------------------------ hardware tiers

/// Machine class by RAM (SPEC-026). The five ids are fixed in code; the server
/// only moves the boundaries (`HardwarePolicy::tier_max_ram_mb`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Tiny,
    Lite,
    Standard,
    Plus,
    Max,
}

impl Tier {
    pub const ALL: [Tier; 5] = [
        Tier::Tiny,
        Tier::Lite,
        Tier::Standard,
        Tier::Plus,
        Tier::Max,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Tier::Tiny => "tiny",
            Tier::Lite => "lite",
            Tier::Standard => "standard",
            Tier::Plus => "plus",
            Tier::Max => "max",
        }
    }

    pub fn from_id(id: &str) -> Option<Tier> {
        Tier::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Tier of a machine with `total_ram_mb`. Boundaries are closed upper
    /// bounds: `tiny` ≤ 4096, `lite` ≤ 8192, … , `max` above the last one.
    pub fn for_ram_mb(total_ram_mb: u64, policy: &HardwarePolicy) -> Tier {
        let limit = |t: Tier| policy.tier_limit(t);
        if total_ram_mb <= limit(Tier::Tiny) {
            Tier::Tiny
        } else if total_ram_mb <= limit(Tier::Lite) {
            Tier::Lite
        } else if total_ram_mb <= limit(Tier::Standard) {
            Tier::Standard
        } else if total_ram_mb <= limit(Tier::Plus) {
            Tier::Plus
        } else {
            Tier::Max
        }
    }
}

/// CPU features the policy knows about (AC-026-47).
pub const KNOWN_CPU_FEATURES: [&str; 9] = [
    "sse4.2", "avx", "avx2", "fma", "f16c", "avx512f", "neon", "dotprod", "i8mm",
];
/// Architectures the policy knows about.
pub const KNOWN_ARCHS: [&str; 2] = ["x86_64", "aarch64"];
/// Values of the optional `prompt_family` of a model.
pub const PROMPT_FAMILIES: [&str; 5] = [
    "qwen3_thinking",
    "chat_system",
    "gemma",
    "translategemma",
    "hy_mt",
];

/// Thresholds that decide which models a machine may download / run
/// (SPEC-026 §6.7). Lives inside the signed catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwarePolicy {
    /// Closed upper bound in MiB of `tiny`, `lite`, `standard`, `plus`;
    /// `max` is everything above `plus`.
    pub tier_max_ram_mb: BTreeMap<String, u64>,
    /// RAM kept for the OS, the app and the WebView: a model is blocked when
    /// `total_ram < ram_required_mb + ram_headroom_mb`.
    #[serde(default = "default_ram_headroom_mb")]
    pub ram_headroom_mb: u64,
    /// "May be slow" when `ram_required_mb > slow_ram_ratio × total_ram`.
    #[serde(default = "default_slow_ram_ratio")]
    pub slow_ram_ratio: f64,
    /// Fewer physical cores than this → "may be slow".
    #[serde(default = "default_slow_min_physical_cores")]
    pub slow_min_physical_cores: u32,
    /// Per architecture: CPU features the runtime cannot start without.
    #[serde(default = "default_required_cpu_features")]
    pub required_cpu_features: BTreeMap<String, Vec<String>>,
    /// Per architecture: missing → "may be slow".
    #[serde(default = "default_slow_without_cpu_features")]
    pub slow_without_cpu_features: BTreeMap<String, Vec<String>>,
    /// Free disk needed: `remaining × disk_margin_ratio + disk_margin_mb`.
    #[serde(default = "default_disk_margin_ratio")]
    pub disk_margin_ratio: f64,
    #[serde(default = "default_disk_margin_mb")]
    pub disk_margin_mb: u64,
}

fn default_ram_headroom_mb() -> u64 {
    1024
}
fn default_slow_ram_ratio() -> f64 {
    0.6
}
fn default_slow_min_physical_cores() -> u32 {
    4
}
fn default_required_cpu_features() -> BTreeMap<String, Vec<String>> {
    BTreeMap::from([
        ("x86_64".to_string(), vec!["sse4.2".to_string()]),
        ("aarch64".to_string(), vec!["neon".to_string()]),
    ])
}
fn default_slow_without_cpu_features() -> BTreeMap<String, Vec<String>> {
    BTreeMap::from([("x86_64".to_string(), vec!["avx2".to_string()])])
}
fn default_disk_margin_ratio() -> f64 {
    1.1
}
fn default_disk_margin_mb() -> u64 {
    200
}

impl Default for HardwarePolicy {
    /// `DEFAULT_HARDWARE_POLICY` (AC-026-55): identical to the built-in catalog's.
    fn default() -> Self {
        Self {
            tier_max_ram_mb: BTreeMap::from([
                ("tiny".to_string(), 4096),
                ("lite".to_string(), 8192),
                ("standard".to_string(), 16384),
                ("plus".to_string(), 32768),
            ]),
            ram_headroom_mb: default_ram_headroom_mb(),
            slow_ram_ratio: default_slow_ram_ratio(),
            slow_min_physical_cores: default_slow_min_physical_cores(),
            required_cpu_features: default_required_cpu_features(),
            slow_without_cpu_features: default_slow_without_cpu_features(),
            disk_margin_ratio: default_disk_margin_ratio(),
            disk_margin_mb: default_disk_margin_mb(),
        }
    }
}

impl HardwarePolicy {
    /// Upper bound of `tier` (`u64::MAX` for `max`).
    pub fn tier_limit(&self, tier: Tier) -> u64 {
        match tier {
            Tier::Max => u64::MAX,
            t => self
                .tier_max_ram_mb
                .get(t.id())
                .copied()
                .unwrap_or_else(|| Self::default().tier_max_ram_mb[t.id()]),
        }
    }

    /// Every problem of the policy, naming the field (AC-026-47).
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        let mut last = 0u64;
        for t in &Tier::ALL[..4] {
            match self.tier_max_ram_mb.get(t.id()) {
                None => e.push(format!(
                    "hardware_policy.tier_max_ram_mb.{}: missing",
                    t.id()
                )),
                Some(&v) if !(1024..=1_048_576).contains(&v) => e.push(format!(
                    "hardware_policy.tier_max_ram_mb.{}: {v} is outside 1024..=1048576",
                    t.id()
                )),
                Some(&v) => {
                    if v <= last {
                        e.push(format!(
                            "hardware_policy.tier_max_ram_mb.{}: {v} must be greater than the previous tier ({last})",
                            t.id()
                        ));
                    }
                    last = v;
                }
            }
        }
        for k in self.tier_max_ram_mb.keys() {
            if !Tier::ALL[..4].iter().any(|t| t.id() == k) {
                e.push(format!("hardware_policy.tier_max_ram_mb.{k}: unknown tier"));
            }
        }
        if self.ram_headroom_mb > 16384 {
            e.push("hardware_policy.ram_headroom_mb: outside 0..=16384".into());
        }
        if !(0.1..=1.0).contains(&self.slow_ram_ratio) {
            e.push("hardware_policy.slow_ram_ratio: outside 0.1..=1.0".into());
        }
        if !(1..=128).contains(&self.slow_min_physical_cores) {
            e.push("hardware_policy.slow_min_physical_cores: outside 1..=128".into());
        }
        for (field, map) in [
            ("required_cpu_features", &self.required_cpu_features),
            ("slow_without_cpu_features", &self.slow_without_cpu_features),
        ] {
            for (arch, features) in map {
                if !KNOWN_ARCHS.contains(&arch.as_str()) {
                    e.push(format!(
                        "hardware_policy.{field}.{arch}: unknown architecture"
                    ));
                }
                for f in features {
                    if !KNOWN_CPU_FEATURES.contains(&f.as_str()) {
                        e.push(format!(
                            "hardware_policy.{field}.{arch}: unknown CPU feature {f:?}"
                        ));
                    }
                }
            }
        }
        if !(1.0..=2.0).contains(&self.disk_margin_ratio) {
            e.push("hardware_policy.disk_margin_ratio: outside 1.0..=2.0".into());
        }
        if self.disk_margin_mb > 10240 {
            e.push("hardware_policy.disk_margin_mb: outside 0..=10240".into());
        }
        e
    }
}

/// Rules for the optional SPEC-026 fields of one model (`tiers`,
/// `recommended_tiers`, `evaluated`, `prompt_family`, `min_app_version`,
/// `min_physical_cores`, `required_cpu_features`). `fields` is the model's JSON
/// object (or its `extra`); `kind` is read from it.
pub fn validate_model_fields(
    fields: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    use serde_json::Value;
    let tier_list = |name: &str| -> Result<Option<Vec<Tier>>, String> {
        match fields.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .and_then(Tier::from_id)
                        .ok_or_else(|| format!("{name}: unknown tier {v}"))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some),
            Some(_) => Err(format!("{name}: must be an array")),
        }
    };
    let tiers = tier_list("tiers")?;
    let recommended = tier_list("recommended_tiers")?;
    if let Some(rec) = &recommended {
        let all = tiers.as_deref().unwrap_or(&[]);
        if let Some(t) = rec.iter().find(|t| !all.contains(t)) {
            return Err(format!("recommended_tiers: {} is not in tiers", t.id()));
        }
    }
    let evaluated = match fields.get("evaluated") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("evaluated: must be a boolean".into()),
    };
    let is_translate = fields.get("kind").and_then(Value::as_str) == Some("translate");
    if is_translate && recommended.as_ref().is_some_and(|r| !r.is_empty()) && !evaluated {
        return Err("recommended_tiers needs evaluated: true".into());
    }
    validate_explain_fields(fields, tiers.as_deref(), evaluated, is_translate)?;
    match fields.get("prompt_family") {
        None | Some(Value::Null) => {}
        Some(Value::String(f)) if PROMPT_FAMILIES.contains(&f.as_str()) => {}
        Some(v) => return Err(format!("prompt_family: unknown family {v}")),
    }
    match fields.get("min_app_version") {
        None | Some(Value::Null) => {}
        Some(Value::String(v)) if semver::Version::parse(v).is_ok() => {}
        Some(v) => return Err(format!("min_app_version: not a semver version: {v}")),
    }
    match fields.get("min_physical_cores") {
        None | Some(Value::Null) => {}
        Some(v) if v.as_u64().is_some_and(|n| (1..=128).contains(&n)) => {}
        Some(v) => return Err(format!("min_physical_cores: outside 1..=128: {v}")),
    }
    match fields.get("required_cpu_features") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for v in items {
                if !v.as_str().is_some_and(|f| KNOWN_CPU_FEATURES.contains(&f)) {
                    return Err(format!("required_cpu_features: unknown feature {v}"));
                }
            }
        }
        Some(_) => return Err("required_cpu_features: must be an array".into()),
    }
    Ok(())
}

/// Values of `capabilities` of a `translate` model (SPEC-045).
pub const CAPABILITIES: [&str; 2] = ["translate", "explain"];

/// `capabilities` and `explain_recommended_tiers` rules (SPEC-045 AC-045-01/04).
fn validate_explain_fields(
    fields: &serde_json::Map<String, serde_json::Value>,
    tiers: Option<&[Tier]>,
    evaluated: bool,
    is_translate: bool,
) -> Result<(), String> {
    use serde_json::Value;
    let caps = match fields.get("capabilities") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            if !is_translate {
                return Err("capabilities: only applies to kind translate".into());
            }
            if items.is_empty() {
                return Err("capabilities: empty".into());
            }
            let mut seen: Vec<&str> = Vec::new();
            for v in items {
                match v.as_str() {
                    Some(c) if CAPABILITIES.contains(&c) => {
                        if seen.contains(&c) {
                            return Err(format!("capabilities: duplicate {c}"));
                        }
                        seen.push(c);
                    }
                    _ => return Err(format!("capabilities: unknown value {v}")),
                }
            }
            if !seen.contains(&"translate") {
                return Err("capabilities: missing translate".into());
            }
            Some(seen)
        }
        Some(_) => return Err("capabilities: must be an array".into()),
    };
    match fields.get("explain_recommended_tiers") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            let all = tiers.unwrap_or(&[]);
            for v in items {
                let t = v
                    .as_str()
                    .and_then(Tier::from_id)
                    .ok_or_else(|| format!("explain_recommended_tiers: unknown tier {v}"))?;
                if !all.contains(&t) {
                    return Err(format!(
                        "explain_recommended_tiers: {} is not in tiers",
                        t.id()
                    ));
                }
            }
            if !items.is_empty() {
                // Missing `capabilities` means "inferred by the app"; the
                // inferred value is checked by the app, not here.
                if caps.as_ref().is_some_and(|c| !c.contains(&"explain")) {
                    return Err("explain_recommended_tiers needs capabilities explain".into());
                }
                if !evaluated {
                    return Err("explain_recommended_tiers needs evaluated: true".into());
                }
            }
        }
        Some(_) => return Err("explain_recommended_tiers: must be an array".into()),
    }
    Ok(())
}

// ---------------------------------------------------------------- validation

/// Names the app's model store writes itself; catalog ids / files must not collide.
const RESERVED_NAMES: [&str; 3] = ["active.json", "manifest.json", "entry.json"];
const RESERVED_SUFFIXES: [&str; 2] = [".part", ".tmp"];

/// A single path segment that is valid on Windows, macOS and Linux.
pub fn valid_segment(seg: &str) -> bool {
    const WINDOWS_DEVICES: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let lower = seg.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default();
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && !seg.ends_with(['.', ' '])
        && !seg
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !WINDOWS_DEVICES.contains(&stem)
        && !RESERVED_NAMES.contains(&lower.as_str())
        && !RESERVED_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// `[a-z0-9.-]+`, usable as a directory name.
pub fn valid_id(id: &str) -> bool {
    id.len() <= MAX_NAME_LEN
        && !id.starts_with('.')
        && valid_segment(id)
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

/// Relative, `/`-separated, no traversal, portable segment names.
pub fn valid_rel_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_NAME_LEN
        && !path.starts_with('/')
        && path.split('/').all(valid_segment)
}

/// 64 lowercase hex digits.
pub fn valid_sha256(s: &str) -> bool {
    s.len() == 64
        && s.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Lowercase host of an `https` URL without credentials, if it has one.
pub fn https_host(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    u.host_str().map(str::to_ascii_lowercase)
}

/// Host of a plain-HTTP loopback URL (`127.0.0.1` / `localhost`).
fn loopback_host(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    (u.scheme() == "http" && matches!(host.as_str(), "127.0.0.1" | "localhost")).then_some(host)
}

/// `host` equals one of `hosts` or is a subdomain of it.
pub fn host_matches(host: &str, hosts: &[String]) -> bool {
    let host = host.to_ascii_lowercase();
    hosts.iter().any(|h| {
        let h = h.to_ascii_lowercase();
        host == h || host.ends_with(&format!(".{h}"))
    })
}

/// Rules for one model on its own (AC-017-02). `allowed_hosts` is the catalog's.
pub fn validate_model(m: &CatalogModel, allowed_hosts: &[String]) -> Result<(), String> {
    validate_model_with(m, allowed_hosts, false)
}

/// [`validate_model`] that also accepts `http://127.0.0.1` / `localhost`
/// URLs when `loopback_http` is set (tests with a local server only).
pub fn validate_model_with(
    m: &CatalogModel,
    allowed_hosts: &[String],
    loopback_http: bool,
) -> Result<(), String> {
    if !valid_id(&m.id) {
        return Err("invalid id".into());
    }
    if m.files.is_empty() {
        return Err("no files".into());
    }
    if m.replaced_by.as_deref() == Some(m.id.as_str()) {
        return Err("replaced_by points to itself".into());
    }
    validate_model_fields(&m.extra)?;
    let mut paths = HashSet::new();
    for f in &m.files {
        if !valid_rel_path(&f.path) {
            return Err(format!("invalid file path {:?}", f.path));
        }
        // Case-insensitive: macOS and Windows file systems usually are.
        if !paths.insert(f.path.to_ascii_lowercase()) {
            return Err(format!("duplicate file path {:?}", f.path));
        }
        if !valid_sha256(&f.sha256) {
            return Err(format!("invalid sha256 for {:?}", f.path));
        }
        if f.size == 0 {
            return Err(format!("zero size for {:?}", f.path));
        }
        if f.urls.is_empty() || f.urls.len() > MAX_URLS_PER_FILE {
            return Err(format!(
                "{:?} needs 1..={MAX_URLS_PER_FILE} urls, has {}",
                f.path,
                f.urls.len()
            ));
        }
        let mut seen = HashSet::new();
        for url in &f.urls {
            if !seen.insert(url.as_str()) {
                return Err(format!("duplicate url {url}"));
            }
            match https_host(url).or_else(|| loopback_http.then(|| loopback_host(url)).flatten()) {
                Some(host) if host_matches(&host, allowed_hosts) => {}
                Some(host) => return Err(format!("host not allowed: {host} ({url})")),
                None => return Err(format!("not an https url: {url}")),
            }
        }
    }
    Ok(())
}

/// Whole-catalog validation used by the server: every problem is reported.
pub fn validate_catalog(c: &ModelCatalog) -> Result<(), Vec<String>> {
    validate_catalog_with(c, false)
}

/// [`validate_catalog`] with loopback HTTP allowed (tests only).
pub fn validate_catalog_with(c: &ModelCatalog, loopback_http: bool) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    if c.schema != CATALOG_SCHEMA {
        errors.push(format!("unsupported schema {}", c.schema));
    }
    if c.catalog_version == 0 {
        errors.push("catalog_version must be > 0".into());
    }
    if c.allowed_hosts.is_empty() {
        errors.push("allowed_hosts is empty".into());
    }
    for h in &c.mirror_hosts {
        if !host_matches(h, &c.allowed_hosts) {
            errors.push(format!("mirror host {h} is not in allowed_hosts"));
        }
    }
    let mut ids = HashSet::new();
    for m in &c.models {
        if !ids.insert(m.id.as_str()) {
            errors.push(format!("model {:?}: duplicate id", m.id));
        }
        if let Err(e) = validate_model_with(m, &c.allowed_hosts, loopback_http) {
            errors.push(format!("model {:?}: {e}", m.id));
        }
        if let Err(e) = check_replaced_by(m, c) {
            errors.push(format!("model {:?}: {e}", m.id));
        }
    }
    if let Some(policy) = &c.hardware_policy {
        errors.extend(policy.validate());
    }
    errors.extend(check_tier_recommendations(c));
    errors.extend(check_explain_tier_recommendations(c));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// At most one active translate model may recommend a given tier (AC-026-06).
fn check_tier_recommendations(c: &ModelCatalog) -> Vec<String> {
    let mut owner: BTreeMap<&'static str, &str> = BTreeMap::new();
    let mut errors = Vec::new();
    for m in &c.models {
        let translate = m.extra.get("kind").and_then(|k| k.as_str()) == Some("translate");
        if !translate || m.status != ModelStatus::Active {
            continue;
        }
        let Some(rec) = m.extra.get("recommended_tiers").and_then(|v| v.as_array()) else {
            continue;
        };
        for tier in rec
            .iter()
            .filter_map(|v| v.as_str().and_then(Tier::from_id))
        {
            if let Some(first) = owner.insert(tier.id(), &m.id) {
                errors.push(format!(
                    "tier {}: models {first:?} and {:?} are both recommended",
                    tier.id(),
                    m.id
                ));
            }
        }
    }
    errors
}

/// At most one active translate model may recommend a given tier for
/// explaining (AC-045-04).
fn check_explain_tier_recommendations(c: &ModelCatalog) -> Vec<String> {
    let mut owner: BTreeMap<&'static str, &str> = BTreeMap::new();
    let mut errors = Vec::new();
    for m in &c.models {
        let translate = m.extra.get("kind").and_then(|k| k.as_str()) == Some("translate");
        if !translate || m.status != ModelStatus::Active {
            continue;
        }
        let Some(rec) = m
            .extra
            .get("explain_recommended_tiers")
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        for tier in rec
            .iter()
            .filter_map(|v| v.as_str().and_then(Tier::from_id))
        {
            if let Some(first) = owner.insert(tier.id(), &m.id) {
                errors.push(format!(
                    "tier {}: models {first:?} and {:?} are both recommended to explain",
                    tier.id(),
                    m.id
                ));
            }
        }
    }
    errors
}

/// `replaced_by` must name another model of the catalog that is not retired.
pub fn check_replaced_by(m: &CatalogModel, c: &ModelCatalog) -> Result<(), String> {
    let Some(target) = m.replaced_by.as_deref() else {
        return Ok(());
    };
    if target == m.id {
        return Err("replaced_by points to itself".into());
    }
    match c.get(target) {
        None => Err(format!("replaced_by {target:?} does not exist")),
        Some(t) if t.status == ModelStatus::Retired => {
            Err(format!("replaced_by {target:?} is retired"))
        }
        Some(_) => Ok(()),
    }
}

// ----------------------------------------------------------------- signature

/// What the server publishes and the app verifies (SPEC-017 §6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedCatalog {
    pub key_id: String,
    /// Base64 of the catalog JSON bytes.
    pub payload: String,
    /// Base64 Ed25519 signature over the payload bytes.
    pub signature: String,
}

impl SignedCatalog {
    /// Payload bytes **without** checking the signature. Only for data the
    /// caller already trusts (e.g. the server reading back its own store);
    /// the app must use [`verify_signed`].
    pub fn decode_payload(&self) -> Result<Vec<u8>, SignatureError> {
        B64.decode(&self.payload)
            .map_err(|_| SignatureError::Base64("payload"))
    }
}

/// A public key the app trusts.
#[derive(Clone, PartialEq, Eq)]
pub struct TrustedKey {
    pub key_id: String,
    pub key: [u8; 32],
}

impl std::fmt::Debug for TrustedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TrustedKey({}: {})", self.key_id, B64.encode(self.key))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SignatureError {
    #[error("unknown signing key {0:?}")]
    UnknownKey(String),
    #[error("invalid base64 in {0}")]
    Base64(&'static str),
    #[error("malformed key or signature")]
    Malformed,
    #[error("signature does not match")]
    Mismatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KeyError {
    #[error("expected <key_id>:<base64 of 32 bytes>, got {0:?}")]
    Format(String),
    #[error("key must be base64 of exactly 32 bytes")]
    Length,
}

/// The server's private key (Ed25519 seed). Never printed.
pub struct CatalogSigner {
    key_id: String,
    key: SigningKey,
}

impl std::fmt::Debug for CatalogSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatalogSigner")
            .field("key_id", &self.key_id)
            .field("key", &"<redacted>")
            .finish()
    }
}

impl CatalogSigner {
    pub fn from_seed(key_id: impl Into<String>, seed: &[u8; 32]) -> Self {
        Self {
            key_id: key_id.into(),
            key: SigningKey::from_bytes(seed),
        }
    }

    /// Parses a base64 seed (as stored in `CATALOG_SIGNING_KEY`).
    pub fn from_base64(key_id: impl Into<String>, seed_b64: &str) -> Result<Self, KeyError> {
        let seed = decode_32(seed_b64.trim())?;
        Ok(Self::from_seed(key_id, &seed))
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    pub fn trusted_key(&self) -> TrustedKey {
        TrustedKey {
            key_id: self.key_id.clone(),
            key: self.key.verifying_key().to_bytes(),
        }
    }

    pub fn sign(&self, payload: &[u8]) -> SignedCatalog {
        let sig = self.key.sign(payload);
        SignedCatalog {
            key_id: self.key_id.clone(),
            payload: B64.encode(payload),
            signature: B64.encode(sig.to_bytes()),
        }
    }

    pub fn sign_catalog(&self, catalog: &ModelCatalog) -> SignedCatalog {
        let bytes = serde_json::to_vec(catalog).expect("catalog serializes");
        self.sign(&bytes)
    }
}

fn decode_32(b64: &str) -> Result<[u8; 32], KeyError> {
    let bytes = B64.decode(b64).map_err(|_| KeyError::Length)?;
    bytes.try_into().map_err(|_| KeyError::Length)
}

/// Parses `"<key_id>:<base64>,<key_id>:<base64>"` (build-time app config).
pub fn parse_trusted_keys(spec: &str) -> Result<Vec<TrustedKey>, KeyError> {
    spec.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|item| {
            let (id, key) = item
                .split_once(':')
                .filter(|(id, _)| !id.trim().is_empty())
                .ok_or_else(|| KeyError::Format(item.to_string()))?;
            Ok(TrustedKey {
                key_id: id.trim().to_string(),
                key: decode_32(key.trim())?,
            })
        })
        .collect()
}

/// Verifies the envelope and returns the payload bytes (AC-017-01).
pub fn verify_signed(env: &SignedCatalog, keys: &[TrustedKey]) -> Result<Vec<u8>, SignatureError> {
    let trusted = keys
        .iter()
        .find(|k| k.key_id == env.key_id)
        .ok_or_else(|| SignatureError::UnknownKey(env.key_id.clone()))?;
    let payload = B64
        .decode(&env.payload)
        .map_err(|_| SignatureError::Base64("payload"))?;
    let sig_bytes: [u8; 64] = B64
        .decode(&env.signature)
        .map_err(|_| SignatureError::Base64("signature"))?
        .try_into()
        .map_err(|_| SignatureError::Malformed)?;
    let key = VerifyingKey::from_bytes(&trusted.key).map_err(|_| SignatureError::Malformed)?;
    key.verify_strict(&payload, &Signature::from_bytes(&sig_bytes))
        .map_err(|_| SignatureError::Mismatch)?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn signer(n: u8) -> CatalogSigner {
        CatalogSigner::from_seed(format!("k{n}"), &[n; 32])
    }

    fn file(urls: &[&str]) -> CatalogFile {
        CatalogFile {
            path: "model.gguf".into(),
            size: 10,
            sha256: SHA.into(),
            urls: urls.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn model(id: &str) -> CatalogModel {
        CatalogModel {
            id: id.into(),
            version: "1".into(),
            license: "MIT".into(),
            status: ModelStatus::Active,
            replaced_by: None,
            license_files: vec![],
            files: vec![file(&["https://hf.co/a"])],
            extra: serde_json::Map::new(),
        }
    }

    fn catalog(models: Vec<CatalogModel>) -> ModelCatalog {
        ModelCatalog {
            schema: 2,
            catalog_version: 3,
            allowed_hosts: vec!["hf.co".into()],
            mirror_hosts: vec![],
            models,
            hardware_policy: None,
        }
    }

    #[test]
    fn ac_017_01_sign_and_verify_roundtrip() {
        let s = signer(1);
        let c = catalog(vec![model("a")]);
        let env = s.sign_catalog(&c);
        let bytes = verify_signed(&env, &[s.trusted_key()]).expect("valid");
        let back: ModelCatalog = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn ac_017_01_tampering_and_wrong_keys_are_rejected() {
        let s = signer(1);
        let keys = [s.trusted_key()];
        let env = s.sign(b"{\"x\":1}");

        let mut payload = B64.decode(&env.payload).unwrap();
        payload[2] ^= 1;
        let tampered = SignedCatalog {
            payload: B64.encode(&payload),
            ..env.clone()
        };
        assert_eq!(
            verify_signed(&tampered, &keys),
            Err(SignatureError::Mismatch)
        );

        let other = signer(2).sign(b"{\"x\":1}");
        let forged = SignedCatalog {
            key_id: "k1".into(),
            ..other
        };
        assert_eq!(verify_signed(&forged, &keys), Err(SignatureError::Mismatch));

        let unknown = SignedCatalog {
            key_id: "nope".into(),
            ..env.clone()
        };
        assert!(matches!(
            verify_signed(&unknown, &keys),
            Err(SignatureError::UnknownKey(_))
        ));

        let bad_b64 = SignedCatalog {
            signature: "!!!".into(),
            ..env.clone()
        };
        assert!(matches!(
            verify_signed(&bad_b64, &keys),
            Err(SignatureError::Base64(_))
        ));
        let short_sig = SignedCatalog {
            signature: B64.encode([0u8; 10]),
            ..env
        };
        assert_eq!(
            verify_signed(&short_sig, &keys),
            Err(SignatureError::Malformed)
        );
    }

    #[test]
    fn ac_017_01_trusted_key_list_parses_and_signer_debug_hides_key() {
        let s = signer(7);
        let spec = format!(
            " k7:{} , old:{}",
            B64.encode(s.trusted_key().key),
            B64.encode([1u8; 32])
        );
        let keys = parse_trusted_keys(&spec).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], s.trusted_key());
        assert!(parse_trusted_keys("nokey").is_err());
        assert!(parse_trusted_keys("k:short").is_err());
        assert!(parse_trusted_keys("").unwrap().is_empty());

        let from_b64 = CatalogSigner::from_base64("k7", &B64.encode([7u8; 32])).unwrap();
        assert_eq!(from_b64.trusted_key(), s.trusted_key());
        assert!(CatalogSigner::from_base64("k", "abc").is_err());
        let dbg = format!("{from_b64:?}");
        assert!(dbg.contains("redacted") && !dbg.contains(&B64.encode([7u8; 32])));
    }

    #[test]
    fn ac_017_02_validation_rejects_bad_catalogs() {
        assert!(validate_catalog(&catalog(vec![model("a")])).is_ok());

        let reject = |c: ModelCatalog, needle: &str| {
            let errs = validate_catalog(&c).expect_err(needle);
            assert!(
                errs.iter().any(|e| e.contains(needle)),
                "{needle}: {errs:?}"
            );
        };
        let mut c = catalog(vec![model("a")]);
        c.schema = 1;
        reject(c, "schema");
        let mut c = catalog(vec![model("a")]);
        c.catalog_version = 0;
        reject(c, "catalog_version");

        let with_file = |f: CatalogFile| {
            let mut m = model("a");
            m.files = vec![f];
            catalog(vec![m])
        };
        reject(with_file(file(&[])), "urls");
        reject(
            with_file(file(&[
                "https://hf.co/1",
                "https://hf.co/2",
                "https://hf.co/3",
                "https://hf.co/4",
                "https://hf.co/5",
            ])),
            "urls",
        );
        reject(
            with_file(file(&["https://hf.co/a", "https://hf.co/a"])),
            "duplicate url",
        );
        reject(with_file(file(&["http://hf.co/a"])), "https");
        reject(with_file(file(&["https://evil.com/a"])), "host not allowed");
        let mut f = file(&["https://hf.co/a"]);
        f.sha256 = "XYZ".into();
        reject(with_file(f), "sha256");
        let mut f = file(&["https://hf.co/a"]);
        f.size = 0;
        reject(with_file(f), "zero size");
        let mut f = file(&["https://hf.co/a"]);
        f.path = "../x".into();
        reject(with_file(f), "path");

        reject(catalog(vec![model("a"), model("a")]), "duplicate id");
        reject(catalog(vec![model("Bad_ID")]), "invalid id");

        let mut m = model("a");
        m.replaced_by = Some("a".into());
        reject(catalog(vec![m]), "itself");
        let mut m = model("a");
        m.replaced_by = Some("ghost".into());
        reject(catalog(vec![m]), "does not exist");
        let mut m = model("a");
        m.replaced_by = Some("b".into());
        let mut b = model("b");
        b.status = ModelStatus::Retired;
        reject(catalog(vec![m, b]), "retired");

        let mut c = catalog(vec![model("a")]);
        c.mirror_hosts = vec!["mirror.example".into()];
        reject(c, "mirror host");
    }

    #[test]
    fn ac_017_02_unknown_status_fails_to_parse_and_extra_fields_roundtrip() {
        let json = r#"{"id":"a","version":"1","license":"MIT","status":"zombie","files":[]}"#;
        assert!(serde_json::from_str::<CatalogModel>(json).is_err());
        let json = r#"{"id":"a","version":"1","license":"MIT","name":"A","kind":"ocr","files":[]}"#;
        let m: CatalogModel = serde_json::from_str(json).unwrap();
        assert_eq!(m.status, ModelStatus::Active);
        assert_eq!(m.extra["name"], "A");
        let back = serde_json::to_value(&m).unwrap();
        assert_eq!(back["kind"], "ocr");
    }

    #[test]
    fn signed_payload_decodes_without_verifying() {
        let env = signer(3).sign(b"{\"x\":1}");
        assert_eq!(env.decode_payload().unwrap(), b"{\"x\":1}");
        let broken = SignedCatalog {
            payload: "!!!".into(),
            ..env
        };
        assert_eq!(
            broken.decode_payload(),
            Err(SignatureError::Base64("payload"))
        );
    }

    #[test]
    fn host_matching() {
        let hosts = vec!["hf.co".to_string()];
        assert!(host_matches("cdn.hf.co", &hosts));
        assert!(host_matches("HF.CO", &hosts));
        assert!(!host_matches("evilhf.co", &hosts));
        assert_eq!(https_host("https://u:p@hf.co/x"), None);
        assert_eq!(https_host("https://HF.co/x").as_deref(), Some("hf.co"));
    }
}

#[cfg(test)]
mod tier_tests {
    use super::*;
    use serde_json::json;

    fn base_catalog() -> ModelCatalog {
        let m = |id: &str, extra: serde_json::Value| CatalogModel {
            id: id.into(),
            version: "1".into(),
            license: "MIT".into(),
            status: ModelStatus::Active,
            replaced_by: None,
            license_files: vec![],
            files: vec![CatalogFile {
                path: "m.gguf".into(),
                size: 10,
                sha256: "0".repeat(64),
                urls: vec!["https://hf.co/a".into()],
            }],
            extra: extra.as_object().unwrap().clone(),
        };
        ModelCatalog {
            schema: 2,
            catalog_version: 1,
            allowed_hosts: vec!["hf.co".into()],
            mirror_hosts: vec![],
            models: vec![
                m(
                    "a",
                    json!({"kind":"translate","tiers":["tiny","lite"],"recommended_tiers":["tiny"],"evaluated":true}),
                ),
                m(
                    "b",
                    json!({"kind":"translate","tiers":["standard"],"recommended_tiers":["standard"],"evaluated":true}),
                ),
            ],
            hardware_policy: Some(HardwarePolicy::default()),
        }
    }

    fn errors(c: &ModelCatalog) -> Vec<String> {
        validate_catalog(c).err().unwrap_or_default()
    }

    #[test]
    fn ac_026_01_tier_boundaries_are_closed_upper_bounds() {
        let p = HardwarePolicy::default();
        let got: Vec<Tier> = [
            3900, 4096, 4097, 8192, 8193, 16384, 16385, 32768, 32769, 65536,
        ]
        .iter()
        .map(|&r| Tier::for_ram_mb(r, &p))
        .collect();
        use Tier::*;
        assert_eq!(
            got,
            [
                Tiny, Tiny, Lite, Lite, Standard, Standard, Plus, Plus, Max, Max
            ]
        );
    }

    #[test]
    fn ac_026_46_policy_round_trips_and_is_optional() {
        let c = base_catalog();
        let json = serde_json::to_string(&c).unwrap();
        let back: ModelCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(back.hardware_policy, c.hardware_policy);
        let mut none = base_catalog();
        none.hardware_policy = None;
        let json = serde_json::to_string(&none).unwrap();
        assert!(!json.contains("hardware_policy"));
        assert_eq!(errors(&none), Vec::<String>::new());
        assert_eq!(errors(&c), Vec::<String>::new());
    }

    fn policy_error(edit: impl FnOnce(&mut HardwarePolicy)) -> String {
        let mut c = base_catalog();
        edit(c.hardware_policy.as_mut().unwrap());
        errors(&c).join("; ")
    }

    #[test]
    fn ac_026_47_invalid_policy_names_the_field() {
        assert!(
            policy_error(|p| {
                p.tier_max_ram_mb.remove("lite");
            })
            .contains("tier_max_ram_mb.lite")
        );
        assert!(
            policy_error(|p| {
                p.tier_max_ram_mb.insert("lite".into(), 3000);
            })
            .contains("tier_max_ram_mb.lite")
        );
        assert!(
            policy_error(|p| {
                p.tier_max_ram_mb.insert("tiny".into(), 100);
            })
            .contains("tier_max_ram_mb.tiny")
        );
        assert!(
            policy_error(|p| {
                p.tier_max_ram_mb.insert("plus".into(), 2_000_000);
            })
            .contains("tier_max_ram_mb.plus")
        );
        assert!(policy_error(|p| p.ram_headroom_mb = 20000).contains("ram_headroom_mb"));
        assert!(policy_error(|p| p.slow_ram_ratio = 0.05).contains("slow_ram_ratio"));
        assert!(policy_error(|p| p.slow_ram_ratio = 1.5).contains("slow_ram_ratio"));
        assert!(
            policy_error(|p| p.slow_min_physical_cores = 0).contains("slow_min_physical_cores")
        );
        assert!(
            policy_error(|p| {
                p.required_cpu_features.insert("riscv".into(), vec![]);
            })
            .contains("riscv")
        );
        assert!(
            policy_error(|p| {
                p.required_cpu_features
                    .insert("x86_64".into(), vec!["mmx".into()]);
            })
            .contains("mmx")
        );
        assert!(policy_error(|p| p.disk_margin_ratio = 3.0).contains("disk_margin_ratio"));
        assert!(policy_error(|p| p.disk_margin_mb = 99999).contains("disk_margin_mb"));
    }

    fn with_model(edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) -> String {
        let mut c = base_catalog();
        edit(&mut c.models[0].extra);
        errors(&c).join("; ")
    }

    #[test]
    fn ac_026_06_model_field_rules() {
        assert!(
            with_model(|x| {
                x.insert("tiers".into(), json!(["huge"]));
            })
            .contains("unknown tier")
        );
        assert!(
            with_model(|x| {
                x.insert("recommended_tiers".into(), json!(["max"]));
            })
            .contains("not in tiers")
        );
        assert!(
            with_model(|x| {
                x.insert("evaluated".into(), json!(false));
            })
            .contains("evaluated")
        );
        assert!(
            with_model(|x| {
                x.insert("prompt_family".into(), json!("llama"));
            })
            .contains("prompt_family")
        );
        assert!(
            with_model(|x| {
                x.insert("min_app_version".into(), json!("1.x"));
            })
            .contains("min_app_version")
        );
        let mut c = base_catalog();
        c.models[1]
            .extra
            .insert("tiers".into(), json!(["tiny", "standard"]));
        c.models[1]
            .extra
            .insert("recommended_tiers".into(), json!(["tiny"]));
        assert!(errors(&c).join(";").contains("both recommended"));
        // An unevaluated model may exist without recommendations.
        let ok = with_model(|x| {
            x.insert("evaluated".into(), json!(false));
            x.insert("recommended_tiers".into(), json!([]));
            x.insert("prompt_family".into(), json!("hy_mt"));
            x.insert("min_app_version".into(), json!("0.3.0"));
        });
        assert_eq!(ok, "");
    }

    #[test]
    fn ac_045_01_capabilities_rules() {
        let caps = |v: serde_json::Value| {
            with_model(|x| {
                x.insert("capabilities".into(), v);
            })
        };
        assert_eq!(caps(json!(["translate"])), "");
        assert_eq!(caps(json!(["translate", "explain"])), "");
        assert!(caps(json!([])).contains("capabilities"));
        assert!(caps(json!(["explain"])).contains("missing translate"));
        assert!(caps(json!(["translate", "speak"])).contains("unknown"));
        assert!(caps(json!(["translate", "translate"])).contains("duplicate"));
        let ocr = with_model(|x| {
            x.insert("kind".into(), json!("ocr"));
            x.insert("recommended_tiers".into(), json!([]));
            x.insert("capabilities".into(), json!(["translate"]));
        });
        assert!(ocr.contains("only applies to kind translate"));
    }

    #[test]
    fn ac_045_04_explain_recommended_tiers_rules() {
        let set = |tiers: serde_json::Value, caps: serde_json::Value, ev: bool| {
            with_model(|x| {
                x.insert("explain_recommended_tiers".into(), tiers);
                x.insert("capabilities".into(), caps);
                x.insert("evaluated".into(), json!(ev));
            })
        };
        let both = json!(["translate", "explain"]);
        assert_eq!(set(json!(["lite"]), both.clone(), true), "");
        assert!(set(json!(["max"]), both.clone(), true).contains("not in tiers"));
        assert!(set(json!(["lite"]), json!(["translate"]), true).contains("capabilities explain"));
        assert!(set(json!(["lite"]), both, false).contains("evaluated"));
        let mut c = base_catalog();
        c.models[0]
            .extra
            .insert("explain_recommended_tiers".into(), json!(["tiny"]));
        c.models[1]
            .extra
            .insert("tiers".into(), json!(["tiny", "standard"]));
        c.models[1]
            .extra
            .insert("explain_recommended_tiers".into(), json!(["tiny"]));
        assert!(errors(&c).join(";").contains("both recommended to explain"));
    }
}
