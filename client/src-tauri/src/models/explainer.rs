//! Which model explains words and sentences in the Dictionary, and how it
//! runs next to the translation model (SPEC-045 §6.1, §6.2).
//!
//! Pure functions: the store gathers the facts (installed, blocked, RAM) and
//! passes them in, so every rule is testable without a machine or a process.

use std::cmp::Reverse;
use std::time::Duration;

use serde::Serialize;

use super::catalog::{Catalog, HardwarePolicy, ModelEntry, ModelKind, ModelStatus, Tier};
use super::hardware::BlockReason;

/// `active.json` value for "pick for me".
pub const AUTO: &str = "auto";
/// `active.json` value for "no AI explanation".
pub const NONE: &str = "none";

/// How the explanation model runs (SPEC-045 §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    /// The translation model explains too: one process.
    Shared,
    /// A second `llama-server` next to the translation one.
    Concurrent,
    /// One process: the model is replaced when the other role needs it.
    Swap,
}

/// `concurrent` iff both fit in RAM together with the headroom of the
/// hardware policy (AC-045-18). `translate = None`: the translation model
/// does not run on this machine (SPEC-029), so nothing competes for RAM.
pub fn run_mode(
    translate: Option<(&str, u64)>,
    explain: (&str, u64),
    ram_mb: u64,
    policy: &HardwarePolicy,
) -> RunMode {
    let Some((t_id, t_req)) = translate else {
        return RunMode::Concurrent;
    };
    if t_id == explain.0 {
        return RunMode::Shared;
    }
    let need = t_req
        .saturating_add(explain.1)
        .saturating_add(policy.ram_headroom_mb);
    if ram_mb >= need {
        RunMode::Concurrent
    } else {
        RunMode::Swap
    }
}

/// Idle time after which the explanation model of a separate process is
/// freed: `performance.unload_after_min` capped at 5 minutes (0 = 5), and at
/// 3 under battery saver (AC-045-30).
pub fn explain_unload_limit(unload_after_min: u32, saver: bool) -> Duration {
    let base = if unload_after_min == 0 {
        5
    } else {
        unload_after_min.min(5)
    };
    let min = if saver { base.min(3) } else { base };
    Duration::from_secs(u64::from(min) * 60)
}

/// Why a model cannot be used right now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Blocked {
    pub reasons: Vec<BlockReason>,
    pub app_too_old: bool,
}

impl Blocked {
    pub fn any(&self) -> bool {
        !self.reasons.is_empty() || self.app_too_old
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The translation model only translates and nothing else explains.
    TranslateOnly,
    /// The user chose "none".
    Disabled,
    /// The chosen model cannot run here.
    Blocked,
    /// No translation model and no explainer at all.
    NoModel,
}

/// The model the app proposes to download to get explanations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggest {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub installed: bool,
    pub blocked_reasons: Vec<BlockReason>,
}

/// What `explain_support` returns and `explain://support` carries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ExplainSupport {
    pub available: bool,
    /// Effective explainer E.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<RunMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    /// The translation model T (its sentence translation still works).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translate_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translate_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggest: Option<Suggest>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocked_reasons: Vec<BlockReason>,
    /// What the user chose: `"auto"`, `"none"` or a model id.
    pub choice: String,
}

/// Everything `resolve` needs to know.
pub struct Inputs<'a> {
    pub catalog: &'a Catalog,
    pub tier: Tier,
    pub ram_mb: u64,
    /// Installed active translation model T.
    pub translate: Option<&'a ModelEntry>,
    /// `"auto"`, `"none"` or a model id.
    pub choice: &'a str,
    /// `false` when T runs on a remote AI server (SPEC-029): it takes no RAM here.
    pub translate_local: bool,
    pub installed: &'a dyn Fn(&str) -> bool,
    pub blocked: &'a dyn Fn(&ModelEntry) -> Blocked,
}

fn explain_capable(m: &ModelEntry) -> bool {
    m.kind == ModelKind::Translate && m.can_explain()
}

/// Models that can explain, are installed and may run here (AC-045-10).
fn candidates<'a>(i: &Inputs<'a>) -> Vec<&'a ModelEntry> {
    let mut c: Vec<&ModelEntry> = i
        .catalog
        .models
        .iter()
        .filter(|m| explain_capable(m) && (i.installed)(&m.id) && !(i.blocked)(m).any())
        .collect();
    c.sort_by_key(|m| {
        (
            Reverse(m.explain_recommended_tiers().contains(&i.tier)),
            m.ram_required_mb,
            m.id.clone(),
        )
    });
    c
}

