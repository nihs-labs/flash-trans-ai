//! Process sandbox for the model sidecar (SPEC-027 §4.1, §4.2, §6.2, §6.3).
//!
//! `llama-server` runs with no outgoing network (not even DNS or loopback), may
//! only listen on loopback, may not write outside its scratch directory, may
//! not start other programs and may not touch the app process. One backend per
//! OS: macOS Seatbelt, Windows AppContainer, Linux seccomp-bpf (+ Landlock).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use thiserror::Error;

use crate::translate::llama::{ChildOutput, ChildProc};

#[cfg(any(target_os = "linux", test))]
pub mod bpf;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

pub mod consent;
mod plain;
#[cfg(test)]
mod store_tests;

pub use plain::PlainBackend;
#[cfg(windows)]
pub use windows::run_grant_helper;

/// AppContainer profile of the app; tests use their own so a test run never
/// touches the real exemption (SPEC-027 §7).
pub const DEFAULT_PROFILE: &str = "FlashTransAI.Sidecar";
pub const TEST_PROFILE: &str = "FlashTransAI.Sidecar.Test";
/// `--grant-sidecar-loopback --profile <name>`
pub const PROFILE_FLAG: &str = "--profile";
/// Command line of the elevated helper (run by `main`).
pub const GRANT_FLAG: &str = "--grant-sidecar-loopback";

/// Which profile the elevated helper / the sidecar self-check may use: the app's own profile; the test profile only in
/// a debug build or on CI (SPEC-027 AC-027-16, SPEC-057 AC-057-22). Pure, so it is tested on every OS.
pub fn profile_allowed(profile: &str, debug_build: bool, ci: bool) -> bool {
    profile == DEFAULT_PROFILE || (profile == TEST_PROFILE && (debug_build || ci))
}

/// `--result <file>` of the elevated helper: a packaged app is started by activation, which hands back no exit code
/// that is always readable, so the helper also writes `ok` / `error: …` (SPEC-057 AC-057-22).
pub const RESULT_FLAG: &str = "--result";

/// The value after `flag` in `args`, if any.
pub fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1)
        .map(String::as_str)
        .filter(|v| !v.starts_with("--"))
}

/// The elevated helper `--grant-sidecar-loopback [--profile <name>] [--result <file>]` (SPEC-027 AC-027-16).
/// `None` when the flag is absent. Exit code: 0 granted, 1 failed, 2 profile not allowed here. `grant` does the
/// OS work (injected so this is tested on every OS).
pub fn grant_cli(
    args: &[String],
    debug_build: bool,
    ci: bool,
    grant: impl FnOnce(&str) -> Result<(), String>,
) -> Option<i32> {
    if !args.iter().any(|a| a == GRANT_FLAG) {
        return None;
    }
    let profile = flag_value(args, PROFILE_FLAG).unwrap_or(DEFAULT_PROFILE);
    let (code, text) = if !profile_allowed(profile, debug_build, ci) {
        (2, "error: profile not allowed".to_string())
    } else {
        match grant(profile) {
            Ok(()) => (0, "ok".to_string()),
            Err(e) => (1, format!("error: {e}")),
        }
    };
    if let Some(file) = flag_value(args, RESULT_FLAG) {
        let _ = std::fs::write(file, &text);
    }
    Some(code)
}

/// What the Windows backend does to the folders of one start (SPEC-057 AC-057-18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AclAccess {
    ReadExecute,
    All,
}

/// Sets the access the AppContainer needs on the program folder, the model folder and the scratch folder, through
/// `grant`. In the Store build the program folder is the package folder (owned by TrustedInstaller, readable and
/// executable by `ALL APPLICATION PACKAGES`), so no ACL is set there; a failure on the program folder of a `Direct`
/// build stays an error. Pure apart from `grant`.
pub fn apply_acl_plan(
    dist: crate::distribution::Distribution,
    bin: &Path,
    model: &Path,
    scratch: &Path,
    mut grant: impl FnMut(&Path, AclAccess) -> Result<(), String>,
) -> Result<(), String> {
    if !dist.is_store() {
        grant(bin, AclAccess::ReadExecute)?;
    }
    grant(model, AclAccess::ReadExecute)?;
    grant(scratch, AclAccess::All)
}

/// Is `profile` already exempt from the loopback block? Other OSes have no such block.
pub fn loopback_exempt(profile: &str) -> bool {
    #[cfg(windows)]
    {
        windows::loopback_exempt_now(profile)
    }
    #[cfg(not(windows))]
    {
        let _ = profile;
        true
    }
}

