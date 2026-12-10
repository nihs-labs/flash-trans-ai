//! Linux: seccomp-bpf (always) + Landlock (when the kernel has it)
//! (SPEC-027 §6.3).
//!
//! Applied in the child between `fork` and `exec` (`pre_exec`). Everything
//! that allocates (the BPF program, the Landlock ruleset and its directory
//! descriptors) is prepared in the parent before the fork; the child only
//! calls `prctl` / `landlock_restrict_self`.
//!
//! - seccomp: see `bpf.rs` (no outgoing connection of any kind, no ptrace).
//! - Landlock ABI >= 1: no writes outside the scratch directory, `exec` only
//!   from the program's directory and the system library directories (the
//!   dynamic loader), reads are not restricted (SPEC-027 Q12). ABI >= 4 also
//!   denies TCP `connect` (second layer). ABI >= 6 scopes signals and abstract
//!   Unix sockets to the sandbox.
//! - Without Landlock the app process sets `PR_SET_DUMPABLE=0`, so
//!   `/proc/<pid>/mem` of the app is closed to the child (AC-027-11).

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use super::bpf::{self, SockFilter};
use super::{
    OsChild, SandboxBackend, SandboxError, SandboxPolicy, SandboxStatus, SpawnSpec, prepare,
    status_for_landlock,
};
use crate::translate::llama::ChildProc;

const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
const SYS_LANDLOCK_ADD_RULE: libc::c_long = 445;
const SYS_LANDLOCK_RESTRICT_SELF: libc::c_long = 446;
const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
const LANDLOCK_RULE_PATH_BENEATH: libc::c_int = 1;

const FS_EXECUTE: u64 = 1 << 0;
const FS_WRITE_FILE: u64 = 1 << 1;
const FS_REMOVE_DIR: u64 = 1 << 4;
const FS_REMOVE_FILE: u64 = 1 << 5;
const FS_MAKE_ALL: u64 = 0b1_1111_1100_0000; // MAKE_CHAR .. MAKE_SYM (bits 6..=12)
const FS_REFER: u64 = 1 << 13;
const FS_TRUNCATE: u64 = 1 << 14;
const NET_BIND_TCP: u64 = 1 << 0;
const NET_CONNECT_TCP: u64 = 1 << 1;
const LANDLOCK_RULE_NET_PORT: libc::c_int = 2;
const SCOPE_ABSTRACT_UNIX: u64 = 1 << 0;
const SCOPE_SIGNAL: u64 = 1 << 1;

const PR_SET_DUMPABLE: libc::c_int = 4;
const PR_SET_NO_NEW_PRIVS: libc::c_int = 38;
const PR_GET_SECCOMP: libc::c_int = 21;
const PR_SET_SECCOMP: libc::c_int = 22;
const SECCOMP_MODE_FILTER: libc::c_ulong = 2;

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

#[repr(C)]
#[derive(Default)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

#[repr(C)]
struct NetPort {
    allowed_access: u64,
    port: u64,
}

#[repr(C, packed)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

/// Landlock ABI of the running kernel; 0 = none (not built in, or not enabled
/// in the LSM list).
pub fn landlock_abi() -> i32 {
    // SAFETY: querying the ABI version takes no pointers.
    let r = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<RulesetAttr>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    if r < 0 { 0 } else { r as i32 }
}

fn seccomp_available() -> bool {
    // SAFETY: PR_GET_SECCOMP has no pointer arguments.
    bpf::native_arch().is_some() && unsafe { libc::prctl(PR_GET_SECCOMP) } >= 0
}

fn kernel_release() -> String {
    // SAFETY: `uname` fills a plain struct.
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut u) } != 0 {
        return "?".into();
    }
    // SAFETY: `release` is a NUL-terminated C string after a successful uname.
    let rel = unsafe { std::ffi::CStr::from_ptr(u.release.as_ptr()) }.to_string_lossy();
    // "5.15.0-91-generic" -> "5.15"
    rel.split(['.', '-']).take(2).collect::<Vec<_>>().join(".")
}