fn suggestion(i: &Inputs) -> Option<Suggest> {
    let m = i.catalog.models.iter().find(|m| {
        explain_capable(m)
            && m.status == ModelStatus::Active
            && m.explain_recommended_tiers().contains(&i.tier)
    })?;
    let b = (i.blocked)(m);
    if b.any() {
        return None;
    }
    Some(Suggest {
        id: m.id.clone(),
        name: m.name.clone(),
        size_bytes: m.size_bytes(),
        installed: (i.installed)(&m.id),
        blocked_reasons: Vec::new(),
    })
}

fn usable_support(i: &Inputs, e: &ModelEntry) -> ExplainSupport {
    let t = i.translate.map(|t| (t.id.as_str(), t.ram_required_mb));
    let t = if i.translate_local { t } else { None };
    ExplainSupport {
        available: true,
        model: Some(e.id.clone()),
        mode: Some(run_mode(
            t,
            (&e.id, e.ram_required_mb),
            i.ram_mb,
            &i.catalog.policy,
        )),
        translate_model: i.translate.map(|t| t.id.clone()),
        translate_name: i.translate.map(|t| t.name.clone()),
        model_name: Some(e.name.clone()),
        ..Default::default()
    }
}

/// The explainer to use (AC-045-08..16).
pub fn resolve(i: &Inputs) -> ExplainSupport {
    ExplainSupport {
        choice: i.choice.to_string(),
        ..resolve_choice(i)
    }
}

