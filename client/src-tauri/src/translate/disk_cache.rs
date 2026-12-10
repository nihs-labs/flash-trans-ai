//! Translation memory on disk (SPEC-037 part A, ADR-016).
//!
//! Tier 2 behind the in-RAM LRU of the engine. Nothing readable is stored:
//! the lookup id is an HMAC-SHA-256 of the canonical key, the translation is
//! sealed with XChaCha20-Poly1305. One OS thread (`tcache`) owns the SQLite
//! connection; callers never wait on it for longer than [`GET_TIMEOUT`], and
//! writes never sit on the translation path. Every failure is a miss, never an
//! error for the caller. No timer: the sweep runs when the database is opened
//! and after every [`SWEEP_EVERY`] writes.

use std::collections::{HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use zeroize::Zeroize;

use chacha20poly1305::aead::{Aead, Generate, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use sha2::Sha256;
use tokio::sync::oneshot;

use crate::lang::Lang;

#[cfg(windows)]
mod win;

#[cfg(test)]
pub(crate) mod tests;

/// Hand-kept part of the prompt key: raise it for a change that the source
/// hash below cannot see (e.g. a different llama.cpp template).
pub const PROMPT_VERSION: u32 = 1;

/// FNV-1a over `bytes` (`const`, so it can hash the prompt sources at build time).
pub const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    h
}

/// The prompt part of a key: `version` and the hash of every source that decides
/// what a model returns (SPEC-037 Q2).
pub const fn prompt_key(version: u32, sources: &[&[u8]]) -> u64 {
    let mut h = (version as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut i = 0;
    while i < sources.len() {
        h = fnv1a(sources[i]) ^ h.rotate_left(17);
        i += 1;
    }
    h
}

/// Changes by itself when `prompt.rs` or `postprocess.rs` change, so old entries
/// stop matching; no file has to be edited (the eval results are tied to a hash of `prompt.rs`).
pub const PROMPT_KEY: u64 = prompt_key(
    PROMPT_VERSION,
    &[
        include_bytes!("prompt.rs"),
        include_bytes!("postprocess.rs"),
    ],
);

pub const DIR_NAME: &str = "translation-cache";
const DB_FILE: &str = "cache.db";
const KEY_FILE: &str = "key";
const SCHEMA_VERSION: u32 = 1;

/// 20 MiB: size of `cache.db` + `cache.db-wal` that triggers a sweep.
pub const LIMIT: u64 = 20 * 1024 * 1024;
/// A sweep frees space down to this.
pub const TARGET: u64 = 18 * 1024 * 1024;
/// Entries unused for this long are dropped (30 days).
pub const TTL_SECS: i64 = 30 * 24 * 3600;
/// `last_used` is only rewritten when it is older than this (AC-037-44).
const TOUCH_AFTER_SECS: i64 = 3600;
/// A `last_used` this far ahead of the clock means the clock went back.
const FUTURE_SLACK_SECS: i64 = 24 * 3600;
pub const SWEEP_EVERY: u32 = 64;
pub const MAX_QUEUE_CMDS: usize = 256;
pub const MAX_QUEUE_BYTES: usize = 256 * 1024;
const MAX_PENDING_GETS: usize = 64;
/// Longer translations stay in RAM only (AC-037-14).
pub const MAX_VALUE_BYTES: usize = 16 * 1024;
/// How long the engine waits for the disk before it calls the model.
pub const GET_TIMEOUT: Duration = Duration::from_millis(20);
const MAX_WRITE_FAILURES: u32 = 3;
/// Longest a caller waits for `flush` / `clear` on the `tcache` thread.
const CTRL_TIMEOUT: Duration = Duration::from_secs(10);

pub type Id = [u8; 32];

/// A sealed translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blob {
    pub nonce: Vec<u8>,
    pub ct: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    /// The disk is full.
    Full,
    Io,
    /// Another connection holds the database: not a fault of this cache.
    Busy,
}

/// What the Settings page shows (`tcache_stats().state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheState {
    Ok,
    Off,
    Unavailable,
    Remote,
}

pub trait Clock: Send + Sync {
    /// Seconds since the Unix epoch.
    fn now(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default()
    }
}

/// Logs a status code (never a path or any text) at most once per code and
/// session (SPEC-037 §6.2).
pub struct CodeLog {
    seen: Mutex<HashSet<&'static str>>,
    sink: Box<dyn Fn(&'static str) + Send + Sync>,
}

impl CodeLog {
    pub fn new(sink: impl Fn(&'static str) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(HashSet::new()),
            sink: Box::new(sink),
        })
    }

    pub fn stderr() -> Arc<Self> {
        Self::new(|code| eprintln!("[tcache] {code}"))
    }

    pub fn log(&self, code: &'static str) {
        let first = self
            .seen
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(code);
        if first {
            (self.sink)(code);
        }
    }
}

