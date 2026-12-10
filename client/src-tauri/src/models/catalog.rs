//! Model catalog: parsing, validation and the network host policy (SPEC-006 §6.1).

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

pub use flashtrans_protocol::ModelStatus;
use flashtrans_protocol::{
    CATALOG_SCHEMA, MAX_URLS_PER_FILE, host_matches, valid_id, valid_rel_path, valid_sha256,
    validate_model_fields,
};
pub use flashtrans_protocol::{HardwarePolicy, Tier};

use crate::lang::Lang;

/// The catalog shipped inside the binary.
pub const BUILTIN_CATALOG: &str = include_str!("../../resources/model-catalog.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelKind {
    Ocr,
    Translate,
    /// Japanese dictionary data pack (SPEC-014).
    Dictionary,
}

impl fmt::Display for ModelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ModelKind::Ocr => "ocr",
            ModelKind::Translate => "translate",
            ModelKind::Dictionary => "dictionary",
        })
    }
}

/// Legacy `recommended_for` (`lite` / `standard`) mapped to the five tiers
/// (AC-026-03): `lite` → tiny + lite, `standard` → standard + plus + max.
fn legacy_tiers(old: &[Tier]) -> Vec<Tier> {
    let mut out: Vec<Tier> = Vec::new();
    for t in old {
        let expanded: &[Tier] = match t {
            Tier::Lite => &[Tier::Tiny, Tier::Lite],
            Tier::Standard => &[Tier::Standard, Tier::Plus, Tier::Max],
            Tier::Tiny => &[Tier::Tiny],
            Tier::Plus => &[Tier::Plus],
            Tier::Max => &[Tier::Max],
        };
        for e in expanded {
            if !out.contains(e) {
                out.push(*e);
            }
        }
    }
    out.sort();
    out
}