/// The backend for a named AppContainer profile (Windows); the OS backend elsewhere.
pub fn backend_for_profile(profile: &str) -> std::sync::Arc<dyn SandboxBackend> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(windows::AppContainerBackend::with_profile(profile))
    }
    #[cfg(not(windows))]
    {
        let _ = profile;
        os_backend()
    }
}

/// What the sandboxed program may do (AC-027-08..11).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxPolicy {
    /// The program to run (`llama-server`); its directory is readable and
    /// executable.
    pub program: PathBuf,
    /// Extra directories the program may read (the model's directory).
    pub read_paths: Vec<PathBuf>,
    /// The only place it may write; also `TMPDIR` / `TMP` / `TEMP`.
    pub scratch_dir: PathBuf,
    /// The one TCP port it may listen on. Linux with Landlock ABI >= 4 refuses
    /// `bind` to any other port; `None` = not restricted (test helpers).
    pub listen_port: Option<u16>,
    /// macOS: the one extra directory the Metal shader cache may use
    /// (`-D METAL_CACHE`, SPEC-027 §4.5). `None` = `<scratch>/metal-cache`.
    pub metal_cache_dir: Option<PathBuf>,
    /// The program runs on the GPU (SPEC-044 AC-044-47). `false` for the CPU
    /// and for `--list-devices`; the policy is then the one of before SPEC-044.
    /// On macOS the profile does not depend on it (Metal is always allowed);
    /// Linux / Windows GPU access is phase B.
    pub gpu_access: bool,
    /// macOS: hide Metal from the process (`GGML_METAL_DEVICES=0`, SPEC-044
    /// AC-044-60), so a CPU-only server never initialises it.
    pub hide_metal: bool,
    /// Keep stdout and the tail of stderr for the app to read (SPEC-044
    /// AC-044-33, `--list-devices`). The streams are never logged or stored.
    pub capture_output: bool,
}

impl SandboxPolicy {
    /// The policy of `llama-server` for one model file (§6.2).
    pub fn for_llama(
        program: &Path,
        model_path: &Path,
        scratch_dir: &Path,
        listen_port: u16,
        metal_cache_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            program: program.to_path_buf(),
            read_paths: model_path
                .parent()
                .map(|p| vec![p.to_path_buf()])
                .unwrap_or_default(),
            scratch_dir: scratch_dir.to_path_buf(),
            listen_port: Some(listen_port),
            metal_cache_dir,
            ..Self::default()
        }
    }

    /// `(program dir, model dir)` made absolute and canonical (symlinks such as
    /// macOS `/var` -> `/private/var` would otherwise not match the profile).
    pub fn canonical_dirs(&self) -> (PathBuf, PathBuf, PathBuf) {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let bin = self
            .program
            .parent()
            .map(canon)
            .unwrap_or_else(|| PathBuf::from("/"));
        let model = self
            .read_paths
            .first()
            .map(|p| canon(p))
            .unwrap_or_else(|| bin.clone());
        (bin, model, canon(&self.scratch_dir))
    }
}

/// Suffix that makes the macOS per-user cache directory private to the sidecar
/// (`DIRHELPER_USER_DIR_SUFFIX`, SPEC-027 AC-027-73).
pub const METAL_CACHE_SUFFIX: &str = "io.github.nihs-labs.flashtransai.sidecar";