/// The part of the store the vault talks to. Implemented by [`SqliteStore`]
/// and by counting / slow fakes in tests.
pub trait DiskStore: Send + Sync {
    /// Starts a lookup; the answer comes on the channel. Never blocks.
    fn get(&self, id: Id) -> oneshot::Receiver<Option<Blob>>;
    /// Queues a write made under `generation` (see [`DiskStore::generation`]).
    /// Never blocks; a full queue, or a clear since `generation`, drops the write.
    fn put(&self, id: Id, blob: Blob, generation: u64) -> Result<(), StoreError>;
    /// Raised by every `clear`: a write prepared before it must not land after it.
    fn generation(&self) -> u64;
    fn delete(&self, id: Id);
    /// Drops every queued command, closes the database and removes its files.
    /// Blocks until done.
    fn clear(&self);
    /// Size of `cache.db` + `cache.db-wal` on disk.
    fn bytes(&self) -> u64;
    /// `false` once the store gave up for this session.
    fn available(&self) -> bool;
    /// Blocks until every command queued before the call has been run.
    fn flush(&self);
}

// ------------------------------------------------------------ canonical key

/// Everything a translation depends on (SPEC-037 §4 "Khoá chuẩn hoá").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryKey {
    /// Whitespace-normalised source text.
    pub text: String,
    pub source: Lang,
    pub target: Lang,
    /// `local:<model id>`.
    pub engine: String,
    pub model_sha256: String,
    /// [`PROMPT_KEY`].
    pub prompt_version: u64,
    /// Empty for model families that ignore the user context.
    pub context: String,
    pub glossary_version: u64,
}

impl EntryKey {
    /// Version byte, then every field with a big-endian `u32` length prefix.
    pub fn canonical(&self) -> Vec<u8> {
        let mut out = vec![0x01u8];
        let mut field = |bytes: &[u8]| {
            out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            out.extend_from_slice(bytes);
        };
        field(self.text.as_bytes());
        field(self.source.code().as_bytes());
        field(self.target.code().as_bytes());
        field(self.engine.as_bytes());
        field(self.model_sha256.as_bytes());
        field(&self.prompt_version.to_be_bytes());
        field(self.context.as_bytes());
        field(&self.glossary_version.to_be_bytes());
        out
    }
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    // HMAC accepts keys of any length, so this cannot fail.
    let mut mac = match Hmac::<Sha256>::new_from_slice(key) {
        Ok(m) => m,
        Err(_) => return [0; 32],
    };
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// `K_mac` and the AEAD derived from the master key `K`.
struct Keys {
    mac: [u8; 32],
    cipher: XChaCha20Poly1305,
}

impl Drop for Keys {
    fn drop(&mut self) {
        // The cipher wipes its own key (`zeroize` feature of the AEAD crate).
        self.mac.zeroize();
    }
}

impl Keys {
    fn derive(master: &[u8; 32]) -> Self {
        let enc = hmac_sha256(master, b"ftai-tcache-enc-v1");
        Self {
            mac: hmac_sha256(master, b"ftai-tcache-mac-v1"),
            cipher: XChaCha20Poly1305::new(&enc.into()),
        }
    }

    fn id(&self, key: &EntryKey) -> Id {
        hmac_sha256(&self.mac, &key.canonical())
    }

    fn aad(id: &Id) -> Vec<u8> {
        let mut aad = id.to_vec();
        aad.extend_from_slice(&SCHEMA_VERSION.to_be_bytes());
        aad
    }

    fn seal(&self, id: &Id, text: &str) -> Option<Blob> {
        let nonce = XNonce::try_generate().ok()?;
        let aad = Self::aad(id);
        let ct = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: text.as_bytes(),
                    aad: &aad,
                },
            )
            .ok()?;
        Some(Blob {
            nonce: nonce.to_vec(),
            ct,
        })
    }

    fn open(&self, id: &Id, blob: &Blob) -> Option<String> {
        let nonce = XNonce::try_from(blob.nonce.as_slice()).ok()?;
        let aad = Self::aad(id);
        let plain = self
            .cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &blob.ct,
                    aad: &aad,
                },
            )
            .ok()?;
        String::from_utf8(plain).ok()
    }
}

// ------------------------------------------------------------------- vault

enum VaultState {
    Unready,
    Ready(Arc<Keys>),
    Unavailable,
}

/// Keys + store: what the engine uses. Opens lazily on first use, so a
/// disabled or unused cache costs nothing and creates nothing.
pub struct TranslationVault {
    dir: PathBuf,
    store: Arc<dyn DiskStore>,
    state: Mutex<VaultState>,
    /// Serialises the one-time folder / key set-up and `clear`; the `state`
    /// lock is never held across file I/O.
    gate: Mutex<()>,
    write_failures: AtomicU32,
    log: Arc<CodeLog>,
    get_timeout_ms: AtomicU64,
}

impl TranslationVault {
    /// The real vault in `<app_data>/translation-cache/`.
    pub fn open(app_data: &Path) -> Arc<Self> {
        let dir = app_data.join(DIR_NAME);
        let log = CodeLog::stderr();
        let store = SqliteStore::new(dir.clone(), Arc::new(SystemClock), log.clone());
        Self::with_store(dir, Arc::new(store), log)
    }

    /// Vault over any store (tests use fakes).
    pub fn with_store(dir: PathBuf, store: Arc<dyn DiskStore>, log: Arc<CodeLog>) -> Arc<Self> {
        Arc::new(Self {
            dir,
            store,
            state: Mutex::new(VaultState::Unready),
            gate: Mutex::new(()),
            write_failures: AtomicU32::new(0),
            log,
            get_timeout_ms: AtomicU64::new(GET_TIMEOUT.as_millis() as u64),
        })
    }

