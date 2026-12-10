//! Tests of the on-disk translation memory (SPEC-037 §4.1 – §4.3).
//! Engine level tests (AC-037-01 ...) are in `translate/engine_disk_tests.rs`.

use std::collections::HashMap;
use std::sync::atomic::AtomicI64;

use sha2::Digest;

use super::*;

/// A write made under the store's current generation.
pub(crate) trait PutNow {
    fn put_now(&self, id: Id, blob: Blob) -> Result<(), StoreError>;
}
impl PutNow for SqliteStore {
    fn put_now(&self, id: Id, blob: Blob) -> Result<(), StoreError> {
        self.put(id, blob, self.generation())
    }
}

pub(crate) struct FakeClock(pub AtomicI64);

impl FakeClock {
    pub fn new(t: i64) -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(t)))
    }
    pub fn advance(&self, secs: i64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

const T0: i64 = 1_800_000_000;
const DAY: i64 = 24 * 3600;

pub(crate) fn ek(text: &str) -> EntryKey {
    EntryKey {
        text: text.into(),
        source: Lang::Ja,
        target: Lang::Vi,
        engine: "local:qwen".into(),
        model_sha256: "abc".into(),
        prompt_version: 1,
        context: String::new(),
        glossary_version: 0,
    }
}

pub(crate) struct Rig {
    pub dir: PathBuf,
    pub clock: Arc<FakeClock>,
    pub store: Arc<SqliteStore>,
    pub vault: Arc<TranslationVault>,
    pub codes: Arc<Mutex<Vec<&'static str>>>,
    _tmp: Option<tempfile::TempDir>,
}

impl Rig {
    pub fn new() -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut rig = Self::in_dir(tmp.path().join(DIR_NAME), FakeClock::new(T0));
        rig._tmp = Some(tmp);
        rig
    }

    pub fn in_dir(dir: PathBuf, clock: Arc<FakeClock>) -> Self {
        let codes = Arc::new(Mutex::new(Vec::new()));
        let log = {
            let codes = codes.clone();
            CodeLog::new(move |c| codes.lock().unwrap().push(c))
        };
        let store = Arc::new(SqliteStore::new(dir.clone(), clock.clone(), log.clone()));
        let vault = TranslationVault::with_store(dir.clone(), store.clone(), log);
        vault.set_get_timeout(Duration::from_secs(5)); // a loaded machine is not a miss
        Self {
            dir,
            clock,
            store,
            vault,
            codes,
            _tmp: None,
        }
    }

    /// "Closes and reopens the app" on the same folder.
    pub fn reopen(self) -> Self {
        let Rig {
            dir,
            clock,
            store,
            vault,
            _tmp,
            ..
        } = self;
        store.flush();
        drop(vault);
        drop(store);
        let mut rig = Self::in_dir(dir, clock);
        rig._tmp = _tmp;
        rig
    }

    /// "Closes and reopens the app" on the same folder, keeping the temp dir.
    pub fn restart(&mut self) {
        self.store.flush();
        let fresh = Self::in_dir(self.dir.clone(), self.clock.clone());
        self.store = fresh.store;
        self.vault = fresh.vault;
        self.codes = fresh.codes;
    }

    /// Sets the folder up (blocking), then queues the write.
    pub fn put(&self, key: &EntryKey, text: &str) {
        self.vault.prepare();
        self.vault.put(key, text);
    }

    pub fn db(&self) -> Connection {
        Connection::open(self.dir.join(DB_FILE)).unwrap()
    }

    pub fn count(&self) -> i64 {
        self.store.flush();
        self.db()
            .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))
            .unwrap()
    }
}

fn all_bytes(dir: &Path) -> Vec<(String, Vec<u8>)> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

// ---------------------------------------------------------------- fakes

#[derive(Default)]
pub(crate) struct FakeStore {
    pub rows: Mutex<HashMap<Id, Blob>>,
    pub gets: AtomicU64,
    pub puts: AtomicU64,
    pub deletes: Mutex<Vec<Id>>,
    pub get_delay: Mutex<Duration>,
    pub clear_delay: Mutex<Duration>,
    pub fail_puts: AtomicBool,
}

impl DiskStore for FakeStore {
    fn get(&self, id: Id) -> oneshot::Receiver<Option<Blob>> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let v = self.rows.lock().unwrap().get(&id).cloned();
        let delay = *self.get_delay.lock().unwrap();
        if delay.is_zero() {
            let _ = tx.send(v);
        } else {
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = tx.send(v);
            });
        }
        rx
    }
    fn generation(&self) -> u64 {
        0
    }
    fn put(&self, id: Id, blob: Blob, _generation: u64) -> Result<(), StoreError> {
        self.puts.fetch_add(1, Ordering::SeqCst);
        if self.fail_puts.load(Ordering::SeqCst) {
            return Err(StoreError::Full);
        }
        self.rows.lock().unwrap().insert(id, blob);
        Ok(())
    }
    fn delete(&self, id: Id) {
        self.deletes.lock().unwrap().push(id);
        self.rows.lock().unwrap().remove(&id);
    }
    fn clear(&self) {
        std::thread::sleep(*self.clear_delay.lock().unwrap());
        self.rows.lock().unwrap().clear();
    }
    fn bytes(&self) -> u64 {
        0
    }
    fn available(&self) -> bool {
        true
    }
    fn flush(&self) {}
}

