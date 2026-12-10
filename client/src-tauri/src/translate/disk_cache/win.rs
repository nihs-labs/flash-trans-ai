//! Windows: a protected DACL (no inheritance) with a single allow entry for
//! the current user's SID (SPEC-037 AC-037-24, ADR-016).

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW,
    TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetTokenInformation, NO_INHERITANCE,
    PROTECTED_DACL_SECURITY_INFORMATION, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, PWSTR};

const GENERIC_ALL: u32 = 0x1000_0000;

fn err(what: &str, code: impl std::fmt::Debug) -> std::io::Error {
    std::io::Error::other(format!("{what} {code:?}"))
}

/// Only the current user may use `path` (and what is created inside it).
/// `is_dir`: the entry is inherited by what is created inside; a file gets no
/// inheritance flags. (The folder is created first and protected right after;
/// `CreateDirectoryW` with a security descriptor would close that short gap but
/// cannot be tried here, so the key file, the only secret, is private from its
/// first byte on the protected folder + its own DACL.)
pub fn protect(path: &Path, is_dir: bool) -> std::io::Result<()> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: plain Win32 calls; every buffer outlives the call that uses it.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| err("OpenProcessToken", e))?;
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        // u64 elements keep the buffer aligned for TOKEN_USER.
        let mut buf = vec![0u64; (needed as usize).div_ceil(8).max(1)];
        let got = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut c_void),
            needed,
            &mut needed,
        );
        let _ = CloseHandle(token);
        got.map_err(|e| err("GetTokenInformation", e))?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: GENERIC_ALL,
            grfAccessMode: SET_ACCESS,
            grfInheritance: if is_dir {
                SUB_CONTAINERS_AND_OBJECTS_INHERIT
            } else {
                NO_INHERITANCE
            },
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: PWSTR(user.User.Sid.0 as *mut u16),
                ..Default::default()
            },
        };
        let mut acl: *mut ACL = std::ptr::null_mut();
        let r = SetEntriesInAclW(Some(&[ea]), None, &mut acl);
        if r != WIN32_ERROR(0) {
            return Err(err("SetEntriesInAcl", r));
        }
        let r = SetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(acl),
            None,
        );
        let _ = LocalFree(Some(HLOCAL(acl as *mut c_void)));
        if r != WIN32_ERROR(0) {
            return Err(err("SetNamedSecurityInfo", r));
        }
        Ok(())
    }
}
