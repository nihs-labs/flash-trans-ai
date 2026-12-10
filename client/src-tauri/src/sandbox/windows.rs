//! Windows: AppContainer without capabilities (SPEC-027 §6.3).
//!
//! The process gets the AppContainer SID of `FlashTransAI.Sidecar` and no
//! capability (no `internetClient`, no `privateNetworkClientServer`), so it
//! has no outgoing network and no DNS. An AppContainer cannot be reached on
//! loopback by default; a one-time, per-machine exemption
//! (`NetworkIsolationSetAppContainerConfig`, needs admin) lets the app talk to
//! its own server. A job object (kill on close, one process) stops it from
//! starting other programs.

use std::collections::HashSet;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::WindowsFirewall::{
    NetworkIsolationGetAppContainerConfig, NetworkIsolationSetAppContainerConfig,
};
use windows::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW,
    SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, EqualSid, FreeSid, PSID, SECURITY_CAPABILITIES,
    SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
    ResumeThread, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{PCWSTR, PWSTR, w};

use super::consent::{Consent, Elevator};
use super::{SandboxBackend, SandboxError, SandboxPolicy, SandboxStatus, SpawnSpec, clean_env};
use crate::translate::llama::ChildProc;

/// AppContainer profile of the app; tests use their own so a test run never
/// touches the real exemption (SPEC-027 §7).
pub const DEFAULT_PROFILE: &str = "FlashTransAI.Sidecar";
pub const TEST_PROFILE: &str = "FlashTransAI.Sidecar.Test";
/// `--grant-sidecar-loopback --profile <name>`
pub const PROFILE_FLAG: &str = "--profile";
const PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES: usize = 0x0002_0009;
const STILL_ACTIVE: u32 = 259;
const GENERIC_READ_EXECUTE: u32 = 0x8000_0000 | 0x2000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
/// Command line of the elevated helper (run by `main`).
pub const GRANT_FLAG: &str = "--grant-sidecar-loopback";

/// `C:\Windows` from the OS (`GetSystemWindowsDirectoryW`), not from the
/// environment of the app.
pub fn system_root() -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut buf = [0u16; 260];
    // SAFETY: the buffer is valid for its whole length.
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() {
        return "C:\\Windows".into();
    }
    std::ffi::OsString::from_wide(&buf[..n])
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// The AppContainer SID of the sidecar; the profile is created on first use
/// (no admin needed).
struct Sid(PSID);

// SAFETY: a SID is immutable data owned by this value.
unsafe impl Send for Sid {}
unsafe impl Sync for Sid {}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: the SID came from CreateAppContainerProfile / Derive…
        unsafe {
            let _ = FreeSid(self.0);
        }
    }
}