pub struct LinuxBackend {
    /// Set when a Landlock ruleset could not be built: the status then says
    /// so ("Bật một phần") instead of claiming Landlock.
    degraded: std::sync::Mutex<Option<String>>,
    /// Test hook: answer for `landlock_abi()`.
    abi_override: Option<i32>,
}

impl LinuxBackend {
    pub fn new() -> Self {
        Self {
            degraded: std::sync::Mutex::new(None),
            abi_override: None,
        }
    }

    /// For tests (AC-027-15: a kernel without Landlock).
    pub fn with_landlock_abi(abi: i32) -> Self {
        Self {
            degraded: std::sync::Mutex::new(None),
            abi_override: Some(abi),
        }
    }

    fn abi(&self) -> i32 {
        self.abi_override.unwrap_or_else(landlock_abi)
    }
}

impl Default for LinuxBackend {
    fn default() -> Self {
        Self::new()
    }
}

/// An open directory / file used as a Landlock rule anchor.
fn open_path(p: &Path) -> Option<OwnedFd> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: plain open(2) of a NUL-terminated path.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    // SAFETY: `fd` is a fresh descriptor we own.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn add_rule(ruleset: &OwnedFd, path: &Path, access: u64) -> Result<(), String> {
    let fd = open_path(path).ok_or_else(|| format!("could not open {}", path.display()))?;
    let attr = PathBeneath {
        allowed_access: access,
        parent_fd: fd.as_raw_fd(),
    };
    // SAFETY: `attr` outlives the call; both descriptors are open.
    let r = unsafe {
        libc::syscall(
            SYS_LANDLOCK_ADD_RULE,
            ruleset.as_raw_fd(),
            LANDLOCK_RULE_PATH_BENEATH,
            &attr as *const PathBeneath,
            0u32,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(format!("landlock_add_rule {}", path.display()))
    }
}

fn add_port_rule(ruleset: &OwnedFd, port: u16) -> Result<(), String> {
    let attr = NetPort {
        allowed_access: NET_BIND_TCP,
        port: u64::from(port),
    };
    // SAFETY: `attr` outlives the call.
    let r = unsafe {
        libc::syscall(
            SYS_LANDLOCK_ADD_RULE,
            ruleset.as_raw_fd(),
            LANDLOCK_RULE_NET_PORT,
            &attr as *const NetPort,
            0u32,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err("landlock_add_rule (listening port)".into())
    }
}

/// Builds the Landlock ruleset of `policy`. Any step that fails (other than a
/// system directory that does not exist) is an error: the caller then says the
/// sandbox has no Landlock instead of pretending it has.
fn build_ruleset(abi: i32, policy: &SandboxPolicy) -> Result<OwnedFd, String> {
    let mut write = FS_WRITE_FILE | FS_REMOVE_DIR | FS_REMOVE_FILE | FS_MAKE_ALL;
    let mut handled = FS_EXECUTE | write;
    if abi >= 2 {
        handled |= FS_REFER;
        write |= FS_REFER;
    }
    if abi >= 3 {
        handled |= FS_TRUNCATE;
        write |= FS_TRUNCATE;
    }
    let mut attr = RulesetAttr {
        handled_access_fs: handled,
        ..RulesetAttr::default()
    };
    let mut size = 8usize;
    if abi >= 4 {
        // No TCP connect at all; bind only to the chosen port (when there is one).
        attr.handled_access_net = NET_CONNECT_TCP;
        if policy.listen_port.is_some() {
            attr.handled_access_net |= NET_BIND_TCP;
        }
        size = 16;
    }
    if abi >= 6 {
        attr.scoped = SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL;
        size = 24;
    }
    // SAFETY: `attr` is a valid `landlock_ruleset_attr` of `size` bytes.
    let fd = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            &attr as *const RulesetAttr,
            size,
            0u32,
        )
    };
    if fd < 0 {
        return Err("landlock_create_ruleset".into());
    }
    // SAFETY: a fresh descriptor we own.
    let ruleset = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let (bin, _model, scratch) = policy.canonical_dirs();
    // exec: the program's directory (required) and the directories of the
    // dynamic loader (some may not exist).
    add_rule(&ruleset, &bin, FS_EXECUTE)?;
    let loader = ["/lib", "/lib64", "/usr/lib", "/usr/lib64"]
        .iter()
        .filter(|d| Path::new(d).exists())
        .map(|d| add_rule(&ruleset, Path::new(d), FS_EXECUTE))
        .collect::<Result<Vec<_>, _>>();
    loader?;
    // write: the scratch dir, and /dev/null (a file: file rights only).
    add_rule(&ruleset, &scratch, write)?;
    let mut null = FS_WRITE_FILE;
    if abi >= 3 {
        null |= FS_TRUNCATE;
    }
    add_rule(&ruleset, Path::new("/dev/null"), null)?;
    if abi >= 4
        && let Some(port) = policy.listen_port
    {
        add_port_rule(&ruleset, port)?;
    }
    Ok(ruleset)
}