    /// Tests on a busy machine: wait longer than the production ceiling.
    #[cfg(test)]
    pub(crate) fn set_get_timeout(&self, d: Duration) {
        self.get_timeout_ms
            .store(d.as_millis() as u64, Ordering::SeqCst);
    }

    fn lock(&self) -> MutexGuard<'_, VaultState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `None` = not set up yet, `Some(None)` = unusable, `Some(Some(k))` = ready.
    fn peek(&self) -> Option<Option<Arc<Keys>>> {
        match &*self.lock() {
            VaultState::Ready(k) => Some(Some(k.clone())),
            VaultState::Unavailable => Some(None),
            VaultState::Unready => None,
        }
    }

    /// The keys, creating the folder and key file on first use. Does file
    /// I/O: never call it from an async task (use [`Self::get`], which runs it
    /// on a blocking thread, or [`Self::prepare`] in tests). `None` once the
    /// cache is unusable for this session.
    fn keys(&self) -> Option<Arc<Keys>> {
        if let Some(r) = self.peek() {
            return r;
        }
        let _gate = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(r) = self.peek() {
            return r;
        }
        match self.init_dir_and_key() {
            Some(k) => {
                let k = Arc::new(k);
                *self.lock() = VaultState::Ready(k.clone());
                Some(k)
            }
            None => {
                self.log.log("tcache_io");
                *self.lock() = VaultState::Unavailable;
                None
            }
        }
    }

    /// Sets the folder and key up now (blocking). The engine never needs it:
    /// its first `get` does the same off the async thread.
    pub fn prepare(&self) -> bool {
        self.keys().is_some()
    }

    fn init_dir_and_key(&self) -> Option<Keys> {
        make_private_dir(&self.dir).ok()?;
        if !exclude_from_backup(&self.dir) {
            self.log.log("tcache_backup_flag");
        }
        let key_path = self.dir.join(KEY_FILE);
        match std::fs::read(&key_path) {
            Ok(bytes) => {
                if let Ok(mut master) = <[u8; 32]>::try_from(bytes.as_slice()) {
                    let keys = Keys::derive(&master);
                    master.zeroize();
                    return Some(keys);
                }
                // The key is unusable: whatever it sealed can never be read.
                self.log.log("tcache_key");
                self.store.clear(); // removal runs on the `tcache` thread
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if db_files_exist(&self.dir) {
                    self.log.log("tcache_key");
                    self.store.clear();
                }
            }
            Err(_) => return None,
        }
        let mut master =
            <[u8; 32]>::try_from(chacha20poly1305::Key::try_generate().ok()?.as_slice()).ok()?;
        let written = write_key_atomically(&self.dir, &master).is_ok();
        let keys = Keys::derive(&master);
        master.zeroize();
        written.then_some(keys)
    }

    /// The lookup id of `key` (`None` while the cache is unusable).
    pub fn id_for(&self, key: &EntryKey) -> Option<Id> {
        Some(self.keys()?.id(key))
    }

    /// `ok` / `unavailable` (the caller adds `off` / `remote`).
    pub fn state(&self) -> CacheState {
        let broken = matches!(&*self.lock(), VaultState::Unavailable) || !self.store.available();
        if broken {
            CacheState::Unavailable
        } else {
            CacheState::Ok
        }
    }

    pub fn bytes(&self) -> u64 {
        self.store.bytes()
    }

    /// Looks `key` up on disk: at most [`GET_TIMEOUT`] (the first call also
    /// sets the folder and key up, on a blocking thread, within the same
    /// ceiling); every failure is a miss.
    pub async fn get(self: &Arc<Self>, key: &EntryKey) -> Option<String> {
        if self.state() != CacheState::Ok {
            return None;
        }
        let wait = Duration::from_millis(self.get_timeout_ms.load(Ordering::SeqCst));
        let keys = match self.peek() {
            Some(k) => k?,
            None => {
                let me = self.clone();
                match tokio::time::timeout(wait, tokio::task::spawn_blocking(move || me.keys()))
                    .await
                {
                    Ok(Ok(Some(k))) => k,
                    _ => return None,
                }
            }
        };
        let id = keys.id(key);
        let rx = self.store.get(id);
        let blob = match tokio::time::timeout(wait, rx).await {
            Ok(Ok(Some(b))) => b,
            _ => return None,
        };
        match keys.open(&id, &blob) {
            Some(text) => Some(text),
            None => {
                // Flipped byte or swapped row: drop it, treat as a miss.
                self.store.delete(id);
                None
            }
        }
    }

    /// Stores a finished translation without waiting for the disk. Does
    /// nothing until the first `get` has set the cache up.
    pub fn put(&self, key: &EntryKey, text: &str) {
        if text.len() > MAX_VALUE_BYTES || self.state() != CacheState::Ok {
            return;
        }
        let Some(Some(keys)) = self.peek() else {
            return;
        };
        // Taken before anything is sealed: a clear in between makes it stale.
        let generation = self.store.generation();
        let id = keys.id(key);
        let Some(blob) = keys.seal(&id, text) else {
            return;
        };
        match self.store.put(id, blob, generation) {
            Ok(()) => self.write_failures.store(0, Ordering::SeqCst),
            Err(StoreError::Busy) => {}
            Err(e) => {
                let n = self.write_failures.fetch_add(1, Ordering::SeqCst) + 1;
                if n >= MAX_WRITE_FAILURES {
                    self.log.log(if e == StoreError::Full {
                        "tcache_full"
                    } else {
                        "tcache_io"
                    });
                    *self.lock() = VaultState::Unavailable;
                }
            }
        }
    }