fn resolve_choice(i: &Inputs) -> ExplainSupport {
    let t_id = i.translate.map(|t| t.id.clone());
    let t_name = i.translate.map(|t| t.name.clone());
    if i.choice == NONE {
        return ExplainSupport {
            reason: Some(Reason::Disabled),
            translate_model: t_id,
            translate_name: t_name,
            ..Default::default()
        };
    }
    // A chosen model that is gone, uninstalled or cannot explain behaves like
    // "auto" (the store also resets it, AC-045-13).
    let chosen = (i.choice != AUTO)
        .then(|| i.catalog.get(i.choice))
        .flatten()
        .filter(|m| explain_capable(m) && (i.installed)(&m.id));
    if let Some(e) = chosen {
        let b = (i.blocked)(e);
        if b.any() {
            // Never silently switch to another model (AC-045-14).
            return ExplainSupport {
                reason: Some(Reason::Blocked),
                model: Some(e.id.clone()),
                model_name: Some(e.name.clone()),
                translate_model: t_id,
                translate_name: t_name,
                blocked_reasons: b.reasons,
                ..Default::default()
            };
        }
        return usable_support(i, e);
    }
    if let Some(t) = i.translate
        && explain_capable(t)
        && !(i.blocked)(t).any()
    {
        return usable_support(i, t);
    }
    if let Some(e) = candidates(i).first() {
        return usable_support(i, e);
    }
    ExplainSupport {
        reason: Some(if i.translate.is_some() {
            Reason::TranslateOnly
        } else {
            Reason::NoModel
        }),
        translate_model: t_id,
        translate_name: t_name,
        suggest: suggestion(i),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::catalog::NetPolicy;
    use std::collections::HashSet;

    const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn model(id: &str, req: u64, caps: &[&str], rec_tiers: &[&str]) -> serde_json::Value {
        let mut m = serde_json::json!({
            "id": id, "version": "1", "name": id, "kind": "translate", "runtime": "llama.cpp",
            "languages": ["vi", "en"], "ram_required_mb": req, "license": "MIT",
            "commercial_use": true, "capabilities": caps, "evaluated": true,
            "tiers": ["tiny", "lite", "standard"],
            "files": [{ "path": "m.gguf", "url": "https://example.com/m", "size": 1_100_000_000u64, "sha256": SHA }]
        });
        if !rec_tiers.is_empty() {
            m["explain_recommended_tiers"] = serde_json::json!(rec_tiers);
        }
        m
    }

    fn cat(models: Vec<serde_json::Value>) -> Catalog {
        let json = serde_json::json!({
            "schema": 2, "catalog_version": 1, "allowed_hosts": ["example.com"], "models": models
        })
        .to_string();
        let (c, w) = Catalog::parse(&json, NetPolicy::default()).unwrap();
        assert!(w.is_empty(), "{w:?}");
        c
    }

    struct World {
        catalog: Catalog,
        installed: HashSet<String>,
        blocked: HashSet<String>,
    }

    impl World {
        fn new(models: Vec<serde_json::Value>, installed: &[&str]) -> Self {
            Self {
                catalog: cat(models),
                installed: installed.iter().map(|s| s.to_string()).collect(),
                blocked: HashSet::new(),
            }
        }
        fn run(
            &self,
            t: Option<&str>,
            choice: &str,
            tier: Tier,
            ram: u64,
            local: bool,
        ) -> ExplainSupport {
            let installed = |id: &str| self.installed.contains(id);
            let blocked = |m: &ModelEntry| Blocked {
                reasons: if self.blocked.contains(&m.id) {
                    vec![BlockReason::Ram {
                        required_mb: m.ram_required_mb,
                        available_mb: ram,
                    }]
                } else {
                    vec![]
                },
                ..Default::default()
            };
            resolve(&Inputs {
                catalog: &self.catalog,
                tier,
                ram_mb: ram,
                translate: t.and_then(|id| self.catalog.get(id)),
                choice,
                translate_local: local,
                installed: &installed,
                blocked: &blocked,
            })
        }
    }

    fn hy() -> serde_json::Value {
        model("hy", 1800, &["translate"], &[])
    }

    #[test]
    fn ac_045_09_auto_with_explaining_translate_model_is_shared() {
        let w = World::new(
            vec![model("q4", 3500, &["translate", "explain"], &[])],
            &["q4"],
        );
        let s = w.run(Some("q4"), AUTO, Tier::Standard, 16384, true);
        assert!(s.available);
        assert_eq!(s.model.as_deref(), Some("q4"));
        assert_eq!(s.mode, Some(RunMode::Shared));
    }

    #[test]
    fn ac_045_10_auto_prefers_recommended_then_small_then_id() {
        let both = &["translate", "explain"];
        // A recommended for lite, B smaller but not recommended.
        let w = World::new(
            vec![
                hy(),
                model("a", 2600, both, &["lite"]),
                model("b", 2000, both, &[]),
            ],
            &["hy", "a", "b"],
        );
        assert_eq!(
            w.run(Some("hy"), AUTO, Tier::Lite, 8192, true)
                .model
                .as_deref(),
            Some("a")
        );
        // Only B and C, same size: id order.
        let w = World::new(
            vec![
                hy(),
                model("c", 2000, both, &[]),
                model("b", 2000, both, &[]),
            ],
            &["hy", "b", "c"],
        );
        assert_eq!(
            w.run(Some("hy"), AUTO, Tier::Lite, 8192, true)
                .model
                .as_deref(),
            Some("b")
        );
        // A model that cannot explain is skipped, a blocked one too.
        let mut w = World::new(
            vec![
                hy(),
                model("a", 2600, both, &["lite"]),
                model("b", 2000, both, &[]),
            ],
            &["hy", "a", "b"],
        );
        w.blocked.insert("a".into());
        assert_eq!(
            w.run(Some("hy"), AUTO, Tier::Lite, 8192, true)
                .model
                .as_deref(),
            Some("b")
        );
    }

    #[test]
    fn ac_045_11_translate_only_carries_the_suggestion() {
        let both = &["translate", "explain"];
        let mut w = World::new(vec![hy(), model("q", 2600, both, &["lite"])], &["hy"]);
        let s = w.run(Some("hy"), AUTO, Tier::Lite, 8192, true);
        assert!(!s.available);
        assert_eq!(s.reason, Some(Reason::TranslateOnly));
        assert_eq!(s.translate_model.as_deref(), Some("hy"));
        let sug = s.suggest.expect("suggest");
        assert_eq!((sug.id.as_str(), sug.installed), ("q", false));
        assert_eq!(sug.size_bytes, 1_100_000_000);
        // Blocked suggestion → null.
        w.blocked.insert("q".into());
        assert_eq!(
            w.run(Some("hy"), AUTO, Tier::Lite, 8192, true).suggest,
            None
        );
        // No recommendation in the catalog → null.
        let w = World::new(vec![hy(), model("q", 2600, both, &[])], &["hy"]);
        assert_eq!(
            w.run(Some("hy"), AUTO, Tier::Lite, 8192, true).suggest,
            None
        );
    }

    #[test]
    fn ac_045_16_no_model_at_all() {
        let w = World::new(
            vec![hy(), model("q", 2600, &["translate", "explain"], &["lite"])],
            &[],
        );
        let s = w.run(None, AUTO, Tier::Lite, 8192, true);
        assert_eq!(s.reason, Some(Reason::NoModel));
        assert!(!s.available);
        assert_eq!(s.suggest.map(|x| x.id), Some("q".to_string()));
    }

    #[test]
    fn ac_045_12_none_disables() {
        let w = World::new(
            vec![model("q", 2600, &["translate", "explain"], &[])],
            &["q"],
        );
        let s = w.run(Some("q"), NONE, Tier::Lite, 8192, true);
        assert!(!s.available);
        assert_eq!(s.reason, Some(Reason::Disabled));
    }

    #[test]
    fn ac_045_14_chosen_blocked_model_is_not_replaced() {
        let both = &["translate", "explain"];
        let mut w = World::new(
            vec![
                hy(),
                model("x", 5000, both, &[]),
                model("y", 2000, both, &[]),
            ],
            &["hy", "x", "y"],
        );
        w.blocked.insert("x".into());
        let s = w.run(Some("hy"), "x", Tier::Lite, 4096, true);
        assert!(!s.available);
        assert_eq!(s.reason, Some(Reason::Blocked));
        assert_eq!(s.model.as_deref(), Some("x"));
        assert!(!s.blocked_reasons.is_empty());
    }

    #[test]
    fn ac_045_15_remote_translate_resolves_with_the_local_model_and_runs_concurrently() {
        let both = &["translate", "explain"];
        let w = World::new(vec![hy(), model("q", 2600, both, &["lite"])], &["hy", "q"]);
        // Tiny RAM would force a swap if T ran here.
        let s = w.run(Some("hy"), AUTO, Tier::Tiny, 4096, false);
        assert_eq!(s.model.as_deref(), Some("q"));
        assert_eq!(s.mode, Some(RunMode::Concurrent));
        let s = w.run(Some("hy"), AUTO, Tier::Tiny, 4096, true);
        assert_eq!(s.mode, Some(RunMode::Swap));
    }

    #[test]
    fn ac_045_18_run_mode_thresholds() {
        let p = HardwarePolicy::default();
        assert_eq!(p.ram_headroom_mb, 1024);
        let got: Vec<RunMode> = [4096, 5423, 5424, 6144, 8192]
            .iter()
            .map(|&ram| run_mode(Some(("hy", 1800)), ("q", 2600), ram, &p))
            .collect();
        use RunMode::*;
        assert_eq!(got, [Swap, Swap, Concurrent, Concurrent, Concurrent]);
        assert_eq!(run_mode(Some(("q", 2600)), ("q", 2600), 4096, &p), Shared);
        assert_eq!(run_mode(None, ("q", 2600), 4096, &p), Concurrent);
    }

    #[test]
    fn ac_045_30_unload_limit_is_five_minutes_at_most_and_three_on_battery_saver() {
        let mins = |v, s| explain_unload_limit(v, s).as_secs() / 60;
        let off: Vec<u64> = [0, 3, 5, 10, 30, 60]
            .iter()
            .map(|&v| mins(v, false))
            .collect();
        assert_eq!(off, [5, 3, 5, 5, 5, 5]);
        let on: Vec<u64> = [0, 3, 5, 10, 30, 60]
            .iter()
            .map(|&v| mins(v, true))
            .collect();
        assert_eq!(on, [3, 3, 3, 3, 3, 3]);
    }

    #[test]
    fn nfr_045_01_resolve_is_fast_on_a_15_model_catalog() {
        let both = &["translate", "explain"];
        let models: Vec<_> = (0..15)
            .map(|n| model(&format!("m{n:02}"), 2000 + n, both, &[]))
            .collect();
        let ids: Vec<String> = (0..15).map(|n| format!("m{n:02}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let w = World::new(models, &refs);
        let t0 = std::time::Instant::now();
        for _ in 0..100 {
            let _ = w.run(Some("m00"), AUTO, Tier::Lite, 8192, true);
        }
        assert!(t0.elapsed() / 100 < Duration::from_millis(20));
    }
}