impl FakeStore {
    pub fn ops(&self) -> u64 {
        self.gets.load(Ordering::SeqCst)
            + self.puts.load(Ordering::SeqCst)
            + self.deletes.lock().unwrap().len() as u64
    }
}

pub(crate) fn fake_vault(dir: &Path) -> (Arc<FakeStore>, Arc<TranslationVault>) {
    let store = Arc::new(FakeStore::default());
    let vault =
        TranslationVault::with_store(dir.join(DIR_NAME), store.clone(), CodeLog::new(|_| {}));
    vault.prepare();
    (store, vault)
}

// ------------------------------------------------------- 4.1 read / write

#[tokio::test]
async fn ac_037_03_put_then_flush_stores_one_row_under_the_hmac_id() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    assert_eq!(rig.count(), 1);
    let id = rig.vault.id_for(&ek("保存")).unwrap();
    let n: i64 = rig
        .db()
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE id = ?1",
            params![id.as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(rig.vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
}

#[tokio::test]
async fn ac_037_04_a_new_vault_on_the_same_folder_reads_what_the_old_one_wrote() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    let rig = rig.reopen();
    assert_eq!(rig.vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
}

#[tokio::test]
async fn ac_037_05_every_key_part_changes_the_id() {
    let rig = Rig::new();
    let base = ek("保存");
    let ids = [
        rig.vault.id_for(&base).unwrap(),
        rig.vault
            .id_for(&EntryKey {
                text: "削除".into(),
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                source: Lang::En,
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                target: Lang::En,
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                engine: "local:other".into(),
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                model_sha256: "def".into(),
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                prompt_version: 2,
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                context: "game".into(),
                ..base.clone()
            })
            .unwrap(),
        rig.vault
            .id_for(&EntryKey {
                glossary_version: 1,
                ..base.clone()
            })
            .unwrap(),
    ];
    let unique: HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "each part must change the id");
    // Prefixes keep ("ab", "c") apart from ("a", "bc").
    let a = EntryKey {
        text: "ab".into(),
        engine: "c".into(),
        ..base.clone()
    };
    let b = EntryKey {
        text: "a".into(),
        engine: "bc".into(),
        ..base
    };
    assert_ne!(a.canonical(), b.canonical());
}

#[tokio::test]
async fn ac_037_12_a_slow_disk_answer_is_a_miss_after_20_ms() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (store, vault) = fake_vault(tmp.path());
    vault.put(&ek("保存"), "Lưu");
    assert_eq!(vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
    *store.get_delay.lock().unwrap() = Duration::from_millis(200);
    let t0 = tokio::time::Instant::now();
    assert_eq!(vault.get(&ek("保存")).await, None);
    // Spec: a miss after 20 ms (a little slack for the scheduler).
    assert!(
        t0.elapsed() < GET_TIMEOUT + Duration::from_millis(30),
        "{:?}",
        t0.elapsed()
    );
}

#[test]
fn ac_037_13_a_full_queue_drops_the_new_write_without_blocking() {
    let rig = Rig::new();
    rig.put(&ek("warm"), "up"); // creates folder + key + worker
    rig.store.flush();
    rig.store.shared.pause.store(true, Ordering::SeqCst);
    let mut accepted = 0;
    for i in 0..MAX_QUEUE_CMDS {
        let blob = Blob {
            nonce: vec![0; 24],
            ct: vec![1; 16],
        };
        rig.store.put_now([i as u8; 32], blob).unwrap();
        accepted += 1;
    }
    assert_eq!(accepted, MAX_QUEUE_CMDS);
    assert_eq!(rig.store.dropped_writes(), 0);
    let t0 = std::time::Instant::now();
    rig.store
        .put_now(
            [255; 32],
            Blob {
                nonce: vec![0; 24],
                ct: vec![1; 16],
            },
        )
        .unwrap();
    assert!(t0.elapsed() < Duration::from_millis(5));
    assert_eq!(rig.store.dropped_writes(), 1);
    // 256 KiB of waiting bytes is a limit too.
    rig.store.shared.pause.store(false, Ordering::SeqCst);
    rig.store.flush();
    rig.store.shared.pause.store(true, Ordering::SeqCst);
    rig.store
        .put_now(
            [1; 32],
            Blob {
                nonce: vec![0; 24],
                ct: vec![0; 200 * 1024],
            },
        )
        .unwrap();
    rig.store
        .put_now(
            [2; 32],
            Blob {
                nonce: vec![0; 24],
                ct: vec![0; 100 * 1024],
            },
        )
        .unwrap();
    assert_eq!(rig.store.dropped_writes(), 2);
    rig.store.shared.pause.store(false, Ordering::SeqCst);
}