fn app_container_sid(profile: &str) -> Result<Sid, String> {
    let name = wide(std::ffi::OsStr::new(profile));
    let profile_name = PCWSTR(name.as_ptr());
    // SAFETY: plain Win32 calls with valid wide strings.
    unsafe {
        match CreateAppContainerProfile(
            profile_name,
            w!("FlashTransAI model sandbox"),
            w!("Runs the translation model without network access"),
            None,
        ) {
            Ok(sid) => Ok(Sid(sid)),
            Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => {
                DeriveAppContainerSidFromAppContainerName(profile_name)
                    .map(Sid)
                    .map_err(|e| e.to_string())
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Adds an allow ACE for the AppContainer on `path` (idempotent).
fn grant(path: &Path, sid: &Sid, access: u32) -> Result<(), String> {
    let name = wide(path.as_os_str());
    let mut old: *mut ACL = std::ptr::null_mut();
    let mut sd = windows::Win32::Security::PSECURITY_DESCRIPTOR::default();
    // SAFETY: out parameters are valid; `name` is NUL-terminated.
    unsafe {
        let r = GetNamedSecurityInfoW(
            PCWSTR(name.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut old),
            None,
            &mut sd,
        );
        if r != WIN32_ERROR(0) {
            return Err(format!("GetNamedSecurityInfo {r:?}"));
        }
        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: access,
            grfAccessMode: SET_ACCESS,
            grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                ptstrName: PWSTR(sid.0.0 as *mut u16),
                ..Default::default()
            },
        };
        let mut new: *mut ACL = std::ptr::null_mut();
        let r = SetEntriesInAclW(Some(&[ea]), Some(old), &mut new);
        let result = if r != WIN32_ERROR(0) {
            Err(format!("SetEntriesInAcl {r:?}"))
        } else {
            let r = SetNamedSecurityInfoW(
                PCWSTR(name.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(new),
                None,
            );
            if r != WIN32_ERROR(0) {
                Err(format!("SetNamedSecurityInfo {r:?}"))
            } else {
                Ok(())
            }
        };
        if !new.is_null() {
            let _ = LocalFree(Some(HLOCAL(new as *mut c_void)));
        }
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        result
    }
}

/// Is the AppContainer already exempt from the loopback block?
fn loopback_exempt_now(profile: &str) -> bool {
    let Ok(sid) = app_container_sid(profile) else {
        return false;
    };
    let mut n = 0u32;
    let mut list: *mut SID_AND_ATTRIBUTES = std::ptr::null_mut();
    // SAFETY: out parameters are valid; the list is read within `n` entries.
    unsafe {
        if NetworkIsolationGetAppContainerConfig(&mut n, &mut list) != 0 {
            return false;
        }
        let found = (0..n as usize).any(|i| EqualSid((*list.add(i)).Sid, sid.0).is_ok());
        if !list.is_null() {
            let _ = LocalFree(Some(HLOCAL(list as *mut c_void)));
        }
        found
    }
}

/// Runs in the elevated helper process: adds our SID to the exempt list
/// (the call replaces the whole list, so the existing entries are kept).
pub fn run_grant_helper(profile: &str) -> Result<(), String> {
    let sid = app_container_sid(profile)?;
    let mut n = 0u32;
    let mut list: *mut SID_AND_ATTRIBUTES = std::ptr::null_mut();
    // SAFETY: out parameters are valid; entries are copied before the free.
    unsafe {
        if NetworkIsolationGetAppContainerConfig(&mut n, &mut list) != 0 {
            return Err("NetworkIsolationGetAppContainerConfig failed".into());
        }
        let mut all: Vec<SID_AND_ATTRIBUTES> = (0..n as usize).map(|i| *list.add(i)).collect();
        if !all.iter().any(|e| EqualSid(e.Sid, sid.0).is_ok()) {
            all.push(SID_AND_ATTRIBUTES {
                Sid: sid.0,
                Attributes: 0,
            });
        }
        let r = NetworkIsolationSetAppContainerConfig(&all);
        if !list.is_null() {
            let _ = LocalFree(Some(HLOCAL(list as *mut c_void)));
        }
        if r != 0 {
            return Err(format!("NetworkIsolationSetAppContainerConfig: {r}"));
        }
    }
    Ok(())
}

/// Starts `FlashTransAI.exe --grant-sidecar-loopback` with a UAC prompt and
/// waits for it (AC-027-16).
pub fn grant_loopback(profile: &str) -> Result<(), String> {
    if loopback_exempt_now(profile) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = wide(exe.as_os_str());
    let params = wide(std::ffi::OsStr::new(&format!(
        "{GRANT_FLAG} {PROFILE_FLAG} {profile}"
    )));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: 0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to outlive the call.
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e| e.to_string())?;
        let h = info.hProcess;
        if !h.is_invalid() {
            let _ = WaitForSingleObject(h, 60_000);
            let _ = CloseHandle(h);
        }
    }
    if loopback_exempt_now(profile) {
        Ok(())
    } else {
        Err("permission not granted".into())
    }
}

struct RealElevator {
    profile: String,
}

impl Elevator for RealElevator {
    fn loopback_exempt(&self) -> bool {
        loopback_exempt_now(&self.profile)
    }
    fn grant_elevated(&self) -> Result<(), String> {
        grant_loopback(&self.profile)
    }
}

pub struct AppContainerBackend {
    profile: String,
    consent: Consent,
    granted: Mutex<HashSet<std::path::PathBuf>>,
    /// Only the "active" answer is remembered (it stays true for the session);
    /// "needs consent" is asked again every time.
    active: std::sync::OnceLock<SandboxStatus>,
}

impl AppContainerBackend {
    pub fn new() -> Self {
        Self::with_profile(DEFAULT_PROFILE)
    }

    pub fn with_profile(profile: &str) -> Self {
        Self {
            profile: profile.to_string(),
            consent: Consent::new(Box::new(RealElevator {
                profile: profile.to_string(),
            })),
            granted: Mutex::new(HashSet::new()),
            active: std::sync::OnceLock::new(),
        }
    }

    /// True once per session when the explanation dialog should open.
    pub fn should_prompt(&self) -> bool {
        self.consent.should_prompt()
    }

    fn ensure_acl(&self, sid: &Sid, path: &Path, access: u32) -> Result<(), String> {
        let mut done = self.granted.lock().unwrap_or_else(|e| e.into_inner());
        if done.contains(path) {
            return Ok(());
        }
        grant(path, sid, access)?;
        done.insert(path.to_path_buf());
        Ok(())
    }
}

impl Default for AppContainerBackend {
    fn default() -> Self {
        Self::new()
    }
}

struct WinChild {
    process: HANDLE,
    job: HANDLE,
    pid: u32,
}

// SAFETY: kernel handles may be used from any thread.
unsafe impl Send for WinChild {}

impl ChildProc for WinChild {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn alive(&mut self) -> bool {
        let mut code = 0u32;
        // SAFETY: valid process handle and out pointer.
        unsafe { GetExitCodeProcess(self.process, &mut code).is_ok() && code == STILL_ACTIVE }
    }
    fn kill(&mut self) {
        // SAFETY: valid handles.
        unsafe {
            let _ = TerminateProcess(self.process, 1);
            let _ = WaitForSingleObject(self.process, 2000);
        }
    }
    fn exit_code(&mut self) -> Option<i32> {
        let mut code = 0u32;
        // SAFETY: valid process handle and out pointer.
        let ok = unsafe { GetExitCodeProcess(self.process, &mut code).is_ok() };
        (ok && code != STILL_ACTIVE).then_some(code as i32)
    }
}

impl Drop for WinChild {
    fn drop(&mut self) {
        if self.alive() {
            self.kill();
        }
        // SAFETY: closing the handles we own (the job kills leftovers).
        unsafe {
            let _ = CloseHandle(self.process);
            let _ = CloseHandle(self.job);
        }
    }
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(c);
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

fn env_block(policy: &SandboxPolicy) -> Vec<u16> {
    let mut block: Vec<u16> = Vec::new();
    for (k, v) in clean_env(policy) {
        block.extend(k.encode_wide());
        block.push('=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

impl SandboxBackend for AppContainerBackend {
    fn status(&self) -> SandboxStatus {
        if let Some(st) = self.active.get() {
            return st.clone();
        }
        if app_container_sid(&self.profile).is_err() {
            return SandboxStatus::unavailable("Windows could not create the AppContainer")
                .coded("windows_appcontainer_failed", &[]);
        }
        if self.consent.needs_grant() {
            let mut s = SandboxStatus::unavailable(
                "administrator permission is needed once to run the model in isolation",
            )
            .coded("windows_admin_needed", &[]);
            s.needs_consent = true;
            return s;
        }
        self.active
            .get_or_init(|| SandboxStatus::active("windows_appcontainer"))
            .clone()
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
        let unavailable = |e: String| SandboxError::Unavailable(e);
        let sid = app_container_sid(&self.profile).map_err(unavailable)?;
        let (bin, model, scratch) = policy.canonical_dirs();
        std::fs::create_dir_all(&scratch).map_err(|e| SandboxError::Spawn(e.to_string()))?;
        self.ensure_acl(&sid, &bin, GENERIC_READ_EXECUTE)
            .map_err(unavailable)?;
        self.ensure_acl(&sid, &model, GENERIC_READ_EXECUTE)
            .map_err(unavailable)?;
        self.ensure_acl(&sid, &scratch, GENERIC_ALL)
            .map_err(unavailable)?;

        let program = std::fs::canonicalize(&spec.program).unwrap_or_else(|_| spec.program.clone());
        let mut cmdline = quote(&program.to_string_lossy());
        for a in &spec.args {
            cmdline.push(' ');
            cmdline.push_str(&quote(a));
        }
        let mut cmd: Vec<u16> = cmdline.encode_utf16().chain(Some(0)).collect();
        let env = env_block(policy);
        let cwd = wide(scratch.as_os_str());
        let spawn_err = |e: windows::core::Error| SandboxError::Spawn(e.to_string());

        let mut caps = SECURITY_CAPABILITIES {
            AppContainerSid: sid.0,
            Capabilities: std::ptr::null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        // SAFETY: the usual two-call pattern for a process attribute list; the
        // buffer and `caps` outlive CreateProcessW.
        unsafe {
            let mut size = 0usize;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
            let mut buf = vec![0u8; size];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr() as *mut c_void);
            InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).map_err(spawn_err)?;
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                Some(&mut caps as *mut SECURITY_CAPABILITIES as *const c_void),
                std::mem::size_of::<SECURITY_CAPABILITIES>(),
                None,
                None,
            )
            .map_err(spawn_err)?;
            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si.lpAttributeList = list;
            let mut pi = PROCESS_INFORMATION::default();
            let created = CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(cmd.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT
                    | CREATE_NO_WINDOW
                    | CREATE_SUSPENDED,
                Some(env.as_ptr() as *const c_void),
                PCWSTR(cwd.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            );
            DeleteProcThreadAttributeList(list);
            created.map_err(spawn_err)?;

            // One process only, and the job dies with us. A step that fails must
            // not leave a running, unconfined process behind: kill it and close
            // every handle (the process is still suspended here).
            let abort = |job: Option<HANDLE>, e: windows::core::Error| {
                let _ = TerminateProcess(pi.hProcess, 1);
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
                if let Some(j) = job {
                    let _ = CloseHandle(j);
                }
                SandboxError::Spawn(e.to_string())
            };
            let job = match CreateJobObjectW(None, PCWSTR::null()) {
                Ok(j) => j,
                Err(e) => return Err(abort(None, e)),
            };
            let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
                BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                    LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                    ActiveProcessLimit: 1,
                    ..Default::default()
                },
                ..Default::default()
            };
            if let Err(e) = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) {
                return Err(abort(Some(job), e));
            }
            if let Err(e) = AssignProcessToJobObject(job, pi.hProcess) {
                return Err(abort(Some(job), e));
            }
            // ResumeThread returns -1 (u32::MAX) on failure.
            if ResumeThread(pi.hThread) == u32::MAX {
                return Err(abort(Some(job), windows::core::Error::from_thread()));
            }
            let _ = CloseHandle(pi.hThread);
            Ok(Box::new(WinChild {
                process: pi.hProcess,
                job,
                pid: pi.dwProcessId,
            }))
        }
    }
}