    /// Forgets `text` under each possible source language with the given
    /// parameters (the id is an HMAC, so it cannot be searched by text).
    pub fn forget(&self, template: &EntryKey) {
        if self.state() != CacheState::Ok {
            return;
        }
        let Some(Some(keys)) = self.peek() else {
            return;
        };
        for source in Lang::ALL {
            let key = EntryKey {
                source,
                ..template.clone()
            };
            self.store.delete(keys.id(&key));
        }
    }

    /// "Xoá bộ nhớ dịch": drops queued writes, removes the database and the key.
    /// The next write makes a new key.
    pub fn clear(&self) {
        let _gate = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        {
            let mut st = self.lock();
            if matches!(&*st, VaultState::Ready(_)) {
                *st = VaultState::Unready;
            }
        }
        // Not under the `state` lock: lookups keep their 20 ms ceiling.
        self.store.clear();
        let _ = std::fs::remove_file(self.dir.join(KEY_FILE));
        let _ = std::fs::remove_file(self.dir.join(format!("{KEY_FILE}.tmp")));
    }

    pub fn flush(&self) {
        self.store.flush();
    }
}

// ------------------------------------------------------------ file helpers

fn db_path(dir: &Path) -> PathBuf {
    dir.join(DB_FILE)
}

fn db_side_files(dir: &Path) -> [PathBuf; 3] {
    [
        dir.join(DB_FILE),
        dir.join(format!("{DB_FILE}-wal")),
        dir.join(format!("{DB_FILE}-shm")),
    ]
}

fn db_files_exist(dir: &Path) -> bool {
    db_side_files(dir).iter().any(|p| p.exists())
}

fn remove_db_files(dir: &Path) {
    for p in db_side_files(dir) {
        let _ = std::fs::remove_file(p);
    }
}

fn file_len(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

fn db_bytes(dir: &Path) -> u64 {
    file_len(&db_path(dir)) + file_len(&dir.join(format!("{DB_FILE}-wal")))
}

#[cfg(unix)]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .or_else(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Ok(())
            } else {
                Err(e)
            }
        })?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(windows)]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    win::protect(dir, true)
}

#[cfg(not(any(unix, windows)))]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Writes the key to a temp file that is private from the moment it exists,
/// then renames it into place.
fn write_key_atomically(dir: &Path, master: &[u8; 32]) -> std::io::Result<()> {
    let tmp = dir.join(format!("{KEY_FILE}.tmp"));
    let _ = std::fs::remove_file(&tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    #[cfg(windows)]
    win::protect(&tmp, false)?;
    f.write_all(master)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, dir.join(KEY_FILE))
}

/// macOS: keep the folder out of Time Machine (`NSURLIsExcludedFromBackupKey`).
/// Other systems: nothing to do.
#[cfg(target_os = "macos")]
pub fn exclude_from_backup(dir: &Path) -> bool {
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};
    let Some(path) = dir.to_str() else {
        return false;
    };
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
    let yes = NSNumber::new_bool(true);
    // SAFETY: the value is an NSNumber, the type this resource key expects.
    unsafe { url.setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey) }.is_ok()
}

#[cfg(not(target_os = "macos"))]
pub fn exclude_from_backup(_dir: &Path) -> bool {
    true
}

// ------------------------------------------------------------ SQLite store

enum Ctrl {
    Delete(Id),
    Clear(mpsc::Sender<()>),
    Flush(mpsc::Sender<()>),
}

#[derive(Default)]
struct Queues {
    gets: VecDeque<(Id, oneshot::Sender<Option<Blob>>)>,
    ctrl: VecDeque<Ctrl>,
    puts: VecDeque<(Id, Blob)>,
    put_bytes: usize,
    shutdown: bool,
}

struct Shared {
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    log: Arc<CodeLog>,
    q: Mutex<Queues>,
    cv: Condvar,
    unavailable: AtomicBool,
    dropped: AtomicU64,
    ops: AtomicU64,
    touch_writes: AtomicU64,
    opened: AtomicBool,
    /// Raised by every `clear` (see [`DiskStore::generation`]).
    generation: AtomicU64,
    /// Tests: make the next N writes fail as if the disk were full.
    #[cfg(test)]
    inject_full: AtomicU32,
    /// Tests: hold the worker back so the queue can be filled.
    #[cfg(test)]
    pause: AtomicBool,
    /// Tests: the worker thread panics at its next job.
    #[cfg(test)]
    panic_next: AtomicBool,
}