#[test]
fn ac_037_14_a_translation_over_16_kib_is_not_written() {
    let rig = Rig::new();
    rig.put(&ek("short"), "ok");
    assert_eq!(rig.count(), 1);
    rig.put(&ek("long"), &"x".repeat(MAX_VALUE_BYTES + 1));
    assert_eq!(rig.count(), 1);
    rig.put(&ek("edge"), &"x".repeat(MAX_VALUE_BYTES));
    assert_eq!(rig.count(), 2);
}

// ------------------------------------------------------ 4.2 privacy

fn bait(n: usize) -> (String, String) {
    (
        format!("MOI_GOC_{n}_日本語テキスト"),
        format!("MOI_DICH_{n}_bản dịch"),
    )
}

#[test]
fn ac_037_20_no_readable_source_or_translation_on_disk() {
    let rig = Rig::new();
    for n in 0..50 {
        let (src, dst) = bait(n);
        rig.put(&ek(&src), &dst);
    }
    assert_eq!(rig.count(), 50);
    for (name, bytes) in all_bytes(&rig.dir) {
        for n in 0..50 {
            let (src, dst) = bait(n);
            for s in [&src, &dst] {
                assert!(!contains(&bytes, s.as_bytes()), "{name}: utf-8 {s}");
                assert!(!contains(&bytes, &utf16le(s)), "{name}: utf-16 {s}");
            }
        }
        // Also the bare ASCII markers.
        assert!(!contains(&bytes, b"MOI_GOC_"), "{name}");
        assert!(!contains(&bytes, b"MOI_DICH_"), "{name}");
    }
}

#[test]
fn ac_037_21_the_id_is_keyed_not_a_plain_sha256() {
    let rig = Rig::new();
    let mut plain = Vec::new();
    for n in 0..50 {
        let (src, dst) = bait(n);
        let key = ek(&src);
        rig.put(&key, &dst);
        plain.push(sha2::Sha256::digest(key.canonical()).to_vec());
        assert_ne!(
            rig.vault.id_for(&key).unwrap().to_vec(),
            *plain.last().unwrap()
        );
    }
    rig.store.flush();
    for (name, bytes) in all_bytes(&rig.dir) {
        for h in &plain {
            assert!(!contains(&bytes, h), "{name} holds a plain SHA-256");
        }
    }
}

#[test]
fn ac_037_22_two_installs_give_different_ids_for_the_same_text() {
    let a = Rig::new();
    let b = Rig::new();
    assert_ne!(
        a.vault.id_for(&ek("保存")).unwrap(),
        b.vault.id_for(&ek("保存")).unwrap()
    );
}

#[cfg(unix)]
#[test]
fn ac_037_23_folder_is_0700_and_key_is_0600_with_32_bytes() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&rig.dir), 0o700);
    assert_eq!(mode(&rig.dir.join(KEY_FILE)), 0o600);
    assert_eq!(std::fs::read(rig.dir.join(KEY_FILE)).unwrap().len(), 32);
    assert!(
        !rig.dir.join("key.tmp").exists(),
        "renamed, not left behind"
    );
}

/// `(DACL is protected, number of ACEs, the first ACE allows the current user's SID)`
/// of a file or folder.
#[cfg(windows)]
fn dacl_of(path: &Path) -> (bool, u32, bool) {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
    use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation,
        GetSecurityDescriptorControl, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID,
        SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PCWSTR;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: plain Win32 calls; every buffer outlives the call that uses it and the
    // descriptor is freed once read.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).unwrap();
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        // u64 elements keep the buffer aligned for TOKEN_USER.
        let mut buf = vec![0u64; (needed as usize).div_ceil(8).max(1)];
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut c_void),
            needed,
            &mut needed,
        )
        .unwrap();
        let _ = CloseHandle(token);
        let me = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;

        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let r = GetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            &mut sd,
        );
        assert_eq!(r, WIN32_ERROR(0), "GetNamedSecurityInfo");
        let mut control = 0u16;
        let mut revision = 0u32;
        GetSecurityDescriptorControl(sd, &mut control, &mut revision).unwrap();
        let mut info = ACL_SIZE_INFORMATION::default();
        GetAclInformation(
            dacl,
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
        .unwrap();
        let mut mine = false;
        if info.AceCount > 0 {
            let mut ace: *mut c_void = std::ptr::null_mut();
            GetAce(dacl, 0, &mut ace).unwrap();
            let ace = &*(ace as *const ACCESS_ALLOWED_ACE);
            let sid = PSID(&ace.SidStart as *const u32 as *mut c_void);
            // AceType 0 is ACCESS_ALLOWED_ACE_TYPE.
            mine = ace.Header.AceType == 0 && EqualSid(sid, me).is_ok();
        }
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        ((control & SE_DACL_PROTECTED.0) != 0, info.AceCount, mine)
    }
}