/// One file of a model. Schema 1 has a single `url`, schema 2 an ordered
/// `urls` list (primary first, then fallbacks — SPEC-017 AC-14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RawFile")]
pub struct ModelFile {
    /// Relative path inside the model directory, `/`-separated.
    pub path: String,
    pub urls: Vec<String>,
    pub size: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
struct RawFile {
    path: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    urls: Vec<String>,
    size: u64,
    sha256: String,
}

impl From<RawFile> for ModelFile {
    fn from(r: RawFile) -> Self {
        let mut urls = r.urls;
        if let Some(url) = r.url
            && !urls.contains(&url)
        {
            urls.insert(0, url);
        }
        Self {
            path: r.path,
            urls,
            size: r.size,
            sha256: r.sha256,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub version: String,
    pub name: String,
    pub kind: ModelKind,
    pub runtime: String,
    pub languages: Vec<Lang>,
    pub ram_required_mb: u64,
    /// Legacy hint kept for apps older than SPEC-026 (`lite` / `standard`).
    #[serde(default)]
    pub recommended_for: Vec<Tier>,
    /// Tiers the model is meant for (SPEC-026). Absent: derived from `recommended_for`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiers: Option<Vec<Tier>>,
    /// Tiers where this is the suggested model (⊆ `tiers`). Absent: derived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_tiers: Option<Vec<Tier>>,
    /// Measured with `eval` + `eval:perf` (ADR-008).
    #[serde(default)]
    pub evaluated: bool,
    /// `qwen3_thinking | chat_system | gemma | translategemma | hy_mt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_family: Option<String>,
    /// What a `translate` model can do: `translate`, `explain` (SPEC-045).
    /// Absent: inferred by [`ModelEntry::capabilities`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<String>>,
    /// Tiers where this is the suggested explainer (⊆ `tiers`, SPEC-045).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain_recommended_tiers: Option<Vec<Tier>>,
    /// The model needs at least this app version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_app_version: Option<String>,
    /// Extra needs on top of the hardware policy (SPEC-026 §6.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_physical_cores: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_cpu_features: Vec<String>,
    pub license: String,
    pub commercial_use: bool,
    #[serde(default)]
    pub description: String,
    /// Lifecycle (SPEC-017 §4.5); schema 1 entries are `active`.
    #[serde(default)]
    pub status: ModelStatus,
    #[serde(default)]
    pub replaced_by: Option<String>,
    pub files: Vec<ModelFile>,
}

impl ModelEntry {
    /// Tiers the model is meant for (AC-026-03 / 04).
    pub fn tiers(&self) -> Vec<Tier> {
        self.tiers
            .clone()
            .unwrap_or_else(|| legacy_tiers(&self.recommended_for))
    }

    /// Tiers where the model is suggested (AC-026-03 / 04).
    pub fn recommended_tiers(&self) -> Vec<Tier> {
        self.recommended_tiers
            .clone()
            .unwrap_or_else(|| legacy_tiers(&self.recommended_for))
    }

    pub fn size_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Declared capabilities; a catalog without the field gets them inferred
    /// from the prompt family (AC-045-02): translate-only families cannot
    /// follow the explanation prompt. Non-translate models have none.
    pub fn capabilities(&self) -> Vec<String> {
        if self.kind != ModelKind::Translate {
            return Vec::new();
        }
        if let Some(c) = &self.capabilities {
            return c.clone();
        }
        use crate::translate::prompt::{Family, family_for};
        let fam = family_for(&self.id, self.prompt_family.as_deref());
        if matches!(fam, Family::TranslateGemma | Family::HyMt) {
            vec!["translate".into()]
        } else {
            vec!["translate".into(), "explain".into()]
        }
    }

    /// The model can answer the Dictionary's explanation prompts (SPEC-045).
    pub fn can_explain(&self) -> bool {
        self.capabilities().iter().any(|c| c == "explain")
    }

    /// Tiers where the model is the suggested explainer.
    pub fn explain_recommended_tiers(&self) -> Vec<Tier> {
        self.explain_recommended_tiers.clone().unwrap_or_default()
    }
}

pub use crate::net::{HostPolicy, NetPolicy};

#[derive(Debug, Clone)]
pub struct Catalog {
    /// `catalog_version` (0 for a schema-1 catalog without one).
    pub version: u64,
    pub models: Vec<ModelEntry>,
    pub hosts: HostPolicy,
    /// Hardware thresholds from the same envelope as the models (SPEC-026 §6.7).
    pub policy: HardwarePolicy,
}

#[derive(Deserialize)]
struct RawCatalog {
    schema: u32,
    #[serde(default)]
    catalog_version: u64,
    allowed_hosts: Vec<String>,
    models: Vec<serde_json::Value>,
    #[serde(default)]
    hardware_policy: Option<serde_json::Value>,
}

impl Catalog {
    /// Parses a catalog. Invalid entries are dropped and reported in the returned
    /// warnings (AC-006-02); only a malformed top level is an error.
    pub fn parse(json: &str, net: NetPolicy) -> Result<(Catalog, Vec<String>), String> {
        Self::parse_with_ceiling(json, net, None)
    }

    /// Like [`Catalog::parse`], but hosts are limited to `ceiling` (the
    /// allow-list built into the app): an online catalog can never widen it
    /// (SPEC-017 AC-12). URLs outside it are dropped; a file left without URLs
    /// drops its model.
    pub fn parse_with_ceiling(
        json: &str,
        net: NetPolicy,
        ceiling: Option<&[String]>,
    ) -> Result<(Catalog, Vec<String>), String> {
        let raw: RawCatalog = serde_json::from_str(json).map_err(|e| format!("catalog: {e}"))?;
        if raw.schema != 1 && raw.schema != CATALOG_SCHEMA {
            return Err(format!("catalog: unsupported schema {}", raw.schema));
        }
        let mut warnings = Vec::new();
        let allowed: Vec<String> = match ceiling {
            None => raw.allowed_hosts,
            Some(ceiling) => raw
                .allowed_hosts
                .into_iter()
                .filter(|h| {
                    let ok = host_matches(h, ceiling);
                    if !ok {
                        warnings.push(format!("catalog: host {h} is not allowed by the app"));
                    }
                    ok
                })
                .collect(),
        };
        let hosts = HostPolicy::new(allowed, net);
        // A broken policy never breaks the catalog: use the default (AC-026-55).
        let policy = match raw.hardware_policy {
            None => HardwarePolicy::default(),
            Some(v) => match serde_json::from_value::<HardwarePolicy>(v) {
                Ok(p) if p.validate().is_empty() => p,
                Ok(p) => {
                    warnings.push(format!(
                        "catalog: hardware_policy: {}",
                        p.validate().join("; ")
                    ));
                    HardwarePolicy::default()
                }
                Err(e) => {
                    warnings.push(format!("catalog: hardware_policy: {e}"));
                    HardwarePolicy::default()
                }
            },
        };
        let mut seen = HashSet::new();
        let mut models: Vec<ModelEntry> = Vec::new();
        for (i, value) in raw.models.into_iter().enumerate() {
            if let Some(fields) = value.as_object()
                && let Err(why) = validate_model_fields(fields)
            {
                let id = fields.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                warnings.push(format!("catalog model {id:?}: {why}"));
                continue;
            }
            let mut entry: ModelEntry = match serde_json::from_value(value) {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(format!("catalog model #{i}: {e}"));
                    continue;
                }
            };
            let dropped = filter_urls(&mut entry, &hosts);
            match validate(&entry, &seen) {
                Ok(()) => {
                    warnings.extend(dropped);
                    seen.insert(entry.id.clone());
                    models.push(entry);
                }
                Err(why) => {
                    // One line per dropped URL, then the line for the model (AC-017-26).
                    warnings.extend(dropped);
                    warnings.push(format!("catalog model {:?}: {why}", entry.id));
                }
            }
        }
        // A dangling `replaced_by` only loses the hint, never the model.
        let ids: HashSet<String> = models.iter().map(|m| m.id.clone()).collect();
        for m in &mut models {
            if let Some(r) = &m.replaced_by
                && (r == &m.id || !ids.contains(r))
            {
                warnings.push(format!(
                    "catalog model {:?}: unknown replaced_by {r:?}",
                    m.id
                ));
                m.replaced_by = None;
            }
        }
        Ok((
            Catalog {
                version: raw.catalog_version,
                models,
                hosts,
                policy,
            },
            warnings,
        ))
    }

    pub fn get(&self, id: &str) -> Option<&ModelEntry> {
        self.models.iter().find(|m| m.id == id)
    }
}

/// Drops URLs the host policy refuses, duplicates and URLs beyond the limit;
/// returns why each was dropped.
fn filter_urls(entry: &mut ModelEntry, hosts: &HostPolicy) -> Vec<String> {
    let mut dropped = Vec::new();
    for f in &mut entry.files {
        let mut kept: Vec<String> = Vec::new();
        for url in std::mem::take(&mut f.urls) {
            if kept.contains(&url) {
                continue;
            }
            if kept.len() >= MAX_URLS_PER_FILE {
                dropped.push(format!("{:?}: too many urls, dropped {url}", entry.id));
            } else if let Err(e) = hosts.check(&url) {
                dropped.push(format!("{:?}: {e} ({url})", entry.id));
            } else {
                kept.push(url);
            }
        }
        f.urls = kept;
    }
    dropped
}

fn validate(e: &ModelEntry, seen: &HashSet<String>) -> Result<(), String> {
    if !valid_id(&e.id) {
        return Err("invalid id".into());
    }
    if seen.contains(&e.id) {
        return Err("duplicate id".into());
    }
    if e.files.is_empty() {
        return Err("no files".into());
    }
    let mut paths = HashSet::new();
    for f in &e.files {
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
        if f.urls.is_empty() {
            return Err(format!("no usable url for {:?}", f.path));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn model(id: &str, path: &str, url: &str, sha: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "version": "1", "name": id, "kind": "translate", "runtime": "llama.cpp",
            "languages": ["vi", "en"], "ram_required_mb": 1000, "license": "MIT",
            "commercial_use": true,
            "files": [{ "path": path, "url": url, "size": 10, "sha256": sha }]
        })
    }

    fn catalog(models: Vec<serde_json::Value>) -> String {
        serde_json::json!({ "schema": 1, "allowed_hosts": ["example.com"], "models": models })
            .to_string()
    }

    #[test]
    fn ac_006_02_invalid_entries_are_dropped_with_warnings() {
        let ok_url = "https://example.com/a.bin";
        let json = catalog(vec![
            model("good", "a.bin", ok_url, SHA),
            model("plain-http", "a.bin", "http://example.com/a.bin", SHA),
            model("no-sha", "a.bin", ok_url, ""),
            model("bad-sha", "a.bin", ok_url, "XYZ"),
            model("traversal", "../evil.bin", ok_url, SHA),
            model("absolute", "/etc/passwd", ok_url, SHA),
            model("windows-abs", "C:\\evil.bin", ok_url, SHA),
            model("good", "b.bin", ok_url, SHA), // duplicate id
            model("Bad_ID", "a.bin", ok_url, SHA),
            serde_json::json!({ "id": "missing-fields" }),
            model("active.json", "a.bin", ok_url, SHA),
            model("manifest-clash", "manifest.json", ok_url, SHA),
            model("tmp-clash", "a.bin.tmp", ok_url, SHA),
            model("win-device", "sub/NUL.txt", ok_url, SHA),
            model("win-char", "a?.bin", ok_url, SHA),
            model("trailing-dot", "a.bin.", ok_url, SHA),
        ]);

        let (cat, warnings) = Catalog::parse(&json, NetPolicy::default()).expect("top level ok");

        assert_eq!(
            cat.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["good"]
        );
        // 15 dropped entries: one line each, plus one line for the dropped
        // `http` URL of `plain-http` (one line per dropped URL, AC-017-26).
        assert_eq!(warnings.len(), 16, "{warnings:#?}");
    }

    #[test]
    fn ac_006_02_case_insensitive_duplicate_paths_are_rejected() {
        let mut m = model("dup", "Model.bin", "https://example.com/a", SHA);
        let extra = serde_json::json!({
            "path": "model.bin", "url": "https://example.com/b", "size": 1, "sha256": SHA
        });
        m["files"].as_array_mut().unwrap().push(extra);
        let (cat, warnings) = Catalog::parse(&catalog(vec![m]), NetPolicy::default()).unwrap();
        assert!(cat.models.is_empty());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn ac_006_15_only_https_allowed_hosts_and_subdomains() {
        let p = HostPolicy::new(vec!["hf.co".into()], NetPolicy::default());
        assert!(p.check("https://hf.co/x").is_ok());
        assert!(p.check("https://us.aws.cdn.hf.co/x").is_ok());
        assert!(p.check("http://hf.co/x").is_err(), "plain http");
        assert!(
            p.check("https://evilhf.co/x").is_err(),
            "suffix without dot"
        );
        assert!(p.check("https://hf.co.evil.com/x").is_err());
        assert!(p.check("https://user:pw@hf.co/x").is_err(), "credentials");
        assert!(p.check("ftp://hf.co/x").is_err());
        assert!(p.check("not a url").is_err());

        let local = HostPolicy::new(
            vec!["127.0.0.1".into()],
            NetPolicy {
                allow_loopback_http: true,
            },
        );
        assert!(local.check("http://127.0.0.1:8080/x").is_ok());
        assert!(
            local.check("http://localhost:8081/x").is_err(),
            "loopback still needs to be in the allow-list"
        );
    }

    #[test]
    fn builtin_catalog_is_valid_and_covers_both_kinds() {
        let (cat, warnings) =
            Catalog::parse(BUILTIN_CATALOG, NetPolicy::default()).expect("parses");
        assert!(warnings.is_empty(), "{warnings:#?}");
        assert!(cat.models.iter().any(|m| m.kind == ModelKind::Ocr));
        assert!(cat.models.iter().any(|m| m.kind == ModelKind::Translate));
    }

    fn builtin() -> Catalog {
        Catalog::parse(BUILTIN_CATALOG, NetPolicy::default())
            .expect("parses")
            .0
    }

    #[test]
    fn ac_045_01_app_drops_entries_with_bad_capabilities() {
        let ok_url = "https://example.com/a.bin";
        let with = |id: &str, caps: serde_json::Value| {
            let mut m = model(id, "a.bin", ok_url, SHA);
            m["capabilities"] = caps;
            m
        };
        let json = catalog(vec![
            with("only-translate", serde_json::json!(["translate"])),
            with("both", serde_json::json!(["translate", "explain"])),
            with("empty", serde_json::json!([])),
            with("no-translate", serde_json::json!(["explain"])),
            with("unknown", serde_json::json!(["translate", "speak"])),
            with("dup", serde_json::json!(["translate", "translate"])),
        ]);
        let (cat, warnings) = Catalog::parse(&json, NetPolicy::default()).expect("top level ok");
        let ids: Vec<&str> = cat.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["only-translate", "both"]);
        assert_eq!(warnings.len(), 4, "{warnings:#?}");
    }

    #[test]
    fn ac_045_02_missing_capabilities_are_inferred_like_the_old_can_explain() {
        // id, prompt_family, explain? — the old `can_explain(id)` answers.
        let table: [(&str, Option<&str>, bool); 10] = [
            ("qwen3-1.7b-q4km", None, true),
            ("qwen3-4b-2507-q4km", None, true),
            ("translategemma-4b-q4km", None, false),
            ("hy-mt2-1.8b-q4km", Some("hy_mt"), false),
            ("gemma-4-e2b-q4km", Some("chat_system"), true),
            ("hy-mt2-7b-q4km", Some("hy_mt"), false),
            ("gemma-4-12b-q4km", Some("chat_system"), true),
            ("translategemma-12b-q4km", Some("translategemma"), false),
            ("hy-mt2-30b-a3b-q4km", Some("hy_mt"), false),
            ("qwen3-30b-a3b-2507-q4km", Some("chat_system"), true),
        ];
        let all = builtin();
        let ids: Vec<&str> = all.models.iter().map(|m| m.id.as_str()).collect();
        for (id, family, explain) in table {
            assert!(ids.contains(&id), "{id} missing in the built-in catalog");
            let mut m = model(id, "a.bin", "https://example.com/a.bin", SHA);
            if let Some(f) = family {
                m["prompt_family"] = serde_json::json!(f);
            }
            let (cat, w) = Catalog::parse(&catalog(vec![m]), NetPolicy::default()).unwrap();
            assert!(w.is_empty(), "{w:?}");
            let e = &cat.models[0];
            assert_eq!(e.capabilities, None);
            assert_eq!(e.can_explain(), explain, "{id}");
            assert!(e.capabilities().contains(&"translate".to_string()));
        }
    }

    #[test]
    fn ac_045_03_builtin_catalog_declares_capabilities() {
        for m in builtin()
            .models
            .iter()
            .filter(|m| m.kind == ModelKind::Translate)
        {
            let want: &[&str] =
                if m.id.starts_with("hy-mt2-") || m.id.starts_with("translategemma-") {
                    &["translate"]
                } else {
                    assert!(
                        m.id.starts_with("qwen3-") || m.id.starts_with("gemma-4-"),
                        "{}",
                        m.id
                    );
                    &["translate", "explain"]
                };
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            assert_eq!(m.capabilities.as_ref(), Some(&want), "{}", m.id);
        }
    }

    #[test]
    fn ac_045_05_builtin_catalog_explain_recommendations() {
        for m in builtin().models.iter() {
            let want: Vec<Tier> = match m.id.as_str() {
                "qwen3-1.7b-q4km" => vec![Tier::Tiny, Tier::Lite],
                "qwen3-4b-2507-q4km" => vec![Tier::Standard, Tier::Plus, Tier::Max],
                _ => vec![],
            };
            assert_eq!(m.explain_recommended_tiers(), want, "{}", m.id);
            if m.id != "qwen3-1.7b-q4km" && m.id != "qwen3-4b-2507-q4km" {
                assert!(m.explain_recommended_tiers.is_none(), "{}", m.id);
            }
        }
    }

    #[test]
    fn ac_026_29_translate_only_families_cannot_explain_by_the_catalog() {
        let cat = builtin();
        for id in [
            "translategemma-4b-q4km",
            "translategemma-12b-q4km",
            "hy-mt2-1.8b-q4km",
            "hy-mt2-7b-q4km",
            "hy-mt2-30b-a3b-q4km",
        ] {
            assert!(!cat.get(id).unwrap().can_explain(), "{id}");
        }
        for id in ["gemma-4-12b-q4km", "qwen3-4b-2507-q4km", "qwen3-1.7b-q4km"] {
            assert!(cat.get(id).unwrap().can_explain(), "{id}");
        }
    }

    #[test]
    fn adr_017_hy_mt2_1_8b_is_recommended_for_tiny_and_lite() {
        let cat = builtin();
        let hy = cat.get("hy-mt2-1.8b-q4km").expect("hy-mt2");
        assert_eq!(hy.recommended_tiers(), vec![Tier::Tiny, Tier::Lite]);
        assert!(
            cat.get("qwen3-1.7b-q4km")
                .unwrap()
                .recommended_tiers()
                .is_empty()
        );
    }
}