/// `confstr(_CS_DARWIN_USER_CACHE_DIR)`: the per-user cache directory (macOS).
pub fn darwin_user_cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStringExt;
        let mut buf = vec![0u8; 1024];
        // SAFETY: `buf` is valid for `buf.len()` bytes; confstr NUL-terminates.
        let n = unsafe {
            libc::confstr(
                libc::_CS_DARWIN_USER_CACHE_DIR,
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        if n < 2 || n > buf.len() {
            return None;
        }
        buf.truncate(n - 1);
        Some(PathBuf::from(OsString::from_vec(buf)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Makes sure `path` is a real directory of ours, not a symlink someone
/// swapped in, and returns its canonical path (SPEC-027 §4.5, §6.3).
///
/// Used for every directory the profile makes writable (`SCRATCH`,
/// `METAL_CACHE`): a hijacked sidecar can `mv` such a directory and put a
/// symlink to `/` in its place, which would turn the next `-D` value into a
/// write grant on the whole disk. Checks: absolute path with a real final name;
/// a symlink or a file is removed and the directory recreated; owner is this
/// user; no write for group/other (fixed with `0700`); and the canonical path
/// equals `canonical(parent)/<name>` exactly (also not an ancestor of `$HOME`).
#[cfg(unix)]
pub fn secure_private_dir(path: &Path) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let bad = |m: &str| Error::new(ErrorKind::PermissionDenied, m.to_string());
    if !path.is_absolute() {
        return Err(bad("directory path is not absolute"));
    }
    let name = path
        .file_name()
        .ok_or_else(|| bad("directory has no name"))?;
    let parent = path
        .parent()
        .ok_or_else(|| bad("directory has no parent"))?;
    let want = std::fs::canonicalize(parent)?.join(name);
    match std::fs::symlink_metadata(&want) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            // A symlink or a file where the directory belongs.
            std::fs::remove_file(&want)?;
            std::fs::create_dir(&want)?;
        }
        Err(e) if e.kind() == ErrorKind::NotFound => std::fs::create_dir(&want)?,
        Err(e) => return Err(e),
    }
    let mut m = std::fs::symlink_metadata(&want)?;
    if !m.is_dir() {
        return Err(bad("not a directory"));
    }
    // SAFETY: getuid has no preconditions.
    if m.uid() != unsafe { libc::getuid() } {
        return Err(bad("directory belongs to another user"));
    }
    if m.mode() & 0o022 != 0 {
        std::fs::set_permissions(&want, std::fs::Permissions::from_mode(0o700))?;
        m = std::fs::symlink_metadata(&want)?;
        if m.mode() & 0o022 != 0 {
            return Err(bad("directory is writable by others"));
        }
    }
    let canon = std::fs::canonicalize(&want)?;
    if canon != want {
        return Err(bad("directory is not at its own canonical path"));
    }
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(home) = std::fs::canonicalize(home)
        && home.starts_with(&canon)
    {
        return Err(bad("directory contains the home directory"));
    }
    Ok(canon)
}

#[cfg(not(unix))]
pub fn secure_private_dir(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(path)?;
    std::fs::canonicalize(path)
}

/// Creates the private Metal shader cache directory
/// `<user_cache>/io.github.nihs-labs.flashtransai.sidecar` and returns it canonical
/// (SPEC-027 AC-027-73). When that is impossible (no cache dir, permission,
/// disk full, hijacked into a symlink) it falls back to `<scratch>/metal-cache`:
/// the sidecar still runs, the cache only lives for this session (AC-027-77,
/// Q22 settled 2026-11-24). The fallback goes through the
/// same checks. Never reads the directory (AC-027-78); the warning has no path.
pub fn prepare_metal_cache(user_cache: Option<&Path>, scratch: &Path) -> PathBuf {
    let primary = user_cache.map(|b| secure_private_dir(&b.join(METAL_CACHE_SUFFIX)));
    let kind = match primary {
        Some(Ok(d)) => return d,
        Some(Err(e)) => format!("{:?}", e.kind()),
        None => "no user cache dir".to_string(),
    };
    tracing::warn!(reason = %kind, "private Metal cache directory unavailable; using a per-session one");
    let _ = std::fs::create_dir_all(scratch);
    let fallback = scratch.join("metal-cache");
    // If even this fails the backend refuses the start with an error.
    secure_private_dir(&fallback).unwrap_or(fallback)
}

/// Program, arguments of one start.
#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxState {
    Active,
    Partial,
    Unavailable,
    Disabled,
}

/// For Settings > Security (AC-027-18). Never sent over the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SandboxStatus {
    pub state: SandboxState,
    /// `macos_seatbelt`, `windows_appcontainer`, `linux_seccomp_landlock`,
    /// `linux_seccomp`; `None` when unavailable or disabled.
    pub mechanism: Option<String>,
    /// `isolated` | `not_isolated`
    pub network: String,
    /// `isolated` | `unsupported` | `not_isolated`
    pub files: String,
    /// Technical English text (logs); the UI words `detail_code` instead (SPEC-030).
    pub detail: Option<String>,
    /// What `detail` says, as a code the UI translates (`sandbox.detail.<code>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_code: Option<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub detail_params: std::collections::BTreeMap<String, String>,
    /// Windows: one UAC grant is needed before the sandbox can run (AC-027-16).
    pub needs_consent: bool,
}

impl SandboxStatus {
    pub fn active(mechanism: &str) -> Self {
        Self {
            state: SandboxState::Active,
            mechanism: Some(mechanism.into()),
            network: "isolated".into(),
            files: "isolated".into(),
            detail: None,
            detail_code: None,
            detail_params: Default::default(),
            needs_consent: false,
        }
    }

