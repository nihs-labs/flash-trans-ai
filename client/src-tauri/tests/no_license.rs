//! SPEC-055: the license system is gone from the Rust core (source / manifest level checks).

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}
fn handler_commands(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(i) = rest.find("generate_handler![") {
        let after = &rest[i + "generate_handler![".len()..];
        let end = after.find(']').expect("closing bracket");
        out.extend(
            after[..end]
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        );
        rest = &after[end..];
    }
    out
}
/// Joined at runtime so this file does not match the banned patterns itself.
fn old_id() -> String {
    ["com", "flashtrans", "ai"].join(".")
}
fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).expect("dir").flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn ac_055_01_catalog_has_no_requires_key() {
    let json: serde_json::Value =
        serde_json::from_str(&read("resources/model-catalog.json")).expect("json");
    let models = json["models"].as_array().expect("models");
    assert!(!models.is_empty());
    for m in models {
        assert!(
            m.get("requires").is_none(),
            "model {} still has requires",
            m["id"]
        );
        assert!(m.get("files").is_some() && m.get("id").is_some());
    }
}

#[test]
fn ac_055_10_no_license_or_device_commands_in_handler() {
    let cmds = handler_commands(&read("src/lib.rs"));
    // 122 commands before, the 7 license commands removed, `report_sanitize` added (SPEC-056), `app_distribution` added (SPEC-057), `ocr_open_language_settings` added (SPEC-003 §3.1).
    assert_eq!(cmds.len(), 122 - 7 + 1 + 1 + 1);
    let prefix = ["licen", "se_"].concat();
    for c in &cmds {
        let name = c.rsplit("::").next().expect("name");
        assert!(
            !name.starts_with(&prefix) && !name.starts_with("device_"),
            "{c}"
        );
    }
    assert!(
        cmds.iter().any(|c| c.ends_with("dict_license")),
        "dictionary command stays"
    );
}

#[test]
fn ac_055_11_no_license_error_code_or_toast() {
    let word = ["licen", "se"].concat();
    for rel in ["src/i18n/error.rs", "src/toast.rs", "src/models/error.rs"] {
        assert!(!read(rel).to_lowercase().contains(&word), "{rel}");
    }
}

#[test]
fn ac_055_20_identifier_and_service_names() {
    let conf: serde_json::Value = serde_json::from_str(&read("tauri.conf.json")).expect("json");
    assert_eq!(conf["identifier"], "io.github.nihs-labs.flashtransai");
    assert_eq!(conf["productName"], "FlashTransAI");
    assert!(read("src/sandbox/mod.rs").contains("\"io.github.nihs-labs.flashtransai.sidecar\""));
    assert!(read("src/net/secret.rs").contains("\"io.github.nihs-labs.flashtransai.proxy\""));
}

#[test]
fn ac_055_22_no_keyring_service_of_the_other_edition() {
    for rel in [
        "src/net/secret.rs",
        "src/sandbox/mod.rs",
        "src/lib.rs",
        "tauri.conf.json",
    ] {
        assert!(!read(rel).contains(&old_id()), "{rel}");
    }
}

#[test]
fn ac_055_21_ac_055_23_no_migration_or_legacy_cleanup() {
    let mut files = vec![];
    walk(&root().join("src"), &mut files);
    assert!(files.len() > 50);
    for f in files {
        let s = std::fs::read_to_string(&f).expect("read");
        assert!(
            !s.contains(&old_id()),
            "{} touches the other edition's data",
            f.display()
        );
        assert!(!s.contains("legacy_cleanup"), "{}", f.display());
    }
}

#[test]
fn ac_055_18_ac_055_19_no_license_route_in_sources() {
    let route = ["/v1/", "licen", "se"].concat();
    let hash = ["device", "_hash"].concat();
    let fp = ["device", "_fp"].concat();
    for rel in [
        "src/net/policy.rs",
        "src/net/pac.rs",
        "src/net/open.rs",
        "src/network_commands.rs",
        "src/lib.rs",
    ] {
        let s = read(rel);
        assert!(
            !s.contains(&route) && !s.contains(&hash) && !s.contains(&fp),
            "{rel}"
        );
    }
}

#[test]
fn ac_055_24_no_plan_gated_features() {
    for rel in [
        "src/dev_tools/mod.rs",
        "src/dev_tools/settings.rs",
        "src/dev_tools/commands.rs",
        "src/lib.rs",
    ] {
        let s = read(rel);
        assert!(
            !s.contains(&["has", "_feature"].concat()) && !s.contains(&["FEAT", "URE_"].concat()),
            "{rel}"
        );
        assert!(!s.contains("\"remote_ai\""), "{rel}");
    }
}

#[test]
fn ac_055_40_explainer_and_runner_have_no_license_reason() {
    let reason = ["licen", "se_required"].concat();
    for rel in [
        "src/models/explainer.rs",
        "src/pipeline/runner.rs",
        "src/pipeline_commands.rs",
    ] {
        assert!(!read(rel).contains(&reason), "{rel}");
    }
}