impl SandboxBackend for LinuxBackend {
    fn status(&self) -> SandboxStatus {
        if !seccomp_available() {
            return SandboxStatus::unavailable(
                "the kernel does not support seccomp (or the CPU architecture is not supported)",
            )
            .coded("linux_no_seccomp", &[]);
        }
        if let Some(why) = self
            .degraded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return SandboxStatus::partial(
                "linux_seccomp",
                "unsupported",
                format!("Landlock could not be applied ({why})"),
            )
            .coded("landlock_failed", &[("why", &why)]);
        }
        status_for_landlock(self.abi(), &kernel_release())
    }

    fn spawn(
        &self,
        spec: &SpawnSpec,
        policy: &SandboxPolicy,
    ) -> Result<Box<dyn ChildProc>, SandboxError> {
        let st = self.status();
        if st.blocks_start() {
            return Err(SandboxError::Unavailable(st.detail.unwrap_or_default()));
        }
        let Some(arch) = bpf::native_arch() else {
            return Err(SandboxError::Unavailable(
                "the CPU architecture is not supported".into(),
            ));
        };
        std::fs::create_dir_all(&policy.scratch_dir)
            .map_err(|e| SandboxError::Spawn(e.to_string()))?;
        // Everything below is prepared before the fork.
        let program = bpf::build(arch);
        let abi = self.abi();
        let ruleset = if abi >= 1 {
            match build_ruleset(abi, policy) {
                Ok(r) => Some(r),
                Err(why) => {
                    tracing::warn!(%why, "Landlock ruleset failed; seccomp only");
                    *self.degraded.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                    None
                }
            }
        } else {
            None
        };
        if ruleset.is_none() {
            // No Landlock: keep the child out of our memory (AC-027-11).
            // SAFETY: prctl with plain integers.
            unsafe { libc::prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) };
        }
        let ruleset_fd = ruleset.as_ref().map(|r| r.as_raw_fd());
        let fd_limit = super::fd_limit();

        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args);
        prepare(&mut cmd, policy);
        // SAFETY: the closure only makes async-signal-safe syscalls on memory
        // that was allocated before the fork.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if let Some(fd) = ruleset_fd
                    && libc::syscall(SYS_LANDLOCK_RESTRICT_SELF, fd, 0u32) != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                // After the ruleset is applied (its fd is no longer needed): nothing
                // inherited from the app may stay open in the sandbox.
                super::mark_fds_cloexec(fd_limit);
                let prog = SockFprog {
                    len: program.len() as u16,
                    filter: program.as_ptr(),
                };
                if libc::prctl(
                    PR_SET_SECCOMP,
                    SECCOMP_MODE_FILTER,
                    &prog as *const SockFprog,
                    0,
                    0,
                ) != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd
            .spawn()
            .map_err(|e| SandboxError::Spawn(e.to_string()))?;
        drop(ruleset);
        Ok(Box::new(OsChild::new(child, policy.capture_output)))
    }
}