#[cfg(windows)]
#[test]
fn ac_037_24_folder_and_key_are_created_with_a_protected_dacl() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    for path in [rig.dir.clone(), rig.dir.join(KEY_FILE)] {
        let (protected, aces, mine) = dacl_of(&path);
        assert!(protected, "{path:?}: inheritance is cut");
        assert_eq!(aces, 1, "{path:?}: one entry");
        assert!(mine, "{path:?}: the entry allows the current user's SID");
    }
}

#[tokio::test]
async fn ac_037_25_a_flipped_byte_is_a_miss_and_the_row_is_deleted() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    assert_eq!(rig.count(), 1);
    {
        let db = rig.db();
        let ct: Vec<u8> = db
            .query_row("SELECT ct FROM entries", [], |r| r.get(0))
            .unwrap();
        let mut bad = ct.clone();
        bad[0] ^= 0xFF;
        db.execute("UPDATE entries SET ct = ?1", params![bad])
            .unwrap();
    }
    assert_eq!(rig.vault.get(&ek("保存")).await, None);
    assert_eq!(rig.count(), 0, "the damaged row is removed");
}

#[tokio::test]
async fn ac_037_26_a_row_copied_under_another_id_does_not_open() {
    let rig = Rig::new();
    rig.put(&ek("A"), "bản dịch A");
    rig.put(&ek("B"), "bản dịch B");
    assert_eq!(rig.count(), 2);
    let id_a = rig.vault.id_for(&ek("A")).unwrap();
    let id_b = rig.vault.id_for(&ek("B")).unwrap();
    {
        let db = rig.db();
        let (nonce, ct): (Vec<u8>, Vec<u8>) = db
            .query_row(
                "SELECT nonce, ct FROM entries WHERE id = ?1",
                params![id_a.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        db.execute(
            "UPDATE entries SET nonce = ?1, ct = ?2 WHERE id = ?3",
            params![nonce, ct, id_b.as_slice()],
        )
        .unwrap();
    }
    assert_eq!(rig.vault.get(&ek("B")).await, None);
    assert_eq!(rig.vault.get(&ek("A")).await.as_deref(), Some("bản dịch A"));
}

#[tokio::test]
async fn ac_037_27_missing_or_short_key_resets_the_database() {
    for case in ["missing", "short"] {
        let mut rig = Rig::new();
        rig.put(&ek("保存"), "Lưu");
        assert_eq!(rig.count(), 1);
        rig.restart();
        let key = rig.dir.join(KEY_FILE);
        if case == "missing" {
            std::fs::remove_file(&key).unwrap();
        } else {
            std::fs::write(&key, [7u8; 31]).unwrap();
        }
        assert_eq!(rig.vault.get(&ek("保存")).await, None, "{case}");
        assert_eq!(std::fs::read(&key).unwrap().len(), 32, "{case}");
        rig.put(&ek("保存"), "Lưu");
        assert_eq!(rig.count(), 1, "{case}: only the new row");
        rig.put(&ek("x"), "y");
        rig.store.flush();
        assert_eq!(rig.vault.get(&ek("x")).await.as_deref(), Some("y"));
    }
}

#[tokio::test]
async fn ac_037_28_corrupt_or_foreign_schema_is_rebuilt_with_one_code_log() {
    // Random bytes instead of a database.
    let mut rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    rig.restart();
    let mut junk = vec![0u8; 4096];
    let mut s = 12345u64;
    for b in junk.iter_mut() {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *b = (s >> 33) as u8;
    }
    for side in ["cache.db-wal", "cache.db-shm"] {
        let _ = std::fs::remove_file(rig.dir.join(side));
    }
    std::fs::write(rig.dir.join(DB_FILE), &junk).unwrap();
    assert_eq!(rig.vault.get(&ek("保存")).await, None);
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush(); // a read is served before a queued write
    assert_eq!(rig.vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
    assert_eq!(*rig.codes.lock().unwrap(), vec!["tcache_corrupt"]);

    // A newer / older schema.
    rig.store.flush();
    rig.db()
        .execute(
            "UPDATE meta SET v = ?1 WHERE k = 'schema_version'",
            params![b"2".to_vec()],
        )
        .unwrap();
    rig.restart();
    assert_eq!(rig.vault.get(&ek("保存")).await, None);
    assert_eq!(*rig.codes.lock().unwrap(), vec!["tcache_schema"]);
    rig.put(&ek("保存"), "Lưu");
    assert_eq!(rig.count(), 1);
    // The log line is a code: no path, no text.
    assert!(
        rig.codes
            .lock()
            .unwrap()
            .iter()
            .all(|c| c.starts_with("tcache_"))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn ac_037_29_an_unwritable_folder_makes_the_cache_unavailable_for_the_session() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let ro = tmp.path().join("ro");
    std::fs::create_dir(&ro).unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o500)).unwrap();
    if std::fs::create_dir(ro.join("probe")).is_ok() {
        return; // running as root: permissions do not apply
    }
    let rig = Rig::in_dir(ro.join(DIR_NAME), FakeClock::new(T0));
    for i in 0..3 {
        assert_eq!(rig.vault.get(&ek(&format!("c{i}"))).await, None);
        rig.put(&ek(&format!("c{i}")), "x");
    }
    assert_eq!(rig.vault.state(), CacheState::Unavailable);
    assert_eq!(rig.store.ops(), 0, "the disk store was never touched");
    assert!(!ro.join(DIR_NAME).exists());
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn ac_037_30_three_failed_writes_in_a_row_switch_the_tier_off() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (store, vault) = fake_vault(tmp.path());
    store.fail_puts.store(true, Ordering::SeqCst);
    for i in 0..2 {
        vault.put(&ek(&format!("c{i}")), "x");
        assert_eq!(vault.state(), CacheState::Ok);
    }
    vault.put(&ek("c2"), "x");
    assert_eq!(vault.state(), CacheState::Unavailable);
    let before = store.ops();
    vault.put(&ek("c3"), "x");
    assert_eq!(store.ops(), before, "no more disk calls this session");
}

#[test]
fn ac_037_30_the_worker_gives_up_after_three_full_disk_errors() {
    let rig = Rig::new();
    rig.put(&ek("warm"), "up");
    rig.store.flush();
    rig.store.inject_full_writes(3);
    for i in 0..3 {
        rig.put(&ek(&format!("w{i}")), "x");
        rig.store.flush();
    }
    assert_eq!(rig.vault.state(), CacheState::Unavailable);
    assert!(rig.codes.lock().unwrap().contains(&"tcache_full"));
}

#[test]
fn ac_037_31_the_cache_module_never_touches_the_network_or_reports() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/translate/disk_cache.rs"
    ))
    .unwrap();
    let win = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/translate/disk_cache/win.rs"
    ))
    .unwrap();
    // Spelled in pieces so this test does not match itself.
    for banned in [
        ["crate", "::", "net"].concat(),
        ["req", "west"].concat(),
        ["tauri_plugin_", "updater"].concat(),
        ["repo", "rt"].concat(),
    ] {
        assert!(!src.contains(&banned), "disk_cache.rs mentions {banned}");
        assert!(!win.contains(&banned), "win.rs mentions {banned}");
    }
}

