//! Reduced copy of the server's publisher (`server/tools/contentpub`: `publish` + `testkit`) for the
//! app's sync tests (SPEC-024 Q2 fallback): the app no longer depends on `contentpub` / `dictbuild`.
//! Its output format is pinned against the server's by `tests/contract_contentpack.rs`.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use flashtrans_contentpack as cp;
use flashtrans_protocol::{
    CatalogSigner, ContentDelta, ContentFile, ContentManifest, MAX_DELTA_PERCENT, MAX_DELTAS,
    sign_manifest,
};
use rusqlite::Connection;

pub const CHANNEL: &str = "dictionary";

/// Records a release in the project database (the server's admin API).
pub trait Registry {
    fn register(&self, manifest: &ContentManifest) -> Result<()>;
}

/// Where release files go.
pub trait Storage {
    fn put(&self, key: &str, file: &Path) -> Result<()>;
}

/// Copies files below a directory.
pub struct DirStorage(pub PathBuf);

impl Storage for DirStorage {
    fn put(&self, key: &str, file: &Path) -> Result<()> {
        let dst = self.0.join(key);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(file, &dst).with_context(|| format!("copy {key}"))?;
        Ok(())
    }
}

pub struct PublishOptions<'a> {
    /// The finished pack to publish.
    pub pack: &'a Path,
    /// Packs of earlier versions (newest first, at most [`MAX_DELTAS`]).
    pub previous: &'a [PathBuf],
    /// Public base URL of the content root, e.g. `https://content.example.com`.
    pub base_url: &'a str,
    pub min_app_version: &'a str,
    pub published_at: &'a str,
    /// Scratch directory for the generated files.
    pub work: &'a Path,
}

pub struct Published {
    pub manifest: ContentManifest,
    pub signed: String,
    /// Files in the order they were stored; the manifest is last.
    pub stored: Vec<String>,
}

struct PackInfo {
    version: String,
    content_hash: String,
    aux_hash: String,
}

