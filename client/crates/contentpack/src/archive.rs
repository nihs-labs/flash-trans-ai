use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path};

use crate::{PackError, Result};

const LEVEL: i32 = 19;
/// Most bytes a pack archive or changeset may expand to (zstd-bomb guard).
const MAX_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;

/// zstd-compresses one file.
pub fn zstd_file(src: &Path, dst: &Path) -> Result<()> {
    let mut input = BufReader::new(File::open(src)?);
    let mut enc = zstd::Encoder::new(BufWriter::new(File::create(dst)?), LEVEL)?;
    std::io::copy(&mut input, &mut enc)?;
    enc.finish()?.flush()?;
    Ok(())
}

/// Same as [`zstd_file`] for bytes already in memory (changesets).
pub fn copy_zst(bytes: &[u8], dst: &Path) -> Result<()> {
    let mut enc = zstd::Encoder::new(BufWriter::new(File::create(dst)?), LEVEL)?;
    enc.write_all(bytes)?;
    enc.finish()?.flush()?;
    Ok(())
}

pub fn unzstd_file(src: &Path, dst: &Path) -> Result<()> {
    let dec = zstd::Decoder::new(BufReader::new(File::open(src)?))?;
    let mut dec = dec.take(MAX_UNPACKED);
    let mut out = BufWriter::new(File::create(dst)?);
    std::io::copy(&mut dec, &mut out)?;
    out.flush()?;
    Ok(())
}

/// Packs the directory `dir` into a `.tar.zst` (paths relative to `dir`).
pub fn pack_tar_zst(dir: &Path, out: &Path) -> Result<()> {
    let enc = zstd::Encoder::new(BufWriter::new(File::create(out)?), LEVEL)?;
    let mut tar = tar::Builder::new(enc);
    tar.mode(tar::HeaderMode::Deterministic);
    tar.follow_symlinks(false);
    tar.append_dir_all(".", dir)?;
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

/// Extracts a `.tar.zst` into the (new) directory `dest`. Only regular files
/// and directories with plain relative paths are accepted: a hostile archive
/// cannot write outside `dest` (the archive is also signed via its sha256).
pub fn unpack_tar_zst(file: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    let dec = zstd::Decoder::new(BufReader::new(File::open(file)?))?;
    let mut ar = tar::Archive::new(dec.take(MAX_UNPACKED));
    for entry in ar.entries()? {
        let mut entry = entry?;
        let ty = entry.header().entry_type();
        if !(ty == tar::EntryType::Regular || ty.is_dir()) {
            return Err(PackError::Mismatch(
                "unsupported entry in pack archive".into(),
            ));
        }
        let path = entry.path()?.into_owned();
        let safe = path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !safe {
            return Err(PackError::Mismatch(format!(
                "unsafe path in pack archive: {}",
                path.display()
            )));
        }
        entry.unpack_in(dest)?;
    }
    Ok(())
}

/// Copies the tree `src` to `dst`, hard-linking files (copying when the file
/// system refuses) except those whose top-level name is in `copy_always`
/// (they get a real copy because they will be modified).
pub fn link_or_copy_tree(src: &Path, dst: &Path, copy_always: &[&str]) -> Result<()> {
    fn rec(src: &Path, dst: &Path, copy_always: &[&str], top: bool) -> Result<()> {
        fs::create_dir_all(dst)?;
        for e in fs::read_dir(src)? {
            let e = e?;
            let name = e.file_name();
            let (from, to) = (e.path(), dst.join(&name));
            let ty = e.file_type()?;
            if ty.is_dir() {
                rec(&from, &to, copy_always, false)?;
            } else if ty.is_file() {
                let force = top && copy_always.contains(&name.to_string_lossy().as_ref());
                if force || fs::hard_link(&from, &to).is_err() {
                    fs::copy(&from, &to)?;
                }
            }
        }
        Ok(())
    }
    rec(src, dst, copy_always, true)
}
