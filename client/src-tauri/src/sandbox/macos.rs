//! macOS: Seatbelt through `/usr/bin/sandbox-exec` (SPEC-027 §6.3, Q5).
//!
//! The profile is compiled into the app (`resources/sandbox/llama-server.sb`)
//! and handed over with `-p`, so no file can be swapped. `sandbox-exec`
//! replaces itself with the program, so there is no extra process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use super::{
    OsChild, SandboxBackend, SandboxError, SandboxPolicy, SandboxStatus, SpawnSpec, prepare,
};
use crate::translate::llama::ChildProc;

const PROFILE: &str = include_str!("../../resources/sandbox/llama-server.sb");
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

pub struct SeatbeltBackend {
    status: OnceLock<SandboxStatus>,
}

impl SeatbeltBackend {
    pub fn new() -> Self {
        Self {
            status: OnceLock::new(),
        }
    }
}

impl Default for SeatbeltBackend {
    fn default() -> Self {
        Self::new()
    }
}

/// `sandbox-exec` must exist and really apply a profile on this machine.
fn check() -> SandboxStatus {
    if !std::path::Path::new(SANDBOX_EXEC).exists() {
        return SandboxStatus::unavailable("macOS has no sandbox-exec")
            .coded("macos_no_sandbox_exec", &[]);
    }
    let ok = Command::new(SANDBOX_EXEC)
        .args([
            "-p",
            "(version 1)(allow default)(deny network*)",
            "/usr/bin/true",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        // Never "active": Seatbelt pins the port but cannot tell the bind
        // address, so the server could still listen on 0.0.0.0 at its own
        // port (SPEC-027 AC-027-07, ADR-009). Outgoing connections are blocked.
        SandboxStatus::partial(
            "macos_seatbelt",
            "isolated",
            "Seatbelt can only restrict the port, not the address: the translation model may still listen on any interface, only on the chosen port",
        )
        .coded("seatbelt_addr", &[])
    } else {
        SandboxStatus::unavailable("sandbox-exec could not apply the profile on this machine")
            .coded("macos_profile_failed", &[])
    }
}

/// The directories the profile gets as `-D` values.
struct Dirs {
    bin: PathBuf,
    model: PathBuf,
    scratch: PathBuf,
    metal_cache: PathBuf,
}

/// Name of the per-session Metal cache inside scratch (fallback, AC-027-77).
const METAL_CACHE_FALLBACK: &str = "metal-cache";

/// Validates and (re)creates the two writable directories. Both must be real
/// directories of ours at their own canonical path, so a symlink put there by
/// a hijacked sidecar can never become a `-D` write grant (SPEC-027 §6.3).
fn writable_dirs(policy: &SandboxPolicy) -> Result<(PathBuf, PathBuf), SandboxError> {
    let err = |what: &str, e: std::io::Error| {
        SandboxError::Spawn(format!("unsafe {what} directory: {:?}", e.kind()))
    };
    let refuse = |what: &str, msg: &str| SandboxError::Spawn(format!("unsafe {what}: {msg}"));
    let scratch = super::secure_private_dir(&policy.scratch_dir).map_err(|e| err("scratch", e))?;
    let metal = match &policy.metal_cache_dir {
        None => scratch.join(METAL_CACHE_FALLBACK),
        Some(p) => {
            match p.file_name().and_then(|n| n.to_str()) {
                Some(super::METAL_CACHE_SUFFIX) => {}
                Some(METAL_CACHE_FALLBACK) => {
                    if p.parent() != Some(scratch.as_path()) {
                        return Err(refuse("Metal cache", "fallback is not inside scratch"));
                    }
                }
                _ => return Err(refuse("Metal cache", "unexpected directory name")),
            }
            p.clone()
        }
    };
    let metal = super::secure_private_dir(&metal).map_err(|e| err("Metal cache", e))?;
    Ok((scratch, metal))
}

/// `sandbox-exec` argument list (AC-027-73).
fn sandbox_exec_args(
    d: &Dirs,
    program: &Path,
    listen_port: Option<u16>,
    args: &[String],
) -> Vec<OsString> {
    let mut v: Vec<OsString> = vec!["-p".into(), PROFILE.into()];
    for (k, val) in [
        ("BIN_DIR", d.bin.display().to_string()),
        ("MODEL_DIR", d.model.display().to_string()),
        ("SCRATCH", d.scratch.display().to_string()),
        ("METAL_CACHE", d.metal_cache.display().to_string()),
        ("PROGRAM", program.display().to_string()),
        (
            "LISTEN_PORT",
            listen_port.map_or("*".to_string(), |p| p.to_string()),
        ),
    ] {
        v.push("-D".into());
        v.push(format!("{k}={val}").into());
    }
    v.push(program.into());
    v.extend(args.iter().map(OsString::from));
    v
}

impl SandboxBackend for SeatbeltBackend {
    fn status(&self) -> SandboxStatus {
        self.status.get_or_init(check).clone()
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
        let (bin, model, _) = policy.canonical_dirs();
        let (scratch, metal_cache) = writable_dirs(policy)?;
        let program = std::fs::canonicalize(&spec.program).unwrap_or_else(|_| spec.program.clone());
        let mut cmd = Command::new(SANDBOX_EXEC);
        cmd.args(sandbox_exec_args(
            &Dirs {
                bin,
                model,
                scratch,
                metal_cache,
            },
            &program,
            policy.listen_port,
            &spec.args,
        ));
        prepare(&mut cmd, policy);
        // SAFETY: the closure only calls async-signal-safe functions.
        unsafe {
            use std::os::unix::process::CommandExt;
            let limit = super::fd_limit();
            cmd.pre_exec(move || {
                super::mark_fds_cloexec(limit);
                Ok(())
            });
        }
        let child = cmd
            .spawn()
            .map_err(|e| SandboxError::Spawn(e.to_string()))?;
        Ok(Box::new(OsChild::new(child, policy.capture_output)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(scratch: &Path, metal: Option<PathBuf>) -> SandboxPolicy {
        SandboxPolicy {
            program: PathBuf::from("/x/llama-server"),
            read_paths: vec![],
            scratch_dir: scratch.to_path_buf(),
            listen_port: Some(1),
            metal_cache_dir: metal,
            ..Default::default()
        }
    }

    fn tmp() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        (d, root)
    }

    fn is_link(p: &Path) -> bool {
        std::fs::symlink_metadata(p)
            .unwrap()
            .file_type()
            .is_symlink()
    }

    #[test]
    fn ac_027_73_argv_carries_the_canonical_metal_cache() {
        let (_d, root) = tmp();
        let cache = root
            .join("C")
            .join("io.github.nihs-labs.flashtransai.sidecar");
        std::fs::create_dir_all(root.join("C")).unwrap();
        let (scratch, metal) =
            writable_dirs(&policy(&root.join("sidecar-tmp"), Some(cache.clone()))).unwrap();
        assert_eq!(metal, cache);
        let argv = sandbox_exec_args(
            &Dirs {
                bin: "/b".into(),
                model: "/m".into(),
                scratch,
                metal_cache: metal.clone(),
            },
            Path::new("/b/llama-server"),
            Some(5),
            &["--port".into(), "5".into()],
        );
        let argv: Vec<String> = argv
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(argv.contains(&format!("METAL_CACHE={}", metal.display())));
        assert!(argv.contains(&"LISTEN_PORT=5".to_string()));
        assert_eq!(argv.last().map(String::as_str), Some("5"));
    }

    #[test]
    fn ac_027_72_policy_with_a_dangerous_metal_cache_is_refused() {
        let (_d, root) = tmp();
        let scratch = root.join("sidecar-tmp");
        let home = std::env::var("HOME").unwrap();
        for bad in [
            "/",
            "",
            "relative/io.github.nihs-labs.flashtransai.sidecar",
            "/tmp",
            home.as_str(),
            "/Users",
            "/private/var/folders",
        ] {
            let r = writable_dirs(&policy(&scratch, Some(PathBuf::from(bad))));
            assert!(r.is_err(), "{bad:?} must be refused");
        }
        // Right name but a metal-cache outside scratch.
        let outside = root.join("metal-cache");
        assert!(writable_dirs(&policy(&scratch, Some(outside))).is_err());
    }

    #[test]
    fn ac_027_73_symlinked_cache_dir_is_replaced_not_followed() {
        let (_d, root) = tmp();
        let user = root.join("C");
        std::fs::create_dir_all(&user).unwrap();
        let cache = user.join("io.github.nihs-labs.flashtransai.sidecar");
        let home = std::env::var("HOME").unwrap();
        for target in ["/".to_string(), home] {
            let _ = std::fs::remove_dir(&cache);
            let _ = std::fs::remove_file(&cache);
            std::os::unix::fs::symlink(&target, &cache).unwrap();
            let (_, metal) =
                writable_dirs(&policy(&root.join("sidecar-tmp"), Some(cache.clone()))).unwrap();
            assert_eq!(metal, cache);
            assert!(!is_link(&cache));
            assert!(cache.is_dir());
        }
    }

    #[test]
    fn ac_027_77_symlinked_fallback_and_scratch_are_replaced_not_followed() {
        let (_d, root) = tmp();
        let scratch = root.join("sidecar-tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        std::os::unix::fs::symlink("/", scratch.join("metal-cache")).unwrap();
        let (s, m) = writable_dirs(&policy(&scratch, None)).unwrap();
        assert_eq!(m, s.join("metal-cache"));
        assert!(!is_link(&m));
        let home = std::env::var("HOME").unwrap();
        for target in ["/".to_string(), home] {
            std::fs::remove_dir_all(&scratch).unwrap();
            std::os::unix::fs::symlink(&target, &scratch).unwrap();
            let (s, m) = writable_dirs(&policy(&scratch, None)).unwrap();
            assert_eq!(s, scratch);
            assert!(!is_link(&scratch));
            assert!(m.starts_with(&s));
            assert!(Path::new(&target).exists());
        }
    }

    #[test]
    fn ac_027_77_prepare_does_not_follow_a_symlink_to_root() {
        let (_d, root) = tmp();
        let user = root.join("C");
        std::fs::create_dir_all(&user).unwrap();
        std::os::unix::fs::symlink("/", user.join("io.github.nihs-labs.flashtransai.sidecar"))
            .unwrap();
        let got = crate::sandbox::prepare_metal_cache(Some(&user), &root.join("sidecar-tmp"));
        assert_ne!(got, PathBuf::from("/"));
        assert!(!is_link(&got));
    }

    #[test]
    fn ac_027_73_group_writable_dir_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, root) = tmp();
        let d = root.join("sidecar-tmp");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        crate::sandbox::secure_private_dir(&d).unwrap();
        let mode = std::fs::metadata(&d).unwrap().permissions().mode();
        assert_eq!(mode & 0o022, 0);
    }
}