#[test]
#[ignore = "waits for SPEC-034 (error reports) to be coded: needs its payload builder"]
fn ac_037_32_error_reports_never_carry_the_translation_memory() {}

#[cfg(target_os = "macos")]
#[test]
fn ac_037_33_macos_excludes_the_folder_from_time_machine() {
    use objc2_foundation::{NSArray, NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    let url =
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(rig.dir.to_str().unwrap()), true);
    // SAFETY: reading a constant of the Foundation framework.
    let key = unsafe { NSURLIsExcludedFromBackupKey };
    let keys = NSArray::from_slice(&[key]);
    let values = url.resourceValuesForKeys_error(&keys).unwrap();
    let v = values.objectForKey(key).unwrap();
    let flag = v.downcast::<NSNumber>().unwrap();
    assert!(flag.as_bool());
    assert!(
        !rig.codes.lock().unwrap().contains(&"tcache_backup_flag"),
        "setting the flag worked"
    );
    assert!(exclude_from_backup(&rig.dir));
}

// ------------------------------------------------- 4.3 size and expiry

/// Fills the cache past its limit with rows of `len` bytes, reading `entry-0` after
/// every `chunk` rows, and checks what the sweep kept (AC-037-40).
async fn full_cache_scenario(len: usize, chunk: usize, batch: usize, total: usize) {
    full_cache_mixed(|_| len, chunk, batch, total).await;
}