    pub fn partial(mechanism: &str, files: &str, detail: impl Into<String>) -> Self {
        Self {
            state: SandboxState::Partial,
            mechanism: Some(mechanism.into()),
            network: "isolated".into(),
            files: files.into(),
            detail: Some(detail.into()),
            detail_code: None,
            detail_params: Default::default(),
            needs_consent: false,
        }
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            state: SandboxState::Unavailable,
            mechanism: None,
            network: "not_isolated".into(),
            files: "not_isolated".into(),
            detail: Some(reason.into()),
            detail_code: None,
            detail_params: Default::default(),
            needs_consent: false,
        }
    }

    pub fn disabled() -> Self {
        Self {
            state: SandboxState::Disabled,
            mechanism: None,
            network: "not_isolated".into(),
            files: "not_isolated".into(),
            detail: Some("FLASHTRANS_SANDBOX=off (dev build)".into()),
            detail_code: Some("dev_off".into()),
            detail_params: Default::default(),
            needs_consent: false,
        }
    }

    /// Says what `detail` means as a code with parameters, for the UI to translate.
    pub fn coded(mut self, code: &str, params: &[(&str, &str)]) -> Self {
        self.detail_code = Some(code.to_string());
        self.detail_params = params
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self
    }

    /// The sidecar must not start (fail closed, AC-027-14).
    pub fn blocks_start(&self) -> bool {
        self.state == SandboxState::Unavailable
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SandboxError {
    /// The sandbox cannot be applied here (AC-027-14).
    #[error("sandbox unavailable: {0}")]
    Unavailable(String),
    #[error("could not start the sandboxed process: {0}")]
    Spawn(String),
}

pub trait SandboxBackend: Send + Sync {
    /// What this machine can do; cheap after the first call.
    fn status(&self) -> SandboxStatus;
    /// Starts the program inside the sandbox with a cleaned environment.
    fn spawn(
        &self,
        spec: &SpawnSpec,
        policy: &SandboxPolicy,
    ) -> Result<Box<dyn ChildProc>, SandboxError>;
}

/// Linux status from the Landlock ABI of the kernel (AC-027-15). Never
/// "active": neither seccomp nor Landlock can limit the *address* of `bind`, so
/// even with the port rule (ABI >= 4) the server could listen on `0.0.0.0` on
/// its own port. Outgoing connections are blocked completely in every case.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn status_for_landlock(abi: i32, kernel: &str) -> SandboxStatus {
    if abi >= 4 {
        SandboxStatus::partial(
            "linux_seccomp_landlock",
            "isolated",
            "Landlock port rules cannot restrict the address: the translation model may still listen on any interface, only on the chosen port",
        )
        .coded("landlock_addr", &[])
    } else if abi >= 1 {
        SandboxStatus::partial(
            "linux_seccomp_landlock",
            "isolated",
            format!(
                "kernel {kernel} has an old Landlock (ABI {abi}): the port the translation model may listen on is not restricted yet"
            ),
        )
        .coded("landlock_old", &[("kernel", kernel), ("abi", &abi.to_string())])
    } else {
        SandboxStatus::partial(
            "linux_seccomp",
            "unsupported",
            format!("kernel {kernel} does not support Landlock"),
        )
        .coded("landlock_none", &[("kernel", kernel)])
    }
}

/// `FLASHTRANS_SANDBOX=off` (debug builds only, AC-027-17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Override {
    Off,
}

/// Pure form of [`sandbox_override`].
pub fn override_from(var: Option<&str>, debug_build: bool) -> Option<Override> {
    (debug_build && var.is_some_and(|v| v.eq_ignore_ascii_case("off"))).then_some(Override::Off)
}