fn info(dir: &Path) -> Result<PackInfo> {
    let db = Connection::open_with_flags(
        dir.join(cp::DB_FILE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .with_context(|| format!("mở gói {}", dir.display()))?;
    let version = cp::read_meta(&db, "version")?.context("gói thiếu meta.version")?;
    let content_hash =
        cp::read_meta(&db, "content_hash")?.context("gói thiếu meta.content_hash")?;
    // Never trust the stored value blindly: the pack must be what it claims.
    let actual = cp::content_hash(&db)?;
    if actual != content_hash {
        bail!("gói {version}: content_hash trong meta không khớp dữ liệu");
    }
    Ok(PackInfo {
        version,
        content_hash,
        aux_hash: cp::aux_hash(dir)?,
    })
}

fn artifact(path: &Path, base: &str, key: &str) -> Result<(String, u64, String)> {
    let size = fs::metadata(path)?.len();
    Ok((format!("{base}/{key}"), size, cp::sha256_file(path)?))
}

/// Builds the files and the signed manifest, registers the release, then
/// stores everything (manifest last).
pub fn publish(
    opts: &PublishOptions,
    signer: &CatalogSigner,
    registry: &dyn Registry,
    storage: &dyn Storage,
) -> Result<Published> {
    let new = info(opts.pack)?;
    fs::create_dir_all(opts.work)?;
    let base = format!("{}/content/{CHANNEL}", opts.base_url.trim_end_matches('/'));
    let key_dir = format!("content/{CHANNEL}");
    let mut files: Vec<(String, PathBuf)> = Vec::new();

    let full_key = format!("full-{}.tar.zst", new.version);
    let full_path = opts.work.join(&full_key);
    cp::pack_tar_zst(opts.pack, &full_path)?;
    let (url, size, sha256) = artifact(&full_path, &base, &full_key)?;
    let full = ContentFile { url, size, sha256 };
    files.push((format!("{key_dir}/{full_key}"), full_path));

    // Deltas: only when the pack files a changeset cannot carry are unchanged,
    // and only when they are small enough to be worth it (AC-015-09).
    let mut deltas = Vec::new();
    for prev_dir in opts.previous.iter().take(MAX_DELTAS) {
        let prev = info(prev_dir)?;
        if prev.version == new.version || prev.aux_hash != new.aux_hash {
            continue;
        }
        let Ok(changeset) =
            cp::make_changeset(&prev_dir.join(cp::DB_FILE), &opts.pack.join(cp::DB_FILE))
        else {
            continue; // schema changed: clients download the full pack
        };
        let key = format!("delta-{}-{}.changeset.zst", prev.version, new.version);
        let path = opts.work.join(&key);
        cp::copy_zst(&changeset, &path)?;
        let (url, size, sha256) = artifact(&path, &base, &key)?;
        if size.saturating_mul(100) > full.size * MAX_DELTA_PERCENT {
            continue;
        }
        deltas.push(ContentDelta {
            from: prev.version,
            url,
            size,
            sha256,
        });
        files.push((format!("{key_dir}/{key}"), path));
    }

    let manifest = ContentManifest {
        channel: CHANNEL.into(),
        latest: new.version.clone(),
        content_hash: new.content_hash,
        aux_hash: new.aux_hash,
        full,
        deltas,
        min_app_version: opts.min_app_version.into(),
        published_at: opts.published_at.into(),
    };
    let signed = serde_json::to_string(&sign_manifest(signer, &manifest))?;
    let manifest_path = opts.work.join("manifest.json");
    fs::write(&manifest_path, &signed)?;

    // 1) the database record, 2) the files, 3) the manifest — last.
    registry.register(&manifest)?;
    let mut stored = Vec::new();
    for (key, path) in &files {
        storage.put(key, path)?;
        stored.push(key.clone());
    }
    let manifest_key = format!("{key_dir}/manifest.json");
    storage.put(&manifest_key, &manifest_path)?;
    stored.push(manifest_key);
    Ok(Published {
        manifest,
        signed,
        stored,
    })
}

/// Helpers for tests (here and in the app): derive a second pack version from
/// a pack directory with real data differences, so changesets are genuine.
pub mod testkit {
    use super::*;

    /// Copies `src` to `dst` (hard-linking `unidic/` and `LICENSES/`), adds one
    /// word, and stamps the new `version` and `content_hash`.
    pub fn derive_pack(src: &Path, dst: &Path, version: &str) -> Result<()> {
        derive_pack_n(src, dst, version, 1)
    }

    /// Like [`derive_pack`], adding the `n`-th extra word (id `9_999_000 + n`),
    /// so a chain of versions can each add one word.
    pub fn derive_pack_n(src: &Path, dst: &Path, version: &str, n: u32) -> Result<()> {
        cp::link_or_copy_tree(src, dst, &[cp::DB_FILE])?;
        let db = Connection::open(dst.join(cp::DB_FILE))?;
        let id = 9_999_000 + i64::from(n);
        let word = format!(
            "新語{}",
            ["", "一", "二", "三", "四", "五"][(n as usize) % 6]
        );
        db.execute(
            "INSERT INTO entries VALUES (?1, ?2, 'しんご', 0, 100)",
            rusqlite::params![id, word],
        )?;
        db.execute(
            "INSERT INTO senses VALUES (?1, 0, '[]', '[]', '[\"new word\"]')",
            [id],
        )?;
        db.execute(
            "INSERT INTO vi_senses VALUES (?1, 0, 'từ mới', '', 'https://vi.wiktionary.org/wiki/x')",
            [id],
        )?;
        db.execute("INSERT INTO keys VALUES ('しんご', ?1, 100, 0)", [id])?;
        // SPEC-042: a machine-translated meaning rides along (searchable after the delta).
        db.execute(
            "INSERT INTO mt_senses VALUES (?1, 0, 'nghĩa dịch máy mới')",
            [id],
        )?;
        cp::rebuild_fts(&db)?;
        db.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'version'",
            [version],
        )?;
        let hash = cp::content_hash(&db)?;
        db.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'content_hash'",
            [hash],
        )?;
        Ok(())
    }

    /// Like [`derive_pack`] but also changes a file the delta cannot carry.
    pub fn derive_pack_with_new_unidic(src: &Path, dst: &Path, version: &str) -> Result<()> {
        derive_pack(src, dst, version)?;
        fs::write(dst.join("unidic").join("extra.bin"), b"new dictionary part")?;
        Ok(())
    }

    /// Like [`derive_pack`] but the new pack is much smaller than the old one
    /// (most entries removed): the delta from the old pack is bigger than
    /// half of the new full pack.
    pub fn derive_shrunk_pack(src: &Path, dst: &Path, version: &str) -> Result<()> {
        derive_pack(src, dst, version)?;
        let db = Connection::open(dst.join(cp::DB_FILE))?;
        db.execute_batch(
            "DELETE FROM entry_examples; DELETE FROM kanji_words; DELETE FROM strokes;
             DELETE FROM kanji; DELETE FROM examples; DELETE FROM forms;
             DELETE FROM keys; DELETE FROM senses WHERE entry_id < 9999001;
             DELETE FROM vi_senses WHERE entry_id < 9999001;
             DELETE FROM entries WHERE id < 9999001;",
        )?;
        cp::rebuild_fts(&db)?;
        let hash = cp::content_hash(&db)?;
        db.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'content_hash'",
            [hash],
        )?;
        db.execute_batch("VACUUM")?;
        Ok(())
    }
}