pub struct SqliteStore {
    shared: Arc<Shared>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl SqliteStore {
    pub fn new(dir: PathBuf, clock: Arc<dyn Clock>, log: Arc<CodeLog>) -> Self {
        Self {
            shared: Arc::new(Shared {
                dir,
                clock,
                log,
                q: Mutex::new(Queues::default()),
                cv: Condvar::new(),
                unavailable: AtomicBool::new(false),
                dropped: AtomicU64::new(0),
                ops: AtomicU64::new(0),
                touch_writes: AtomicU64::new(0),
                opened: AtomicBool::new(false),
                generation: AtomicU64::new(0),
                #[cfg(test)]
                inject_full: AtomicU32::new(0),
                #[cfg(test)]
                pause: AtomicBool::new(false),
                #[cfg(test)]
                panic_next: AtomicBool::new(false),
            }),
            worker: Mutex::new(None),
        }
    }

    /// Writes dropped because the queue was full (AC-037-13).
    pub fn dropped_writes(&self) -> u64 {
        self.shared.dropped.load(Ordering::SeqCst)
    }

    /// Commands received so far (AC-037-46, AC-037-51).
    pub fn ops(&self) -> u64 {
        self.shared.ops.load(Ordering::SeqCst)
    }

    /// `last_used` rewrites done (AC-037-44).
    pub fn touch_writes(&self) -> u64 {
        self.shared.touch_writes.load(Ordering::SeqCst)
    }

    /// The database has been opened (NFR-037-07).
    pub fn is_open(&self) -> bool {
        self.shared.opened.load(Ordering::SeqCst)
    }

    /// Tests: hold the worker back / let it go on.
    #[cfg(test)]
    pub(crate) fn set_paused(&self, on: bool) {
        self.shared.pause.store(on, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn inject_panic(&self) {
        self.shared.panic_next.store(true, Ordering::SeqCst);
    }

    #[cfg(test)]
    fn inject_full_writes(&self, n: u32) {
        self.shared.inject_full.store(n, Ordering::SeqCst);
    }

    fn q(&self) -> MutexGuard<'_, Queues> {
        self.shared.q.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn ensure_worker(&self) {
        let mut w = self.worker.lock().unwrap_or_else(|p| p.into_inner());
        if w.is_some() {
            return;
        }
        let shared = self.shared.clone();
        *w = std::thread::Builder::new()
            .name("tcache".into())
            .spawn(move || {
                let run = std::panic::AssertUnwindSafe(|| worker_loop(shared.clone()));
                if std::panic::catch_unwind(run).is_err() {
                    // Dead thread: give up for the session and release anyone
                    // waiting on a reply.
                    shared.log.log("tcache_io");
                    shared.unavailable.store(true, Ordering::SeqCst);
                    let mut q = shared.q.lock().unwrap_or_else(|p| p.into_inner());
                    q.gets.clear();
                    q.ctrl.clear();
                    q.puts.clear();
                    q.put_bytes = 0;
                }
            })
            .ok();
    }

    fn worker_running(&self) -> bool {
        self.worker
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some()
    }
}

impl Drop for SqliteStore {
    fn drop(&mut self) {
        #[cfg(test)]
        self.shared.pause.store(false, Ordering::SeqCst);
        self.q().shutdown = true;
        self.shared.cv.notify_all();
        let handle = self.worker.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

impl DiskStore for SqliteStore {
    fn get(&self, id: Id) -> oneshot::Receiver<Option<Blob>> {
        let (tx, rx) = oneshot::channel();
        if self.shared.unavailable.load(Ordering::SeqCst) {
            let _ = tx.send(None);
            return rx;
        }
        self.shared.ops.fetch_add(1, Ordering::SeqCst);
        self.ensure_worker();
        let mut q = self.q();
        if q.gets.len() >= MAX_PENDING_GETS {
            let _ = tx.send(None);
        } else {
            q.gets.push_back((id, tx));
        }
        drop(q);
        self.shared.cv.notify_one();
        rx
    }

    fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::SeqCst)
    }

    fn put(&self, id: Id, blob: Blob, generation: u64) -> Result<(), StoreError> {
        if self.shared.unavailable.load(Ordering::SeqCst) {
            return Err(StoreError::Io);
        }
        self.shared.ops.fetch_add(1, Ordering::SeqCst);
        self.ensure_worker();
        let size = blob.ct.len() + blob.nonce.len() + id.len();
        let mut q = self.q();
        if generation != self.shared.generation.load(Ordering::SeqCst) {
            return Ok(()); // prepared before a clear: stale
        }
        if q.puts.len() >= MAX_QUEUE_CMDS || q.put_bytes + size > MAX_QUEUE_BYTES {
            drop(q);
            self.shared.dropped.fetch_add(1, Ordering::SeqCst);
            return Ok(());
        }
        q.put_bytes += size;
        q.puts.push_back((id, blob));
        drop(q);
        self.shared.cv.notify_one();
        Ok(())
    }

    fn delete(&self, id: Id) {
        if self.shared.unavailable.load(Ordering::SeqCst) {
            return;
        }
        self.shared.ops.fetch_add(1, Ordering::SeqCst);
        self.ensure_worker();
        let mut q = self.q();
        // A write still waiting for the same row must not outlive the delete.
        let mut removed = 0;
        q.puts.retain(|(pid, blob)| {
            let keep = *pid != id;
            if !keep {
                removed += blob.ct.len() + blob.nonce.len() + pid.len();
            }
            keep
        });
        q.put_bytes = q.put_bytes.saturating_sub(removed);
        q.ctrl.push_back(Ctrl::Delete(id));
        drop(q);
        self.shared.cv.notify_one();
    }

    fn clear(&self) {
        self.ensure_worker(); // the files are only ever removed on that thread
        if !self.worker_running() || self.shared.unavailable.load(Ordering::SeqCst) {
            remove_db_files(&self.shared.dir);
            return;
        }
        let (tx, rx) = mpsc::channel();
        {
            let mut q = self.q();
            self.shared.generation.fetch_add(1, Ordering::SeqCst);
            q.puts.clear();
            q.put_bytes = 0;
            q.ctrl.push_back(Ctrl::Clear(tx));
        }
        self.shared.cv.notify_one();
        if rx.recv_timeout(CTRL_TIMEOUT).is_err() {
            // The thread died or is stuck: do what it would have done.
            remove_db_files(&self.shared.dir);
        }
    }

    fn bytes(&self) -> u64 {
        db_bytes(&self.shared.dir)
    }

    fn available(&self) -> bool {
        !self.shared.unavailable.load(Ordering::SeqCst)
    }

    fn flush(&self) {
        if !self.worker_running() || self.shared.unavailable.load(Ordering::SeqCst) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.q().ctrl.push_back(Ctrl::Flush(tx));
        self.shared.cv.notify_one();
        let _ = rx.recv_timeout(CTRL_TIMEOUT);
    }
}

enum Job {
    Ctrl(Ctrl),
    Get(Id, oneshot::Sender<Option<Blob>>),
    Puts(Vec<(Id, Blob)>),
}

fn worker_loop(shared: Arc<Shared>) {
    let mut conn: Option<Connection> = None;
    let mut writes_since_sweep = 0u32;
    let mut consecutive_failures = 0u32;
    loop {
        let job = {
            let mut q = shared.q.lock().unwrap_or_else(|p| p.into_inner());
            loop {
                #[cfg(test)]
                if shared.pause.load(Ordering::SeqCst) {
                    drop(q);
                    std::thread::sleep(Duration::from_millis(1));
                    q = shared.q.lock().unwrap_or_else(|p| p.into_inner());
                    continue; // tests hold the worker back here
                }
                if let Some(c) = q.ctrl.pop_front() {
                    break Job::Ctrl(c);
                }
                if let Some((id, tx)) = q.gets.pop_front() {
                    if tx.is_closed() {
                        continue; // the engine gave up on it already
                    }
                    break Job::Get(id, tx);
                }
                if !q.puts.is_empty() {
                    let n = q.puts.len().min(SWEEP_EVERY as usize);
                    let batch: Vec<_> = q.puts.drain(..n).collect();
                    let bytes: usize = batch
                        .iter()
                        .map(|(id, b)| id.len() + b.nonce.len() + b.ct.len())
                        .sum();
                    q.put_bytes = q.put_bytes.saturating_sub(bytes);
                    break Job::Puts(batch);
                }
                if q.shutdown {
                    return;
                }
                q = shared.cv.wait(q).unwrap_or_else(|p| p.into_inner());
            }
        };
        #[cfg(test)]
        if shared.panic_next.swap(false, Ordering::SeqCst) {
            panic!("injected tcache failure");
        }
        match job {
            Job::Ctrl(Ctrl::Delete(id)) => {
                if let Some(c) = open_conn(&mut conn, &shared) {
                    let _ = c.execute("DELETE FROM entries WHERE id = ?1", params![id.as_slice()]);
                }
            }
            Job::Ctrl(Ctrl::Clear(done)) => {
                conn = None;
                remove_db_files(&shared.dir);
                writes_since_sweep = 0;
                let _ = done.send(());
            }
            Job::Ctrl(Ctrl::Flush(done)) => {
                // Everything queued before the flush is written first.
                loop {
                    let batch = {
                        let mut q = shared.q.lock().unwrap_or_else(|p| p.into_inner());
                        let n = q.puts.len().min(SWEEP_EVERY as usize);
                        let batch: Vec<_> = q.puts.drain(..n).collect();
                        q.put_bytes = 0;
                        if batch.is_empty() {
                            break;
                        }
                        batch
                    };
                    write_batch(
                        &mut conn,
                        &shared,
                        batch,
                        &mut writes_since_sweep,
                        &mut consecutive_failures,
                    );
                }
                if let Some(c) = conn.as_ref() {
                    let _ = c.pragma_update(None, "wal_checkpoint", "PASSIVE");
                }
                let _ = done.send(());
            }
            Job::Get(id, tx) => {
                let _ = tx.send(read_entry(&mut conn, &shared, &id));
            }
            Job::Puts(batch) => write_batch(
                &mut conn,
                &shared,
                batch,
                &mut writes_since_sweep,
                &mut consecutive_failures,
            ),
        }
    }
}

fn open_conn<'a>(conn: &'a mut Option<Connection>, shared: &Shared) -> Option<&'a mut Connection> {
    if shared.unavailable.load(Ordering::SeqCst) {
        return None;
    }
    if conn.is_none() {
        match open_db(&shared.dir, shared.clock.now(), &shared.log) {
            Some(c) => {
                shared.opened.store(true, Ordering::SeqCst);
                *conn = Some(c);
            }
            None => {
                shared.log.log("tcache_io");
                shared.unavailable.store(true, Ordering::SeqCst);
            }
        }
    }
    conn.as_mut()
}

enum OpenFail {
    Corrupt,
    Schema,
    Io,
}

fn classify(e: &rusqlite::Error) -> OpenFail {
    match e {
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) =>
        {
            OpenFail::Corrupt
        }
        _ => OpenFail::Io,
    }
}