/// Release builds do not even read the variable.
pub fn sandbox_override() -> Option<Override> {
    #[cfg(debug_assertions)]
    {
        override_from(std::env::var("FLASHTRANS_SANDBOX").ok().as_deref(), true)
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// Variables the sidecar gets, nothing else (AC-027-12, §6.2).
pub fn clean_env(policy: &SandboxPolicy) -> Vec<(OsString, OsString)> {
    let scratch: OsString = policy.scratch_dir.clone().into_os_string();
    let mut env: Vec<(OsString, OsString)> = Vec::new();
    #[cfg(windows)]
    {
        let root = windows::system_root();
        let sys32 = Path::new(&root).join("System32");
        env.push(("PATH".into(), sys32.into_os_string()));
        env.push(("SystemRoot".into(), root));
        // CreateProcessW with an AppContainer reads these from the block to point them at the container's own
        // folders; without them it fails with ERROR_ENVVAR_NOT_FOUND (0x800700CB, seen on the CI runner).
        // Folder paths only, no secrets (SPEC-027 AC-027-12 amendment 2026-12-10).
        for k in WINDOWS_PROFILE_ENV {
            if let Some(v) = std::env::var_os(k) {
                env.push((k.into(), v));
            }
        }
    }
    #[cfg(not(windows))]
    env.push(("PATH".into(), "/usr/bin:/bin".into()));
    for k in ["TMPDIR", "TMP", "TEMP"] {
        env.push((k.into(), scratch.clone()));
    }
    env.push(("LANG".into(), "C.UTF-8".into()));
    #[cfg(target_os = "macos")]
    {
        env.push((
            "DIRHELPER_USER_DIR_SUFFIX".into(),
            METAL_CACHE_SUFFIX.into(),
        ));
        // SPEC-044 AC-044-60: a CPU-only server must not start Metal at all
        // (`--device none` does not stop the backend from initialising).
        if policy.hide_metal {
            env.push(("GGML_METAL_DEVICES".into(), "0".into()));
        }
    }
    env
}

/// Windows: profile folders an AppContainer launch needs in the environment block (copied from the app's own).
pub const WINDOWS_PROFILE_ENV: [&str; 3] = ["USERPROFILE", "LOCALAPPDATA", "APPDATA"];

/// Names `clean_env` may produce (checked by tests).
pub const ALLOWED_ENV: [&str; 11] = [
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "PATH",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "SystemRoot",
    "DIRHELPER_USER_DIR_SUFFIX",
    "GGML_METAL_DEVICES",
];

/// Empties the scratch directory (app start) and makes sure it exists.
pub fn reset_scratch(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::create_dir_all(dir)
}

/// The backend of this OS.
pub fn os_backend() -> std::sync::Arc<dyn SandboxBackend> {
    #[cfg(target_os = "macos")]
    {
        std::sync::Arc::new(macos::SeatbeltBackend::new())
    }
    #[cfg(target_os = "linux")]
    {
        std::sync::Arc::new(linux::LinuxBackend::new())
    }
    #[cfg(windows)]
    {
        std::sync::Arc::new(windows::AppContainerBackend::new())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        std::sync::Arc::new(UnsupportedBackend)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
struct UnsupportedBackend;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
impl SandboxBackend for UnsupportedBackend {
    fn status(&self) -> SandboxStatus {
        SandboxStatus::unavailable("this operating system is not supported")
            .coded("os_unsupported", &[])
    }
    fn spawn(&self, _: &SpawnSpec, _: &SandboxPolicy) -> Result<Box<dyn ChildProc>, SandboxError> {
        Err(SandboxError::Unavailable("unsupported OS".into()))
    }
}

/// The backend the sandbox tests use. Windows tests have their own AppContainer
/// profile (`FlashTransAI.Sidecar.Test`), so a test run never touches the real
/// loopback exemption (SPEC-027 §7).
pub fn test_backend() -> std::sync::Arc<dyn SandboxBackend> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(windows::AppContainerBackend::with_profile(
            windows::TEST_PROFILE,
        ))
    }
    #[cfg(not(windows))]
    {
        os_backend()
    }
}

/// Windows CI (the runner is an administrator): exempts the *test* profile from
/// the loopback block, in this process. Other OSes: nothing to do.
pub fn grant_test_profile() -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::run_grant_helper(windows::TEST_PROFILE)
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// The backend the app uses: the OS one, or none in a debug build with
/// `FLASHTRANS_SANDBOX=off` (logged).
pub fn default_backend() -> std::sync::Arc<dyn SandboxBackend> {
    if sandbox_override().is_some() {
        tracing::warn!("sandbox disabled (debug)");
        return std::sync::Arc::new(PlainBackend::disabled());
    }
    os_backend()
}

/// Windows: runs the elevated helper once so the AppContainer may use
/// loopback (AC-027-16). Other OSes need no grant.
pub fn grant_loopback() -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::grant_loopback(windows::DEFAULT_PROFILE)
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// What a captured child wrote (SPEC-044): all of stdout (capped) and the
/// last 64 KiB of stderr.
#[derive(Default)]
struct Captured {
    stdout: Mutex<Vec<u8>>,
    /// Ring buffer: only the last `STDERR_TAIL_BYTES` stay.
    stderr: Mutex<std::collections::VecDeque<u8>>,
}

/// Longest stderr tail kept in RAM (AC-044-39).
pub const STDERR_TAIL_BYTES: usize = 64 * 1024;
/// stdout cap (`--list-devices` prints a few lines).
const STDOUT_CAP_BYTES: usize = 256 * 1024;

fn drain<R: std::io::Read + Send + 'static>(
    mut r: R,
    into: Arc<Captured>,
    is_err: bool,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            if is_err {
                let mut v = into.stderr.lock().unwrap_or_else(|p| p.into_inner());
                v.extend(&buf[..n]);
                while v.len() > STDERR_TAIL_BYTES {
                    v.pop_front();
                }
            } else {
                let mut v = into.stdout.lock().unwrap_or_else(|p| p.into_inner());
                if v.len() < STDOUT_CAP_BYTES {
                    v.extend_from_slice(&buf[..n]);
                }
            }
        }
    })
}

