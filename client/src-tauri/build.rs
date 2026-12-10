fn main() {
    link_clang_rt_on_macos();
    embed_release_notes();
    embed_release_keys();
    tauri_build::build()
}

/// SPEC-056 AC-056-29: the notes of every `client/releases/<version>.json` are embedded as one
/// `releases.json` (schema 1, plain text) used until a newer one is downloaded.
fn embed_release_notes() {
    use std::path::PathBuf;
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("..")
        .join("releases");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut releases: Vec<serde_json::Value> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(note) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            else {
                continue;
            };
            let items: Vec<serde_json::Value> = note["items"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|i| {
                            let kind = i.get("kind").or_else(|| i.get("type"));
                            serde_json::json!({
                                "kind": kind.cloned().unwrap_or_else(|| "improved".into()),
                                "text": i["text"],
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            releases.push(serde_json::json!({
                "version": note["version"],
                "date": note["date"],
                "items": items,
            }));
        }
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default()).join("releases.json");
    let json = serde_json::json!({"schema": 1, "releases": releases});
    let _ = std::fs::write(out, json.to_string());
}

/// The prebuilt ONNX Runtime (`ort`) static library contains CoreML objects that call
/// `___isPlatformVersionAtLeast` (an `@available` check) from clang's compiler-rt. rustc links with
/// `-nodefaultlibs`, so a release build (LTO + dead-strip) fails with "Undefined symbols" unless
/// compiler-rt is linked explicitly. Found while packaging (SPEC-022); harmless when absent.
fn link_clang_rt_on_macos() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let Ok(out) = std::process::Command::new("xcrun")
        .args(["clang", "-print-resource-dir"])
        .output()
    else {
        return;
    };
    let dir = std::path::Path::new(String::from_utf8_lossy(&out.stdout).trim()).join("lib/darwin");
    if dir.join("libclang_rt.osx.a").is_file() {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
}

/// SPEC-056: the PUBLIC catalog / content keys come from the committed `resources/release-keys.json`;
/// the env vars `FLASHTRANS_CATALOG_PUBKEYS` / `FLASHTRANS_CONTENT_PUBKEYS` only override them.
fn embed_release_keys() {
    let file = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("resources")
        .join("release-keys.json");
    println!("cargo:rerun-if-changed={}", file.display());
    let json: serde_json::Value = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    for (field, var) in [
        ("catalog", "FLASHTRANS_CATALOG_PUBKEYS"),
        ("content", "FLASHTRANS_CONTENT_PUBKEYS"),
    ] {
        println!("cargo:rerun-if-env-changed={var}");
        let overridden = std::env::var(var).is_ok_and(|v| !v.trim().is_empty());
        if overridden {
            continue;
        }
        if let Some(v) = json[field].as_str().filter(|v| !v.is_empty()) {
            println!("cargo:rustc-env={var}={v}");
        }
    }
}