fn try_open(dir: &Path) -> Result<Connection, OpenFail> {
    let conn = Connection::open(db_path(dir)).map_err(|e| classify(&e))?;
    let c = |e: rusqlite::Error| classify(&e);
    conn.busy_timeout(Duration::from_millis(50)).map_err(c)?;
    // Must come before the first table exists to take effect.
    conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")
        .map_err(c)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0))
        .map_err(c)?;
    conn.pragma_update(None, "synchronous", "NORMAL")
        .map_err(c)?;
    conn.pragma_update(None, "cache_size", -256).map_err(c)?;
    conn.pragma_update(None, "journal_size_limit", 1_048_576)
        .map_err(c)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v BLOB);
         CREATE TABLE IF NOT EXISTS entries (
             id BLOB PRIMARY KEY, nonce BLOB NOT NULL, ct BLOB NOT NULL,
             last_used INTEGER NOT NULL) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS entries_last_used ON entries(last_used);",
    )
    .map_err(c)?;
    let version: Option<Vec<u8>> = conn
        .query_row("SELECT v FROM meta WHERE k = 'schema_version'", [], |r| {
            r.get(0)
        })
        .optional()
        .map_err(c)?;
    match version {
        None => {
            conn.execute(
                "INSERT INTO meta(k, v) VALUES('schema_version', ?1)",
                params![SCHEMA_VERSION.to_string().into_bytes()],
            )
            .map_err(c)?;
        }
        Some(v) if v == SCHEMA_VERSION.to_string().into_bytes() => {}
        Some(_) => return Err(OpenFail::Schema),
    }
    Ok(conn)
}