/// A `std::process::Child` as a `ChildProc`.
pub struct OsChild {
    child: std::process::Child,
    captured: Option<Arc<Captured>>,
    drainers: Vec<std::thread::JoinHandle<()>>,
}

impl OsChild {
    /// `capture`: the child was started with piped stdout / stderr
    /// (`SandboxPolicy::capture_output`); they are drained on two threads so the
    /// child never blocks on a full pipe.
    pub fn new(mut child: std::process::Child, capture: bool) -> Self {
        let mut drainers = Vec::new();
        let captured = capture.then(|| {
            let c = Arc::new(Captured::default());
            if let Some(o) = child.stdout.take() {
                drainers.push(drain(o, c.clone(), false));
            }
            if let Some(e) = child.stderr.take() {
                drainers.push(drain(e, c.clone(), true));
            }
            c
        });
        Self {
            child,
            captured,
            drainers,
        }
    }
}

impl ChildProc for OsChild {
    fn pid(&self) -> u32 {
        self.child.id()
    }
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
    fn exit_code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().and_then(|s| s.code())
    }
    fn output(&mut self) -> ChildOutput {
        let Some(c) = self.captured.clone() else {
            return ChildOutput::default();
        };
        // Once the process is gone the pipes end: let the readers finish so the
        // last bytes are in.
        // A grandchild that kept the pipe open must not hang us: wait for the
        // readers at most 300 ms.
        if !self.alive() {
            let until = std::time::Instant::now() + std::time::Duration::from_millis(300);
            while self.drainers.iter().any(|h| !h.is_finished())
                && std::time::Instant::now() < until
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            self.drainers.retain(|h| !h.is_finished());
        }
        let stdout = c.stdout.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let stderr: Vec<u8> = c
            .stderr
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .copied()
            .collect();
        ChildOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr_tail: String::from_utf8_lossy(&stderr).into_owned(),
        }
    }
}

impl Drop for OsChild {
    fn drop(&mut self) {
        if self.alive() {
            self.kill();
        }
    }
}

/// Marks every descriptor above stderr close-on-exec, so nothing the app (or a
/// library it uses) left open, such as a connected socket, reaches the sandboxed
/// program: a socket that is already open can be written to without `connect`.
/// Only async-signal-safe calls (runs between `fork` and `exec`); descriptors
/// std needs after the fork (its exec-error pipe) stay usable because they are
/// closed by the exec itself, not now.
#[cfg(unix)]
pub(crate) fn fd_limit() -> i32 {
    let mut r = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `r` is a valid out parameter.
    let ok = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) } == 0;
    if ok {
        (r.rlim_cur.min(65_536) as i32).max(256)
    } else {
        4096
    }
}

