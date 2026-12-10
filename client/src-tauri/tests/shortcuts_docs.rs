//! SPEC-023 AC-023-50: the default shortcuts shown on the landing page
//! (`landing-page/src/data/shortcuts.json`, copied to `tests/fixtures/landing-shortcuts.json` — SPEC-024 — the only source of shortcut data for the site)
//! equal what the app really registers (`ShortcutSettings::default()`).

use std::path::PathBuf;

use flashtrans_ai_lib::settings::model::{ShortcutSettings, pinned_regions_default};
use flashtrans_ai_lib::settings::{PINNED_SLOTS, pinned_accelerator};
use serde_json::Value;

fn shortcuts_json() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/landing-shortcuts.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("shortcuts.json is valid JSON")
}

fn entry<'a>(doc: &'a Value, id: &str) -> &'a Value {
    doc["shortcuts"]
        .as_array()
        .expect("`shortcuts` is an array")
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("shortcuts.json has no entry `{id}`"))
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` is not a string in {v}"))
}

/// How the app shows an accelerator (mirrors `client/src/lib/shortcut-format.ts`):
/// `CmdOrCtrl+Shift+E` → `⌘⇧E` on macOS, `Ctrl+Shift+E` elsewhere.
fn display(accelerator: &str, mac: bool) -> String {
    let parts: Vec<&str> = accelerator
        .split('+')
        .map(|t| match (t, mac) {
            ("CmdOrCtrl", true) => "⌘",
            ("CmdOrCtrl", false) => "Ctrl",
            ("Shift", true) => "⇧",
            ("Alt", true) => "⌥",
            (other, _) => other,
        })
        .collect();
    parts.join(if mac { "" } else { "+" })
}

#[test]
fn ac_023_50_shortcuts_json_matches_rust_defaults_on_every_os() {
    let doc = shortcuts_json();

    // Exactly the three default shortcuts, nothing else.
    let mut ids: Vec<&str> = doc["shortcuts"]
        .as_array()
        .expect("`shortcuts` is an array")
        .iter()
        .map(|s| text(s, "id"))
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["pinned_regions", "select_region", "toggle_translate"]);

    // Accelerators equal the Rust defaults.
    let defaults = ShortcutSettings::default();
    let select = entry(&doc, "select_region");
    let toggle = entry(&doc, "toggle_translate");
    let pinned = entry(&doc, "pinned_regions");
    assert_eq!(text(select, "accelerator"), defaults.select_region);
    assert_eq!(text(toggle, "accelerator"), defaults.toggle_translate);
    // `CmdOrCtrl+Alt+1…9`: slot 1 to PINNED_SLOTS (AC-009-08).
    assert_eq!(
        text(pinned, "accelerator"),
        format!("{}…{PINNED_SLOTS}", pinned_accelerator(1))
    );
    assert_eq!(
        pinned_accelerator(PINNED_SLOTS),
        format!("CmdOrCtrl+Alt+{PINNED_SLOTS}")
    );

    // The display forms are what the app shows on macOS and on Windows / Linux.
    for s in [select, toggle, pinned] {
        let acc = text(s, "accelerator");
        assert_eq!(text(s, "mac"), display(acc, true), "mac form of {acc}");
        assert_eq!(text(s, "other"), display(acc, false), "other form of {acc}");
    }

    // Default on/off per OS, including `pinned_regions` off on Windows (AC-009-11).
    for (os, windows) in [("macos", false), ("windows", true), ("linux", false)] {
        assert_eq!(
            pinned["default"][os].as_bool(),
            Some(pinned_regions_default(windows)),
            "pinned_regions default on {os}"
        );
        // The two global shortcuts are registered on every OS.
        assert_eq!(
            select["default"][os].as_bool(),
            Some(true),
            "select_region on {os}"
        );
        assert_eq!(
            toggle["default"][os].as_bool(),
            Some(true),
            "toggle_translate on {os}"
        );
    }
    assert_eq!(
        pinned["default"].as_object().map(|o| o.len()),
        Some(3),
        "exactly macos / windows / linux"
    );

    // And the value the running build uses agrees with the entry of this OS.
    let this_os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    assert_eq!(
        pinned["default"][this_os].as_bool(),
        Some(defaults.pinned_regions)
    );
}