/// Opens (or recreates, when corrupt or of another schema) the database and
/// runs the sweep.
fn open_db(dir: &Path, now: i64, log: &CodeLog) -> Option<Connection> {
    for attempt in 0..2 {
        match try_open(dir) {
            Ok(conn) => {
                sweep(&conn, dir, now);
                return Some(conn);
            }
            Err(OpenFail::Io) => return None,
            Err(fail) => {
                log.log(match fail {
                    OpenFail::Schema => "tcache_schema",
                    _ => "tcache_corrupt",
                });
                if attempt == 1 {
                    return None;
                }
                remove_db_files(dir);
            }
        }
    }
    None
}

fn read_entry(conn: &mut Option<Connection>, shared: &Shared, id: &Id) -> Option<Blob> {
    let c = open_conn(conn, shared)?;
    let now = shared.clock.now();
    let row: Option<(Vec<u8>, Vec<u8>, i64)> = c
        .query_row(
            "SELECT nonce, ct, last_used FROM entries WHERE id = ?1",
            params![id.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .ok()?;
    let (nonce, ct, last_used) = row?;
    if last_used < now - TOUCH_AFTER_SECS {
        let ok = c
            .execute(
                "UPDATE entries SET last_used = ?1 WHERE id = ?2",
                params![now, id.as_slice()],
            )
            .is_ok();
        if ok {
            shared.touch_writes.fetch_add(1, Ordering::SeqCst);
        }
    }
    Some(Blob { nonce, ct })
}

fn write_batch(
    conn: &mut Option<Connection>,
    shared: &Shared,
    batch: Vec<(Id, Blob)>,
    writes_since_sweep: &mut u32,
    failures: &mut u32,
) {
    let Some(c) = open_conn(conn, shared) else {
        return;
    };
    let now = shared.clock.now();
    let n = batch.len() as u32;
    #[cfg(test)]
    let injected = shared.inject_full.load(Ordering::SeqCst) > 0;
    #[cfg(not(test))]
    let injected = false;
    let result = if injected {
        #[cfg(test)]
        shared.inject_full.fetch_sub(1, Ordering::SeqCst);
        Err(StoreError::Full)
    } else {
        insert_all(c, &batch, now)
    };
    match result {
        Ok(()) => {
            *failures = 0;
            *writes_since_sweep += n;
            if *writes_since_sweep >= SWEEP_EVERY {
                *writes_since_sweep = 0;
                sweep(c, &shared.dir, now);
            }
        }
        // Someone else holds the database: not this cache's fault (§6.2).
        Err(StoreError::Busy) => {}
        Err(e) => {
            *failures += 1;
            if *failures >= MAX_WRITE_FAILURES {
                shared.log.log(if e == StoreError::Full {
                    "tcache_full"
                } else {
                    "tcache_io"
                });
                shared.unavailable.store(true, Ordering::SeqCst);
                *conn = None;
            }
        }
    }
}

fn insert_all(c: &mut Connection, batch: &[(Id, Blob)], now: i64) -> Result<(), StoreError> {
    let map = |e: rusqlite::Error| match &e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == ErrorCode::DiskFull => StoreError::Full,
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(f.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) =>
        {
            StoreError::Busy
        }
        _ => StoreError::Io,
    };
    let tx = c.transaction().map_err(map)?;
    {
        let mut st = tx
            .prepare_cached(
                "INSERT OR REPLACE INTO entries(id, nonce, ct, last_used) VALUES(?1, ?2, ?3, ?4)",
            )
            .map_err(map)?;
        for (id, blob) in batch {
            st.execute(params![id.as_slice(), blob.nonce, blob.ct, now])
                .map_err(map)?;
        }
    }
    tx.commit().map_err(map)
}

/// Expiry, clock fix and the size limit (AC-037-40..45).
fn sweep(c: &Connection, dir: &Path, now: i64) {
    let _ = c.execute(
        "UPDATE entries SET last_used = ?1 WHERE last_used > ?1 + ?2",
        params![now, FUTURE_SLACK_SECS],
    );
    let _ = c.execute(
        "DELETE FROM entries WHERE last_used < ?1",
        params![now - TTL_SECS],
    );
    // Only a file over the limit needs the WAL folded in to be measured exactly;
    // a small one is below the limit whatever the WAL holds.
    if db_bytes(dir) <= LIMIT {
        return;
    }
    checkpoint_truncate(c);
    let mut size = db_bytes(dir).min(page_bytes(c));
    if size <= LIMIT {
        return;
    }
    // What a deleted row frees on disk is not what its bytes add up to (a row that
    // spills onto overflow pages costs several times its payload), so each row is
    // priced by SQLite's own local / overflow layout, and the file is measured after
    // every step. `correction` is the measured disk / estimated disk of the last
    // step; it may move by at most a factor of 2 per step, so one odd step cannot
    // make the next one delete far too much. The final size lands in about
    // [TARGET - one step's error, LIMIT]; a step is aimed at 90% of the excess.
    let page = page_size(c);
    let mut correction = 1.0f64;
    for _ in 0..MAX_TRIM_STEPS {
        let excess = size.saturating_sub(TARGET);
        if excess == 0 {
            break;
        }
        let want = (excess as f64 * 0.9 / correction) as u64;
        let estimated = trim_oldest(c, want.max(1), page);
        if estimated == 0 {
            break;
        }
        // Each step of this pragma frees one page: step it to the end.
        if let Ok(mut st) = c.prepare("PRAGMA incremental_vacuum")
            && let Ok(mut rows) = st.query([])
        {
            while let Ok(Some(_)) = rows.next() {}
        }
        checkpoint_truncate(c);
        // If the checkpoint could not finish, the file still shows the old size.
        let after = db_bytes(dir).min(page_bytes(c));
        let freed_disk = size.saturating_sub(after);
        if freed_disk > 0 {
            let seen = freed_disk as f64 / estimated as f64;
            correction = seen
                .clamp(correction / 2.0, correction * 2.0)
                .clamp(0.25, 4.0);
        }
        size = after;
    }
}

const MAX_TRIM_STEPS: usize = 12;

/// Bytes a row takes on disk in `entries` (WITHOUT ROWID, so an index b-tree) plus
/// its `entries_last_used` entry, by SQLite's local / overflow rules.
/// A heuristic: it ignores the surplus rule and the copies of keys kept on
/// interior pages, and deleting rows of a random-key tree frees pages late;
/// `sweep` re-measures the file after each step and corrects for all that.
fn row_disk_cost(id_len: u64, nonce_len: u64, ct_len: u64, page: u64) -> u64 {
    // `usable` here is U - 12 (U = usable page size), as in SQLite's formulas.
    let usable = page.saturating_sub(12).max(512);
    let max_local = (usable * 64 / 255).saturating_sub(23);
    let min_local = (usable * 32 / 255).saturating_sub(23);
    // Key payload: the four columns plus the record header.
    let payload = id_len + nonce_len + ct_len + 9 + 6;
    let main = if payload <= max_local {
        // Leaves are about 70% full once keys arrive in random order.
        (payload + 6) * 10 / 7
    } else {
        let spill = payload - min_local;
        min_local + 6 + spill.div_ceil(usable - 4) * page
    };
    // last_used index: (last_used, id) -> about id + 9 + 6 bytes.
    main + (id_len + 21) * 10 / 7
}

fn checkpoint_truncate(c: &Connection) {
    let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
}

fn page_size(c: &Connection) -> u64 {
    c.query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0))
        .unwrap_or(4096)
        .max(512) as u64
}