/// See [`fd_limit`]: `limit` is read before the fork.
#[cfg(unix)]
pub(crate) fn mark_fds_cloexec(limit: i32) {
    #[cfg(target_os = "linux")]
    {
        const SYS_CLOSE_RANGE: libc::c_long = 436;
        const CLOSE_RANGE_CLOEXEC: libc::c_uint = 4;
        // SAFETY: plain syscall, no pointers (kernel >= 5.11).
        if unsafe { libc::syscall(SYS_CLOSE_RANGE, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC) } == 0 {
            return;
        }
    }
    for fd in 3..limit {
        // SAFETY: fcntl on an arbitrary number is harmless (EBADF when unused).
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

/// Applies the cleaned environment and null stdio to `cmd`.
pub fn prepare(cmd: &mut std::process::Command, policy: &SandboxPolicy) {
    cmd.env_clear();
    for (k, v) in clean_env(policy) {
        cmd.env(k, v);
    }
    let out = || {
        if policy.capture_output {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        }
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(out())
        .stderr(out());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_027_17_override_only_in_debug_builds() {
        assert_eq!(override_from(Some("off"), true), Some(Override::Off));
        assert_eq!(override_from(Some("OFF"), true), Some(Override::Off));
        assert_eq!(override_from(Some("on"), true), None);
        assert_eq!(override_from(None, true), None);
        // A release build ignores the variable.
        assert_eq!(override_from(Some("off"), false), None);
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn ac_027_17_release_profile_never_reads_the_variable() {
        // SAFETY: single purpose test variable.
        unsafe { std::env::set_var("FLASHTRANS_SANDBOX", "off") };
        assert_eq!(sandbox_override(), None);
    }

    #[test]
    fn ac_027_15_no_landlock_means_partial_with_the_network_still_isolated() {
        let st = status_for_landlock(0, "5.4");
        assert_eq!(st.state, SandboxState::Partial);
        assert_eq!(st.network, "isolated");
        assert_eq!(st.files, "unsupported");
        assert_eq!(st.mechanism.as_deref(), Some("linux_seccomp"));
        assert_eq!(
            st.detail.as_deref(),
            Some("kernel 5.4 does not support Landlock")
        );
        assert!(!st.blocks_start());
        let st = status_for_landlock(4, "6.8");
        assert_eq!(st.state, SandboxState::Partial);
        assert_eq!(st.mechanism.as_deref(), Some("linux_seccomp_landlock"));
        assert_eq!(
            (st.network.as_str(), st.files.as_str()),
            ("isolated", "isolated")
        );
        assert!(
            st.detail
                .as_deref()
                .unwrap_or("")
                .contains("cannot restrict the address")
        );
        // ABI 1..3: files only, so "partial", not "active".
        let st = status_for_landlock(2, "5.19");
        assert_eq!(st.state, SandboxState::Partial);
        assert_eq!(st.files, "isolated");
        assert!(st.detail.as_deref().unwrap_or("").contains("ABI 2"));
    }

    #[test]
    fn ac_027_18_status_blocks_start_only_when_unavailable() {
        assert!(SandboxStatus::unavailable("x").blocks_start());
        assert!(!SandboxStatus::disabled().blocks_start());
    }

    #[test]
    fn ac_027_12_clean_env_is_the_allow_list() {
        let p = SandboxPolicy {
            program: "/x/llama-server".into(),
            read_paths: vec![],
            scratch_dir: "/tmp/scratch".into(),
            listen_port: None,
            metal_cache_dir: None,
            ..Default::default()
        };
        let env = clean_env(&p);
        for (k, _) in &env {
            assert!(ALLOWED_ENV.contains(&k.to_str().unwrap()), "{k:?}");
        }
        let get = |n: &str| {
            env.iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.to_string_lossy().into_owned())
        };
        assert_eq!(get("TMPDIR").as_deref(), Some("/tmp/scratch"));
        assert_eq!(get("TMP").as_deref(), Some("/tmp/scratch"));
        assert_eq!(get("TEMP").as_deref(), Some("/tmp/scratch"));
        assert_eq!(get("LANG").as_deref(), Some("C.UTF-8"));
        assert!(get("HTTPS_PROXY").is_none() && get("LD_PRELOAD").is_none());
        // Profile folders only on Windows (AppContainer launch needs them), never elsewhere.
        for k in WINDOWS_PROFILE_ENV {
            assert!(ALLOWED_ENV.contains(&k));
            if cfg!(windows) {
                assert_eq!(get(k).map(|v| v.into()), std::env::var_os(k), "{k}");
            } else {
                assert!(get(k).is_none(), "{k}");
            }
        }
    }

    #[test]
    fn ac_027_09_reset_scratch_empties_the_dir() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("sidecar-tmp");
        std::fs::create_dir_all(&s).unwrap();
        std::fs::write(s.join("old"), b"x").unwrap();
        reset_scratch(&s).unwrap();
        assert!(s.is_dir());
        assert_eq!(std::fs::read_dir(&s).unwrap().count(), 0);
    }

    fn rules(profile: &str) -> Vec<String> {
        profile
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with(";;"))
            .collect()
    }

    /// SPEC-044 AC-044-52: one profile for `cpu`, `gpu`, `hybrid` and
    /// `--list-devices`: the one of before SPEC-027 §4.5 plus the two cache rules.
    #[test]
    fn ac_044_52_one_profile_with_only_the_two_cache_rules_added() {
        let new = include_str!("../../resources/sandbox/llama-server.sb");
        let old = include_str!("../../tests/fixtures/llama-server.before-spec027-4_5.sb");
        let (n, o) = (rules(new), rules(old));
        assert!(o.iter().all(|l| n.contains(l)));
        assert_eq!(n.len(), o.len() + 2);
        // The profile has no parameter that depends on the device.
        for bad in ["GPU_ACCESS", "HIDE_METAL", "gpu_access"] {
            assert!(!new.contains(bad));
        }
    }

    #[test]
    fn ac_027_72_profile_adds_exactly_the_two_metal_cache_rules() {
        let new = include_str!("../../resources/sandbox/llama-server.sb");
        let old = include_str!("../../tests/fixtures/llama-server.before-spec027-4_5.sb");
        let (n, o) = (rules(new), rules(old));
        for l in &o {
            assert!(n.contains(l), "old rule changed or removed: {l}");
        }
        let added: Vec<&String> = n.iter().filter(|l| !o.contains(l)).collect();
        assert_eq!(
            added,
            vec![
                r#"(allow mach-lookup (global-name "com.apple.bsd.dirhelper"))"#,
                r#"(allow file-read* file-write* (subpath (param "METAL_CACHE")))"#,
            ]
        );
        for bad in [
            "com.apple.metal",
            "DARWIN_USER_CACHE_DIR",
            "/var/folders",
            "dnssd",
            "analyticsd",
            "opendirectoryd",
        ] {
            assert!(!n.iter().any(|l| l.contains(bad)), "{bad}");
        }
        let net = |v: &[String]| v.iter().filter(|l| l.contains("network")).count();
        assert_eq!(net(&n), net(&o));
        let writes: Vec<&String> = n.iter().filter(|l| l.contains("file-write")).collect();
        assert_eq!(writes.len(), 3, "{writes:?}");
    }

    #[test]
    fn ac_027_73_clean_env_has_the_dirhelper_suffix_on_macos_only() {
        let p = SandboxPolicy {
            program: "/x/llama-server".into(),
            read_paths: vec![],
            scratch_dir: "/tmp/scratch".into(),
            listen_port: None,
            metal_cache_dir: None,
            ..Default::default()
        };
        let v = clean_env(&p)
            .into_iter()
            .find(|(k, _)| k == "DIRHELPER_USER_DIR_SUFFIX")
            .map(|(_, v)| v.to_string_lossy().into_owned());
        if cfg!(target_os = "macos") {
            assert_eq!(
                v.as_deref(),
                Some("io.github.nihs-labs.flashtransai.sidecar")
            );
        } else {
            assert!(v.is_none());
        }
        // The cpu-only variable is SPEC-044 (no device mode in the code yet).
        assert!(!clean_env(&p).iter().any(|(k, _)| k == "GGML_METAL_DEVICES"));
    }

    #[test]
    fn ac_027_73_cache_dir_is_created_under_the_user_cache_and_outside_scratch() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("C");
        std::fs::create_dir_all(&user).unwrap();
        let scratch = d.path().join("sidecar-tmp");
        let got = prepare_metal_cache(Some(&user), &scratch);
        assert!(got.is_dir());
        assert_eq!(
            got,
            std::fs::canonicalize(user.join("io.github.nihs-labs.flashtransai.sidecar")).unwrap()
        );
        assert!(!got.starts_with(scratch));
    }

    #[test]
    fn ac_027_74_reset_scratch_keeps_the_metal_cache() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("C");
        std::fs::create_dir_all(&user).unwrap();
        let scratch = d.path().join("sidecar-tmp");
        let cache = prepare_metal_cache(Some(&user), &scratch);
        std::fs::write(cache.join("marker"), b"m").unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::write(scratch.join("old"), b"x").unwrap();
        reset_scratch(&scratch).unwrap();
        assert!(cache.join("marker").exists());
        assert!(!scratch.join("old").exists());
    }

    #[test]
    fn ac_027_77_falls_back_to_a_per_session_dir_when_the_cache_cannot_be_made() {
        let d = tempfile::tempdir().unwrap();
        let scratch = d.path().join("sidecar-tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        // A regular file where the directory should go: create_dir_all fails.
        let blocked = d.path().join("C");
        std::fs::write(&blocked, b"file").unwrap();
        let got = prepare_metal_cache(Some(&blocked), &scratch);
        assert_eq!(
            got,
            std::fs::canonicalize(&scratch).unwrap().join("metal-cache")
        );
        assert!(got.is_dir());
        // No user cache dir at all (confstr failed): same fallback.
        assert!(prepare_metal_cache(None, &scratch).ends_with("metal-cache"));
    }

    /// SPEC-044 AC-044-39: only the last 64 KiB of stderr stays in RAM.
    #[cfg(unix)]
    #[test]
    fn ac_044_39_stderr_is_kept_to_its_last_64_kib_and_stdout_is_read() {
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args([
            "-c",
            "echo out; head -c 300000 /dev/zero | tr '\\0' x >&2; echo END >&2",
        ]);
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let child = cmd.spawn().expect("sh");
        let mut c = OsChild::new(child, true);
        for _ in 0..200 {
            if !c.alive() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let out = c.output();
        assert_eq!(out.stdout.trim(), "out");
        assert_eq!(out.stderr_tail.len(), STDERR_TAIL_BYTES);
        assert!(out.stderr_tail.trim_end().ends_with("END"));
        // Not captured = nothing kept.
        let child = std::process::Command::new("/bin/sh")
            .args(["-c", "echo hi >&2"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("sh");
        let mut c = OsChild::new(child, false);
        assert_eq!(c.output(), ChildOutput::default());
    }
}
