//! Dictionary pack helpers shared by the app (apply) and the publisher
//! (build deltas): the content hash, SQLite session changesets, tar.zst
//! archives and a few file utilities (SPEC-015 §6).
//!
//! A pack is a directory: `dict.sqlite` + `unidic/` + `LICENSES/`.

mod archive;
mod delta;
mod hash;

pub use archive::{
    copy_zst, link_or_copy_tree, pack_tar_zst, unpack_tar_zst, unzstd_file, zstd_file,
};
pub use delta::{apply_changeset, make_changeset, rebuild_fts};
pub use hash::{aux_hash, content_hash, sha256_bytes, sha256_file};

pub const DB_FILE: &str = "dict.sqlite";

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// Hash / schema / conflict problem: the data does not fit this pack.
    #[error("{0}")]
    Mismatch(String),
}

pub type Result<T> = std::result::Result<T, PackError>;

/// `version` and `content_hash` stored in a pack's `meta` table.
pub fn read_meta(db: &rusqlite::Connection, key: &str) -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(db
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}