/// Same, with the row length depending on the row number.
async fn full_cache_mixed(
    len_of: impl Fn(usize) -> usize,
    chunk: usize,
    batch: usize,
    total: usize,
) {
    let rig = Rig::new();
    let len = len_of(total - 1);
    let mut i = 0;
    while i < total {
        let chunk = chunk.min(total - i);
        // The write queue is bounded and drops what does not fit (AC-037-13), so the
        // test must not outrun the worker: flush after every batch that fits the queue
        // instead of relying on the worker's timing.
        for first in (i..i + chunk).step_by(batch) {
            for n in first..(first + batch).min(i + chunk) {
                rig.put(&ek(&format!("entry-{n}")), &"y".repeat(len_of(n)));
            }
            rig.store.flush();
        }
        i += chunk;
        rig.store.flush();
        rig.clock.advance(2 * 3600);
        // Reading entry 0 refreshes it (older than an hour).
        let got = rig.vault.get(&ek("entry-0")).await;
        assert!(
            got.is_some(),
            "{len} B rows, after {i}: rows {} dropped {}",
            rig.count(),
            rig.store.dropped_writes()
        );
    }
    rig.store.flush();
    assert_eq!(
        rig.store.dropped_writes(),
        0,
        "the test never overfills the queue"
    );
    // The limit holds after a sweep (between two sweeps up to SWEEP_EVERY writes may
    // sit above it); opening the database sweeps it, wherever the write counter is.
    let rig = rig.reopen();
    assert!(
        rig.vault.get(&ek("entry-1")).await.is_none(),
        "oldest unread entry went first"
    );
    let bytes = rig.store.bytes();
    assert!(bytes <= LIMIT, "{len} B rows: {bytes} bytes");
    // A sweep must not delete more than it needs: the file stays close to the target.
    assert!(
        bytes >= TARGET - 3 * 1024 * 1024,
        "{len} B rows: trimmed too far, {bytes} bytes"
    );
    assert!(
        rig.vault.get(&ek("entry-0")).await.is_some(),
        "read entry kept"
    );
    assert!(
        rig.vault
            .get(&ek(&format!("entry-{}", total - 1)))
            .await
            .is_some()
    );
}

#[tokio::test]
async fn ac_037_40_a_full_cache_trims_the_oldest_and_keeps_what_was_read() {
    // 1 KiB rows, 200 x ~1 KB per batch stays under MAX_QUEUE_BYTES; the total is a
    // multiple of SWEEP_EVERY, so a sweep ends the run.
    full_cache_scenario(1000, 1000, 200, 22 * 1000 + 16).await;
}

#[tokio::test]
async fn ac_037_40_larger_rows_that_spill_onto_overflow_pages_are_not_over_trimmed() {
    // A row of 3 KiB costs several times its payload on disk; the sweep measures
    // what a trim frees instead of trusting the payload sum.
    full_cache_scenario(3000, 256, 64, 8064).await;
}

#[tokio::test]
async fn ac_037_40_short_rows_then_rows_that_spill_do_not_over_trim() {
    // The ratio disk / payload is about 0.3 for the first rows and 4 for the later
    // ones: each row is priced on its own, not by the ratio seen on the others.
    full_cache_mixed(|n| if n < 3000 { 60 } else { 1000 }, 256, 64, 3000 + 4352).await;
}

#[tokio::test]
async fn ac_037_40_rows_that_spill_then_short_rows_do_not_over_trim() {
    // Regression guard for the reverse order only: the old algorithm (ee44176)
    // also passed this one; the bug is caught by the test above.
    full_cache_mixed(|n| if n < 4300 { 1000 } else { 60 }, 256, 64, 4300 + 4352).await;
}

#[tokio::test]
async fn ac_037_41_a_sweep_trims_to_the_target_then_shrinks_the_files() {
    let rig = Rig::new();
    let text = "z".repeat(1000);
    for n in 0..(21 * 1024) {
        rig.put(&ek(&format!("e{n}")), &text);
        if n % 100 == 0 {
            rig.store.flush(); // the queue holds 256 writes: let it drain
            rig.clock.advance(1);
        }
    }
    rig.store.flush();
    assert_eq!(rig.store.dropped_writes(), 0);
    // Opening the database sweeps it (the write counter may sit anywhere).
    let rig = rig.reopen();
    assert_eq!(rig.vault.get(&ek("e0")).await, None, "the oldest went");
    let size = rig.store.bytes();
    assert!(size <= LIMIT, "{size}");
    assert!(
        size >= TARGET - 2 * 1024 * 1024,
        "trimmed to {size}, far below the target"
    );
    assert!(rig.count() > 0);
}

#[tokio::test]
async fn ac_037_42_entries_unused_for_31_days_go_when_the_cache_opens() {
    let rig = Rig::new();
    rig.put(&ek("old"), "cũ");
    rig.store.flush();
    rig.clock.advance(2 * DAY);
    rig.put(&ek("newer"), "mới");
    rig.store.flush();
    rig.clock.advance(29 * DAY);
    // "old" is 31 days old, "newer" 29.
    let rig = rig.reopen();
    assert_eq!(rig.vault.get(&ek("old")).await, None);
    assert_eq!(rig.vault.get(&ek("newer")).await.as_deref(), Some("mới"));
}

#[tokio::test]
async fn ac_037_43_a_hit_renews_the_entry() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    rig.clock.advance(29 * DAY);
    assert_eq!(rig.vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
    rig.clock.advance(2 * DAY);
    let rig = rig.reopen();
    assert_eq!(rig.vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
}

#[tokio::test]
async fn ac_037_44_a_hot_entry_rewrites_last_used_at_most_once_an_hour() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    rig.clock.advance(2 * 3600);
    for minute in 0..100 {
        rig.clock.advance(18); // 100 hits over 30 minutes
        let _ = minute;
        assert!(rig.vault.get(&ek("保存")).await.is_some());
    }
    assert!(
        rig.store.touch_writes() <= 1,
        "{}",
        rig.store.touch_writes()
    );
}

