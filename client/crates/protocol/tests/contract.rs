//! SPEC-024 §4.3 — test hợp đồng giao thức. File này giống hệt ở `client/crates/protocol/tests/` và
//! `server/crates/protocol/tests/`; cả hai bên đọc cùng một bộ mẫu trong `contract/` (giống nhau từng byte).

use std::path::PathBuf;

use flashtrans_protocol::{
    CatalogSigner, ContentManifest, ModelCatalog, ReleaseNote, SignedCatalog, UpdateManifest,
    VersionPolicy, parse_trusted_keys, sign_manifest, verify_signed,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

fn contract() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contract")
}

fn read(rel: &str) -> String {
    let p = contract().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Vị trí byte khác nhau đầu tiên + 40 ký tự quanh đó.
fn first_diff(a: &str, b: &str) -> String {
    let pos = a
        .bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let around = |s: &str| {
        let from = s.floor_char_boundary(pos.saturating_sub(20));
        let to = s.floor_char_boundary((pos + 20).min(s.len()));
        s[from..to].to_string()
    };
    format!(
        "khác nhau ở byte {pos}: mẫu «{}» ≠ kết quả «{}»",
        around(a),
        around(b)
    )
}

fn round_trip<T: DeserializeOwned + Serialize>(file: &str) {
    let text = read(file);
    let value: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
    let again = serde_json::to_string(&value).unwrap();
    assert!(text == again, "{file} {}", first_diff(&text, &again));
}

struct Key {
    seed: [u8; 32],
    key_id: String,
}

fn key() -> Key {
    use base64::Engine;
    let v: serde_json::Value = serde_json::from_str(&read("keys/test-ed25519.json")).unwrap();
    let seed = base64::engine::general_purpose::STANDARD
        .decode(v["seed_b64"].as_str().unwrap())
        .unwrap();
    Key {
        seed: seed.try_into().unwrap(),
        key_id: v["key_id"].as_str().unwrap().to_string(),
    }
}

#[test]
fn ac_024_23_samples_round_trip_byte_for_byte() {
    round_trip::<VersionPolicy>("protocol/version-policy.json");
    round_trip::<ReleaseNote>("protocol/release-note.json");
    round_trip::<UpdateManifest>("protocol/update-manifest.json");
    round_trip::<SignedCatalog>("protocol/signed-catalog.json");
    round_trip::<ModelCatalog>("protocol/signed-catalog.payload.json");
    round_trip::<ContentManifest>("protocol/content-manifest.json");
    round_trip::<SignedCatalog>("contentpack/out/manifest.json");
}

#[test]
fn ac_024_23_a_changed_sample_reports_the_first_difference() {
    let text = read("protocol/version-policy.json");
    let changed = text.replacen("0.1.0", "0.1.1", 1);
    let value: VersionPolicy = serde_json::from_str(&changed).unwrap();
    let again = serde_json::to_string(&value).unwrap();
    assert_eq!(again, changed); // sửa hợp lệ vẫn khứ hồi được ...
    assert_ne!(text, again); // ... nhưng không còn trùng mẫu gốc,
    let msg = first_diff(&text, &again);
    assert!(msg.contains("byte") && msg.contains("0.1.0")); // và lỗi chỉ đúng chỗ khác.
}

#[test]
fn ac_024_24_signatures_match_the_samples() {
    let k = key();
    let signer = CatalogSigner::from_seed(k.key_id.clone(), &k.seed);

    let payload = read("protocol/signed-catalog.payload.json");
    let signed = signer.sign(payload.as_bytes());
    assert_eq!(signed.signature, read("protocol/signed-catalog.sig"));
    let env: SignedCatalog = serde_json::from_str(&read("protocol/signed-catalog.json")).unwrap();
    assert_eq!(
        serde_json::to_string(&signed).unwrap(),
        serde_json::to_string(&env).unwrap()
    );
    let catalog: ModelCatalog = serde_json::from_str(&payload).unwrap();
    assert_eq!(signer.sign_catalog(&catalog), env);

    let manifest: ContentManifest =
        serde_json::from_str(&read("protocol/content-manifest.json")).unwrap();
    assert_eq!(
        sign_manifest(&signer, &manifest).signature,
        read("protocol/content-manifest.sig")
    );
    let out: SignedCatalog = serde_json::from_str(&read("contentpack/out/manifest.json")).unwrap();
    assert_eq!(out.signature, read("contentpack/out/manifest.sig"));
}

#[test]
fn ac_024_25_verify_accepts_the_original_and_rejects_a_changed_byte() {
    let k = key();
    let signer = CatalogSigner::from_seed(k.key_id.clone(), &k.seed);
    let trusted = vec![signer.trusted_key()];

    let env: SignedCatalog = serde_json::from_str(&read("protocol/signed-catalog.json")).unwrap();
    assert!(verify_signed(&env, &trusted).is_ok());
    let mut bad = env.clone();
    let mut payload = bad.payload.into_bytes();
    payload[10] = if payload[10] == b'A' { b'B' } else { b'A' };
    bad.payload = String::from_utf8(payload).unwrap();
    assert!(verify_signed(&bad, &trusted).is_err());
    let mut bad_sig = env.clone();
    let mut sig = bad_sig.signature.into_bytes();
    sig[3] = if sig[3] == b'A' { b'B' } else { b'A' };
    bad_sig.signature = String::from_utf8(sig).unwrap();
    assert!(verify_signed(&bad_sig, &trusted).is_err());

    let pubkey = signer.trusted_key().key;
    let spec = format!("{}:{}", k.key_id, read_pub());
    assert_eq!(parse_trusted_keys(&spec).unwrap()[0].key, pubkey);
    let out = std::fs::read(contract().join("contentpack/out/manifest.json")).unwrap();
    assert!(flashtrans_protocol::verify_manifest(&out, &trusted).is_ok());
    let mut tampered = out.clone();
    let at = tampered.iter().position(|b| *b == b':').unwrap() + 20;
    tampered[at] ^= 1;
    assert!(flashtrans_protocol::verify_manifest(&tampered, &trusted).is_err());
}

fn read_pub() -> String {
    let v: serde_json::Value = serde_json::from_str(&read("keys/test-ed25519.json")).unwrap();
    v["public_b64"].as_str().unwrap().to_string()
}

#[test]
fn ac_026_07_ac_026_51_catalog_sample_carries_hardware_policy_and_new_model_fields() {
    let catalog: ModelCatalog =
        serde_json::from_str(&read("protocol/signed-catalog.payload.json")).unwrap();
    let p = catalog
        .hardware_policy
        .clone()
        .expect("hardware_policy in sample");
    assert_eq!(p.tier_max_ram_mb["plus"], 32768);
    assert_eq!(p.ram_headroom_mb, 2048);
    assert_eq!(p.slow_ram_ratio, 0.5);
    assert_eq!(p.slow_min_physical_cores, 4);
    assert_eq!(p.required_cpu_features["aarch64"], vec!["neon".to_string()]);
    assert_eq!(
        p.slow_without_cpu_features["x86_64"],
        vec!["avx2".to_string()]
    );
    assert_eq!(p.disk_margin_ratio, 1.1);
    assert_eq!(p.disk_margin_mb, 200);
    assert!(p.validate().is_empty());
    let m = &catalog.models[0];
    for k in [
        "tiers",
        "recommended_tiers",
        "evaluated",
        "prompt_family",
        "min_app_version",
    ] {
        assert!(m.extra.contains_key(k), "model field {k}");
    }
    assert!(flashtrans_protocol::validate_catalog(&catalog).is_ok());
}

#[test]
fn ac_045_07_catalog_sample_carries_capabilities_and_explain_tiers() {
    let catalog: ModelCatalog =
        serde_json::from_str(&read("protocol/signed-catalog.payload.json")).unwrap();
    let m = &catalog.models[0];
    assert_eq!(
        m.extra["capabilities"],
        serde_json::json!(["translate", "explain"])
    );
    assert_eq!(
        m.extra["explain_recommended_tiers"],
        serde_json::json!(["standard"])
    );
    assert!(flashtrans_protocol::validate_catalog(&catalog).is_ok());
}

#[test]
fn ac_056_72_online_catalog_sample_is_schema_3_with_kind_and_signed() {
    let k = key();
    let signer = CatalogSigner::from_seed(k.key_id.clone(), &k.seed);
    let online = read("protocol/model-catalog-online.payload.json");
    assert!(online.starts_with("{\"schema\":3,\"kind\":\"model-catalog\","));
    // Same catalog as the schema 2 sample once `kind` is taken out.
    let back = online.replacen("\"schema\":3,\"kind\":\"model-catalog\"", "\"schema\":2", 1);
    assert_eq!(back, read("protocol/signed-catalog.payload.json"));
    let signed = signer.sign(online.as_bytes());
    assert_eq!(signed.signature, read("protocol/model-catalog-online.sig"));
    let env: SignedCatalog =
        serde_json::from_str(&read("protocol/model-catalog-online.json")).unwrap();
    assert_eq!(env, signed);
    assert!(verify_signed(&env, &[signer.trusted_key()]).is_ok());
}