/// Size of the database as the pages say (not the file, which lags behind a checkpoint).
fn page_bytes(c: &Connection) -> u64 {
    let n = |pragma: &str| -> u64 {
        c.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as u64
    };
    n("page_count") * n("page_size")
}

/// Deletes the least recently used rows until about `excess` bytes of disk are
/// freed (by `row_disk_cost`); returns the disk bytes it counted.
fn trim_oldest(c: &Connection, excess: u64, page: u64) -> u64 {
    let Ok(mut st) = c.prepare(
        "SELECT id, length(id), length(nonce), length(ct) FROM entries ORDER BY last_used ASC",
    ) else {
        return 0;
    };
    let Ok(rows) = st.query_map([], |r| {
        Ok((
            r.get::<_, Vec<u8>>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    }) else {
        return 0;
    };
    let mut freed = 0u64;
    let mut ids: Vec<Vec<u8>> = Vec::new();
    for (id, a, b, d) in rows.flatten() {
        if freed >= excess {
            break;
        }
        freed += row_disk_cost(a.max(0) as u64, b.max(0) as u64, d.max(0) as u64, page);
        ids.push(id);
    }
    drop(st);
    // One transaction: a single commit instead of one per chunk keeps the lock short.
    let Ok(tx) = c.unchecked_transaction() else {
        return 0;
    };
    for chunk in ids.chunks(500) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!("DELETE FROM entries WHERE id IN ({marks})");
        let _ = tx.execute(&sql, rusqlite::params_from_iter(chunk.iter()));
    }
    if tx.commit().is_err() {
        return 0;
    }
    freed
}