#[tokio::test]
async fn ac_037_45_a_clock_that_went_back_resets_last_used_without_deleting() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    rig.db()
        .execute("UPDATE entries SET last_used = ?1", params![T0 + 10 * DAY])
        .unwrap();
    let now = rig.clock.now();
    let rig = rig.reopen();
    assert_eq!(rig.vault.get(&ek("保存")).await.as_deref(), Some("Lưu"));
    let last: i64 = rig
        .db()
        .query_row("SELECT last_used FROM entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(last, now);
}

#[tokio::test(start_paused = true)]
async fn ac_037_46_an_idle_cache_does_no_work_and_has_no_timer() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (store, vault) = fake_vault(tmp.path());
    vault.put(&ek("保存"), "Lưu");
    let before = store.ops();
    tokio::time::advance(Duration::from_secs(600)).await;
    assert_eq!(store.ops(), before, "ten idle minutes: no disk call");
    // No periodic work in the module: sweeps run on open and per 64 writes.
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/translate/disk_cache.rs"
    ))
    .unwrap();
    for timer in ["interval(", "tokio::spawn", "tokio::time::sleep", "Timer"] {
        assert!(!src.contains(timer), "timer-like call {timer}");
    }
}

#[test]
fn ac_037_46_the_store_thread_is_not_started_before_the_first_use() {
    let rig = Rig::new();
    assert!(!rig.store.worker_running());
    assert!(!rig.store.is_open());
    assert!(!rig.dir.exists(), "nothing is created before use");
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    assert!(rig.store.is_open());
}

// ------------------------------------------------------------ extras

#[tokio::test]
async fn clear_removes_database_and_key_and_a_new_key_follows() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    let old_key = std::fs::read(rig.dir.join(KEY_FILE)).unwrap();
    rig.vault.clear();
    for name in ["cache.db", "cache.db-wal", "cache.db-shm", "key"] {
        assert!(!rig.dir.join(name).exists(), "{name}");
    }
    assert_eq!(rig.store.bytes(), 0);
    assert_eq!(rig.vault.get(&ek("保存")).await, None);
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    let new_key = std::fs::read(rig.dir.join(KEY_FILE)).unwrap();
    assert_ne!(old_key, new_key);
    assert_eq!(rig.count(), 1);
}

#[test]
fn clear_drops_queued_writes() {
    let rig = Rig::new();
    rig.put(&ek("warm"), "up");
    rig.store.flush();
    rig.store.shared.pause.store(true, Ordering::SeqCst);
    for i in 0..50 {
        rig.put(&ek(&format!("q{i}")), "x");
    }
    rig.store.shared.pause.store(false, Ordering::SeqCst);
    rig.vault.clear();
    rig.put(&ek("after"), "y");
    assert_eq!(rig.count(), 1, "only the write made after the clear");
}

// ------------------------------------------------------------ NFR

#[tokio::test]
async fn nfr_037_01_a_lookup_in_a_full_database_is_fast() {
    let rig = Rig::new();
    let text = "n".repeat(1000);
    for n in 0..12_000 {
        rig.put(&ek(&format!("bench-{n}")), &text);
        if n % 100 == 0 {
            rig.store.flush(); // the queue holds 256 writes: let it drain
        }
    }
    rig.store.flush();
    let mut times = Vec::new();
    let mut hits = 0;
    for n in (0..12_000).step_by(60) {
        let t0 = std::time::Instant::now();
        let hit = rig.vault.get(&ek(&format!("bench-{n}"))).await;
        times.push(t0.elapsed());
        hits += usize::from(hit.is_some());
    }
    assert!(hits > 20, "only {hits} hits: the database was not filled");
    times.sort();
    let p95 = times[times.len() * 95 / 100];
    // 5 ms in a release build; ten times that here (debug, shared machine).
    let limit = if cfg!(debug_assertions) { 50 } else { 5 };
    assert!(p95 < Duration::from_millis(limit), "p95 {p95:?}");
}

#[test]
fn nfr_037_02_sqlite_keeps_a_small_page_cache_and_the_queue_is_bounded() {
    let rig = Rig::new();
    rig.put(&ek("保存"), "Lưu");
    rig.store.flush();
    let conn = try_open(&rig.dir).ok().unwrap();
    let cache: i64 = conn
        .query_row("PRAGMA cache_size", [], |r| r.get(0))
        .unwrap();
    assert_eq!(cache, -256, "256 KiB");
    assert_eq!(MAX_QUEUE_BYTES, 256 * 1024);
    assert_eq!(MAX_QUEUE_CMDS, 256);
}

// ------------------------------------------------------------ review fixes

