//! How this copy of the app was installed (SPEC-057): inside an MSIX package from the Microsoft Store, or not.
//!
//! The Store build is the very same binary as the NSIS one (Q1(a)); at run time the process asks Windows whether it
//! has a package identity (`GetCurrentPackageFullName`). Everything that differs (no version check / updater, no
//! autostart, no ACL change on the package folder, WebView2 check) keys off [`distribution`]. This module has no
//! dependency on the rest of the crate so its Windows part can be compile-checked on its own.

use serde::Serialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// NSIS / dev / macOS / Linux: the app updates itself (SPEC-013).
    Direct,
    /// Running with the package identity of the Microsoft Store (MSIX) build.
    Store,
}

impl Distribution {
    pub const fn as_str(self) -> &'static str {
        match self {
            Distribution::Direct => "direct",
            Distribution::Store => "store",
        }
    }

    pub const fn is_store(self) -> bool {
        matches!(self, Distribution::Store)
    }
}

/// What `GetCurrentPackageFullName` said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageProbe {
    /// The process has a package identity.
    Packaged,
    /// `APPMODEL_ERROR_NO_PACKAGE`: a plain desktop process.
    NoPackage,
    /// Any other error code.
    Other(i32),
}

/// `APPMODEL_ERROR_NO_PACKAGE`.
pub const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
/// `ERROR_INSUFFICIENT_BUFFER`: with a null buffer a packaged process gets this (the length is filled in).
pub const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

/// Maps the Win32 error code of `GetCurrentPackageFullName` (called with a zero-length buffer) to a probe result.
/// `ERROR_SUCCESS` and `ERROR_INSUFFICIENT_BUFFER` both mean "has an identity".
pub fn probe_from_code(code: i32) -> PackageProbe {
    match code {
        0 | ERROR_INSUFFICIENT_BUFFER => PackageProbe::Packaged,
        APPMODEL_ERROR_NO_PACKAGE => PackageProbe::NoPackage,
        other => PackageProbe::Other(other),
    }
}

/// Pure (AC-057-10): the probe result of a Windows process decides; an unknown error counts as "no package".
pub fn classify(probe: PackageProbe) -> Distribution {
    match probe {
        PackageProbe::Packaged => Distribution::Store,
        PackageProbe::NoPackage => Distribution::Direct,
        PackageProbe::Other(code) => {
            tracing::warn!(
                code,
                "package identity probe failed; treating as not packaged"
            );
            Distribution::Direct
        }
    }
}

/// Decides with injected parts (tests): other operating systems never call the probe and are always `Direct`.
pub fn detect_with(is_windows: bool, probe: impl FnOnce() -> PackageProbe) -> Distribution {
    if is_windows {
        classify(probe())
    } else {
        Distribution::Direct
    }
}

/// Asks Windows now, without the cache (NFR-057-04 measures this).
pub fn package_probe() -> PackageProbe {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
        let mut len = 0u32;
        // SAFETY: `len` is a valid out pointer; a null buffer with length 0 only reports the needed length.
        let code = unsafe { GetCurrentPackageFullName(&mut len, None) };
        probe_from_code(code.0 as i32)
    }
    #[cfg(not(windows))]
    {
        PackageProbe::NoPackage
    }
}

/// Computed once per session (AC-057-10).
pub fn distribution() -> Distribution {
    static CACHE: OnceLock<Distribution> = OnceLock::new();
    *CACHE.get_or_init(|| detect_with(cfg!(windows), package_probe))
}

// ---------------------------------------------------------------------------------------------------------------
// WebView2 (AC-057-17)

/// Official download page of the WebView2 Runtime, shown when it is missing.
pub const WEBVIEW2_DOWNLOAD_URL: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";
/// Exit code when the Store build starts without the WebView2 Runtime.
pub const EXIT_NO_WEBVIEW2: i32 = 3;

/// A registry `pv` value that means an installed WebView2 Runtime: not empty and not `0.0.0.0`.
pub fn webview2_version_ok(pv: &str) -> bool {
    let pv = pv.trim();
    !pv.is_empty() && pv != "0.0.0.0"
}

