//! macOS: IOKit power sources (SPEC-021 AC-021-32).

use super::PowerStatus;

/// Maps IOKit's answers (pure, so it is tested on every OS).
/// `provider` = `IOPSGetProvidingPowerSourceType` (`None` on error);
/// `battery_sources` = number of internal batteries in
/// `IOPSCopyPowerSourcesList` (`None` on error).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn from_iokit(provider: Option<&str>, battery_sources: Option<usize>) -> PowerStatus {
    match (provider, battery_sources) {
        (None, _) => PowerStatus::Unknown,
        (Some("Battery Power"), _) => PowerStatus::Battery,
        (Some(_), Some(0)) => PowerStatus::NoBattery,
        (Some("AC Power"), _) => PowerStatus::Ac,
        _ => PowerStatus::Unknown,
    }
}

#[cfg(target_os = "macos")]
mod ffi {
    use std::ffi::{c_char, c_void};

    pub type CFTypeRef = *const c_void;
    pub const UTF8: u32 = 0x0800_0100;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        pub fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
        pub fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
        pub fn IOPSGetProvidingPowerSourceType(blob: CFTypeRef) -> CFTypeRef;
        pub fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub fn CFRelease(cf: CFTypeRef);
        pub fn CFArrayGetCount(a: CFTypeRef) -> isize;
        pub fn CFArrayGetValueAtIndex(a: CFTypeRef, i: isize) -> CFTypeRef;
        pub fn CFDictionaryGetValue(d: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        pub fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: isize, enc: u32) -> u8;
        pub fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, enc: u32)
        -> CFTypeRef;
    }
}

#[cfg(target_os = "macos")]
fn cf_string(s: ffi::CFTypeRef) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let mut buf = [0 as std::ffi::c_char; 128];
    // SAFETY: `s` is a live CFString and `buf` is writable for its stated size.
    let ok = unsafe { ffi::CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, ffi::UTF8) };
    if ok == 0 {
        return None;
    }
    // SAFETY: CFStringGetCString NUL-terminates `buf` on success.
    let c = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
    Some(c.to_string_lossy().into_owned())
}

#[cfg(target_os = "macos")]
pub fn read_os() -> PowerStatus {
    use ffi::*;
    // SAFETY: plain IOKit / CoreFoundation calls; every object obtained with a
    // "Copy" function is released before returning, "Get" results are not.
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return PowerStatus::Unknown;
        }
        let provider = cf_string(IOPSGetProvidingPowerSourceType(blob));
        let list = IOPSCopyPowerSourcesList(blob);
        let mut batteries = None;
        if !list.is_null() {
            let key = CFStringCreateWithCString(std::ptr::null(), c"Type".as_ptr(), UTF8);
            let mut n = 0usize;
            for i in 0..CFArrayGetCount(list) {
                let ps = CFArrayGetValueAtIndex(list, i);
                let desc = IOPSGetPowerSourceDescription(blob, ps);
                if desc.is_null() || key.is_null() {
                    continue;
                }
                if cf_string(CFDictionaryGetValue(desc, key)).as_deref() == Some("InternalBattery")
                {
                    n += 1;
                }
            }
            if !key.is_null() {
                CFRelease(key);
            }
            batteries = Some(n);
            CFRelease(list);
        }
        CFRelease(blob);
        from_iokit(provider.as_deref(), batteries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_021_32_iokit_mapping() {
        let cases = [
            (Some("Battery Power"), Some(1), PowerStatus::Battery),
            (Some("AC Power"), Some(1), PowerStatus::Ac),
            (Some("AC Power"), Some(0), PowerStatus::NoBattery),
            (None, Some(1), PowerStatus::Unknown),
            (None, None, PowerStatus::Unknown),
            (Some("AC Power"), None, PowerStatus::Ac),
        ];
        for (p, n, want) in cases {
            assert_eq!(from_iokit(p, n), want, "{p:?} {n:?}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_real_read_does_not_crash() {
        let _ = read_os();
    }
}