#[test]
fn ac_037_58_a_write_prepared_before_a_clear_never_lands_in_the_new_database() {
    let rig = Rig::new();
    rig.put(&ek("warm"), "up");
    rig.store.flush();
    // The write is sealed and about to be queued ...
    let generation = rig.store.generation();
    let blob = Blob {
        nonce: vec![0; 24],
        ct: vec![1; 32],
    };
    // ... when "Xoá bộ nhớ dịch" runs.
    rig.vault.clear();
    assert!(rig.store.generation() > generation);
    rig.store.put([9; 32], blob, generation).unwrap();
    rig.store.flush();
    assert!(
        !rig.dir.join(DB_FILE).exists() || rig.count() == 0,
        "the new database holds nothing from before the clear"
    );
    // Afterwards the paths work: a new key and a new database.
    rig.put(&ek("after"), "sau");
    assert_eq!(rig.count(), 1);
    assert_eq!(std::fs::read(rig.dir.join(KEY_FILE)).unwrap().len(), 32);
}

#[tokio::test]
async fn ac_037_58_clear_does_not_hold_the_state_lock_so_lookups_keep_their_ceiling() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (store, vault) = fake_vault(tmp.path());
    *store.clear_delay.lock().unwrap() = Duration::from_millis(400);
    let v = vault.clone();
    let clearing = std::thread::spawn(move || v.clear());
    std::thread::sleep(Duration::from_millis(50));
    let t0 = std::time::Instant::now();
    let _ = vault.state();
    assert_eq!(vault.get(&ek("x")).await, None);
    assert!(
        t0.elapsed() < Duration::from_millis(150),
        "{:?}",
        t0.elapsed()
    );
    clearing.join().unwrap();
}

#[test]
fn ac_037_05_the_prompt_part_of_the_key_follows_the_prompt_sources() {
    assert_ne!(PROMPT_KEY, 0);
    assert_ne!(fnv1a(include_bytes!("../prompt.rs")), 0);
    assert_ne!(fnv1a(include_bytes!("../postprocess.rs")), 0);
    let a = prompt_key(1, &[b"prompt v1", b"post v1"]);
    assert_ne!(
        a,
        prompt_key(1, &[b"prompt v2", b"post v1"]),
        "prompt changed"
    );
    assert_ne!(
        a,
        prompt_key(1, &[b"prompt v1", b"post v2"]),
        "postprocess changed"
    );
    assert_ne!(
        a,
        prompt_key(2, &[b"prompt v1", b"post v1"]),
        "hand version raised"
    );
    assert_eq!(
        PROMPT_KEY,
        prompt_key(
            PROMPT_VERSION,
            &[
                include_bytes!("../prompt.rs"),
                include_bytes!("../postprocess.rs")
            ]
        )
    );
    // And it is in the key: a different prompt key is a different id.
    let rig = Rig::new();
    let base = EntryKey {
        prompt_version: PROMPT_KEY,
        ..ek("保存")
    };
    let other = EntryKey {
        prompt_version: PROMPT_KEY ^ 1,
        ..base.clone()
    };
    assert_ne!(rig.vault.id_for(&base), rig.vault.id_for(&other));
}

#[test]
fn ac_037_30_a_busy_database_is_not_counted_as_a_write_failure() {
    let rig = Rig::new();
    rig.put(&ek("warm"), "up");
    rig.store.flush();
    let other = rig.db();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    for i in 0..5 {
        rig.vault.put(&ek(&format!("busy{i}")), "x");
        rig.store.flush();
    }
    assert_eq!(rig.vault.state(), CacheState::Ok, "busy is not a fault");
    assert!(rig.codes.lock().unwrap().is_empty());
    other.execute_batch("COMMIT").unwrap();
    rig.vault.put(&ek("later"), "y");
    assert!(rig.count() >= 2);
}

#[tokio::test]
async fn ac_037_29_a_dead_store_thread_releases_flush_and_clear() {
    let rig = Rig::new();
    rig.put(&ek("warm"), "up");
    rig.store.flush();
    rig.store.inject_panic();
    rig.vault.put(&ek("boom"), "x");
    let t0 = std::time::Instant::now();
    rig.store.flush();
    rig.vault.clear();
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    assert_eq!(rig.vault.state(), CacheState::Unavailable);
    assert_eq!(rig.vault.get(&ek("warm")).await, None);
    assert!(!rig.dir.join(KEY_FILE).exists());
}

#[tokio::test]
async fn ac_037_11_writing_is_a_queue_push_not_disk_work() {
    // Only the write path is timed: no model, no translation.
    let rig = Rig::new();
    rig.put(&ek("warm"), "up");
    rig.store.flush();
    rig.store.set_paused(true); // a disk that is not answering
    let t0 = std::time::Instant::now();
    for i in 0..50 {
        rig.vault.put(&ek(&format!("w{i}")), "x");
    }
    let took = t0.elapsed();
    rig.store.set_paused(false);
    assert!(took < Duration::from_millis(50), "{took:?}");
}
