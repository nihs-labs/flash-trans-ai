//! SPEC-024 AC-024-27 — the app verifies the server-signed sample manifest with the TEST key, applies the
//! sample delta to the sample snapshot and looks up sample words (`contract/contentpack/`).

use std::path::{Path, PathBuf};

use flashtrans_contentpack as cp;
use flashtrans_protocol::{CatalogSigner, ContentManifest, verify_manifest};

fn contract() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract")
}

fn json(rel: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(contract().join(rel)).unwrap()).unwrap()
}

fn hash_of(dir: &Path) -> String {
    let db = rusqlite::Connection::open(dir.join(cp::DB_FILE)).unwrap();
    cp::content_hash(&db).unwrap()
}

#[test]
fn ac_024_27_app_verifies_applies_the_delta_and_looks_up_sample_words() {
    use base64::Engine;
    let key = json("keys/test-ed25519.json");
    let seed: [u8; 32] = base64::engine::general_purpose::STANDARD
        .decode(key["seed_b64"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let trusted =
        vec![CatalogSigner::from_seed(key["key_id"].as_str().unwrap(), &seed).trusted_key()];

    // 1) the manifest verifies against the test key
    let bytes = std::fs::read(contract().join("contentpack/out/manifest.json")).unwrap();
    let manifest: ContentManifest = verify_manifest(&bytes, &trusted).expect("manifest verifies");
    let expected = json("contentpack/expected.json");
    assert_eq!(manifest.latest, expected["snapshot_v2"]["version"]);
    assert_eq!(
        manifest.content_hash,
        expected["snapshot_v2"]["content_hash"].as_str().unwrap()
    );
    let delta = &manifest.deltas[0];
    assert_eq!(delta.from, expected["delta"]["from"].as_str().unwrap());

    // 2) the files match the manifest (size + sha256), then unpack snapshot v1 and apply the delta
    let out = contract().join("contentpack/out");
    let delta_file = out.join(format!(
        "delta-{}-{}.changeset.zst",
        delta.from, manifest.latest
    ));
    assert_eq!(cp::sha256_file(&delta_file).unwrap(), delta.sha256);
    assert_eq!(std::fs::metadata(&delta_file).unwrap().len(), delta.size);
    let full = out.join(format!("full-{}.tar.zst", manifest.latest));
    assert_eq!(cp::sha256_file(&full).unwrap(), manifest.full.sha256);

    let tmp = tempfile::tempdir().unwrap();
    let pack = tmp.path().join("pack");
    cp::unpack_tar_zst(&out.join(format!("full-{}.tar.zst", delta.from)), &pack).unwrap();
    assert_eq!(
        hash_of(&pack),
        expected["snapshot_v1"]["content_hash"].as_str().unwrap()
    );
    let raw = tmp.path().join("delta.changeset");
    cp::unzstd_file(&delta_file, &raw).unwrap();
    cp::apply_changeset(&pack.join(cp::DB_FILE), &std::fs::read(&raw).unwrap()).unwrap();
    assert_eq!(hash_of(&pack), manifest.content_hash);
    assert_eq!(
        hash_of(&pack),
        expected["snapshot_v2"]["content_hash"].as_str().unwrap()
    );

    // 3) three sample words resolve to the expected entries
    let db = rusqlite::Connection::open(pack.join(cp::DB_FILE)).unwrap();
    let lookups = expected["lookups"].as_array().unwrap();
    assert_eq!(lookups.len(), 3);
    for w in lookups {
        let word = w["headword"].as_str().unwrap();
        assert!(["勉強", "日本語", "先生"].contains(&word));
        let (id, reading): (i64, String) = db
            .query_row(
                "SELECT id, reading FROM entries WHERE headword = ?1 ORDER BY id LIMIT 1",
                [word],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(id, w["id"].as_i64().unwrap(), "{word}");
        assert_eq!(reading, w["reading"].as_str().unwrap(), "{word}");
    }
}

/// SPEC-042 AC-042-51 / 52: the client copy of `rebuild_fts` rebuilds both
/// indexes to what the server's `dictbuild` produced, and the hash ignores them.
#[test]
fn ac_042_51_client_rebuild_fts_matches_the_server_built_indexes() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = tmp.path().join("pack");
    cp::unpack_tar_zst(
        &contract().join("contentpack/out/full-2026.11.0.tar.zst"),
        &pack,
    )
    .unwrap();
    let db = rusqlite::Connection::open(pack.join(cp::DB_FILE)).unwrap();
    let probe = |db: &rusqlite::Connection| -> Vec<(String, Vec<i64>)> {
        [
            ("vi_fts", "hoc tap"),
            ("vi_fts", "tieng nhat"),
            ("en_fts", "studying"),
            ("en_fts", "kanji"),
        ]
        .iter()
        .map(|(t, q)| {
            let mut st = db
                .prepare(&format!(
                    "SELECT entry_id FROM {t} WHERE {t} MATCH ?1 ORDER BY entry_id"
                ))
                .unwrap();
            let ids = st
                .query_map([q], |r| r.get(0))
                .unwrap()
                .map(|x| x.unwrap())
                .collect();
            (format!("{t}:{q}"), ids)
        })
        .collect()
    };
    let rows = |db: &rusqlite::Connection, t: &str| -> i64 {
        db.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
            .unwrap()
    };
    let before = probe(&db);
    let (vi, en) = (rows(&db, "vi_fts"), rows(&db, "en_fts"));
    assert!(before.iter().all(|(_, ids)| !ids.is_empty()), "{before:?}");
    let hash = cp::content_hash(&db).unwrap();
    db.execute_batch("DELETE FROM vi_fts; DELETE FROM en_fts;")
        .unwrap();
    assert_eq!(cp::content_hash(&db).unwrap(), hash);
    cp::rebuild_fts(&db).unwrap();
    assert_eq!((rows(&db, "vi_fts"), rows(&db, "en_fts")), (vi, en));
    assert_eq!(probe(&db), before);
    assert_eq!(cp::content_hash(&db).unwrap(), hash);
}