/// Is the Evergreen WebView2 Runtime installed? (Documented registry check, per machine or per user.)
pub fn webview2_runtime_present() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, RRF_RT_REG_SZ,
            RegCloseKey, RegGetValueW, RegOpenKeyExW,
        };
        use windows::core::{PCWSTR, w};
        let machine =
            w!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}");
        let machine_wow = w!(
            r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
        );
        let user =
            w!(r"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}");
        let tries = [
            (HKEY_LOCAL_MACHINE, machine_wow, KEY_READ | KEY_WOW64_32KEY),
            (HKEY_LOCAL_MACHINE, machine, KEY_READ),
            (HKEY_CURRENT_USER, user, KEY_READ),
        ];
        tries.iter().any(|(root, path, sam)| {
            let mut key = HKEY::default();
            // SAFETY: valid wide string and out pointer; the key is closed right away.
            let r = unsafe { RegOpenKeyExW(*root, *path, None, *sam, &mut key) };
            if r != ERROR_SUCCESS {
                return false;
            }
            // Microsoft's check: the key alone is not enough, its `pv` value must be a real version.
            let mut buf = [0u16; 64];
            let mut len = std::mem::size_of_val(&buf) as u32;
            // SAFETY: `key` is open, `buf` / `len` describe a writable buffer of `len` bytes.
            let got = unsafe {
                RegGetValueW(
                    key,
                    PCWSTR::null(),
                    w!("pv"),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut len),
                )
            };
            // SAFETY: `key` was opened above.
            unsafe {
                let _ = RegCloseKey(key);
            }
            if got != ERROR_SUCCESS {
                return false;
            }
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            webview2_version_ok(&String::from_utf16_lossy(&buf[..n]))
        })
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Before any Tauri window exists (AC-057-17): in the Store build without the WebView2 Runtime show a system message
/// (`show(title_body)` is injected) and return the exit code to quit with; otherwise `None`.
pub fn webview2_preflight(
    dist: Distribution,
    runtime_present: impl FnOnce() -> bool,
    show: impl FnOnce(),
) -> Option<i32> {
    if dist.is_store() && !runtime_present() {
        show();
        Some(EXIT_NO_WEBVIEW2)
    } else {
        None
    }
}

/// Native message box (Windows); other systems print to stderr (never reached: only the Store build asks).
pub fn message_box(title: &str, body: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::PCWSTR;
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
        let (t, b) = (wide(title), wide(body));
        // SAFETY: both buffers are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(b.as_ptr()),
                PCWSTR(t.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("{title}: {body}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Instant;

    #[test]
    fn ac_057_10_probe_result_decides_the_distribution() {
        assert_eq!(classify(PackageProbe::Packaged), Distribution::Store);
        assert_eq!(classify(PackageProbe::NoPackage), Distribution::Direct);
        assert_eq!(classify(PackageProbe::Other(5)), Distribution::Direct);
        // The raw Win32 codes.
        assert_eq!(probe_from_code(0), PackageProbe::Packaged);
        assert_eq!(
            probe_from_code(ERROR_INSUFFICIENT_BUFFER),
            PackageProbe::Packaged
        );
        assert_eq!(
            probe_from_code(APPMODEL_ERROR_NO_PACKAGE),
            PackageProbe::NoPackage
        );
        assert_eq!(probe_from_code(5), PackageProbe::Other(5));
    }

    #[test]
    fn ac_057_10_other_systems_are_always_direct_and_never_probe() {
        let called = Cell::new(false);
        let d = detect_with(false, || {
            called.set(true);
            PackageProbe::Packaged
        });
        assert_eq!(d, Distribution::Direct);
        assert!(!called.get());
        assert_eq!(
            detect_with(true, || PackageProbe::Packaged),
            Distribution::Store
        );
        assert_eq!(
            detect_with(true, || PackageProbe::NoPackage),
            Distribution::Direct
        );
    }

    #[test]
    fn ac_057_10_result_is_computed_once_per_session() {
        let first = distribution();
        assert_eq!(distribution(), first);
        // Tests are plain processes: never a Store build.
        assert_eq!(first, Distribution::Direct);
        assert_eq!(first.as_str(), "direct");
        assert_eq!(Distribution::Store.as_str(), "store");
        assert_eq!(serde_json::to_value(Distribution::Store).unwrap(), "store");
    }

    #[test]
    fn ac_057_17_registry_pv_must_be_a_real_version() {
        assert!(webview2_version_ok("131.0.2903.70"));
        assert!(!webview2_version_ok(""));
        assert!(!webview2_version_ok("  "));
        assert!(!webview2_version_ok("0.0.0.0"));
    }

    #[test]
    fn ac_057_17_store_without_webview2_shows_the_message_and_exits_3() {
        let shown = Cell::new(false);
        let code = webview2_preflight(Distribution::Store, || false, || shown.set(true));
        assert_eq!(code, Some(3));
        assert!(shown.get());
        assert!(WEBVIEW2_DOWNLOAD_URL.starts_with("https://"));
    }

    #[test]
    fn ac_057_17_nothing_happens_when_the_runtime_is_there_or_not_a_store_build() {
        let shown = Cell::new(false);
        assert_eq!(
            webview2_preflight(Distribution::Store, || true, || shown.set(true)),
            None
        );
        // Direct builds do not even look (the NSIS installer brings the runtime).
        let looked = Cell::new(false);
        assert_eq!(
            webview2_preflight(
                Distribution::Direct,
                || {
                    looked.set(true);
                    false
                },
                || shown.set(true)
            ),
            None
        );
        assert!(!shown.get() && !looked.get());
    }

    #[test]
    fn nfr_057_04_package_probe_median_is_within_5_ms() {
        let mut samples: Vec<u128> = (0..20)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(package_probe());
                t.elapsed().as_micros()
            })
            .collect();
        samples.sort_unstable();
        assert!(samples[10] <= 5_000, "median {} us", samples[10]);
    }
}
