//! PAC / WPAD (SPEC-027 §6.8.2, AC-027-60..62).
//!
//! The app never runs a PAC file's JavaScript itself (AC-027-62): the OS does.
//! Windows: WinHTTP auto-proxy service (out of process). macOS: CFNetwork.
//! Linux: not supported in v1.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::proxy::{MAX_CHOICES, ProxyChoice, ProxyEndpoint, ProxyKind};

/// How long a PAC evaluation may take (NFR-027-07).
pub const PAC_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a result is remembered per host.
pub const PAC_TTL: Duration = Duration::from_secs(5 * 60);

/// Evaluates the OS PAC / WPAD for one URL. Blocking; called on a blocking
/// thread under a timeout.
#[allow(clippy::result_unit_err)] // the reason is only logged as "PAC unusable" (AC-027-61)
pub trait PacResolver: Send + Sync {
    fn resolve(&self, url: &url::Url) -> Result<Vec<ProxyChoice>, ()>;
}

/// `PacResolver` + per-host memory + timeout.
pub struct PacCache {
    resolver: Option<Arc<dyn PacResolver>>,
    cache: Mutex<HashMap<String, (Instant, Vec<ProxyChoice>)>>,
    timeout: Duration,
    ttl: Duration,
}

impl PacCache {
    pub fn new(resolver: Arc<dyn PacResolver>, timeout: Duration, ttl: Duration) -> Self {
        Self {
            resolver: Some(resolver),
            cache: Mutex::new(HashMap::new()),
            timeout,
            ttl,
        }
    }

    /// With the PAC engine of this OS.
    pub fn os() -> Self {
        match os_pac_resolver() {
            Some(r) => Self::new(r, PAC_TIMEOUT, PAC_TTL),
            None => Self::none(),
        }
    }

    /// No PAC support: every lookup fails.
    pub fn none() -> Self {
        Self {
            resolver: None,
            cache: Mutex::new(HashMap::new()),
            timeout: PAC_TIMEOUT,
            ttl: PAC_TTL,
        }
    }

    /// The network changed (laptop moved): forget everything (§6.8.6).
    pub fn clear(&self) {
        self.cache.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    #[allow(clippy::result_unit_err)]
    pub async fn resolve(&self, url: &url::Url) -> Result<Vec<ProxyChoice>, ()> {
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        if let Some((at, v)) = self
            .cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&host)
            && at.elapsed() < self.ttl
        {
            return Ok(v.clone());
        }
        let resolver = self.resolver.clone().ok_or(())?;
        // The PAC script (company code, run by the OS) only gets the scheme and
        // host: never a path or query, which could carry user data (AC-027-61).
        let u = url::Url::parse(&format!("{}://{host}/", url.scheme())).map_err(|_| ())?;
        let job = tokio::task::spawn_blocking(move || resolver.resolve(&u));
        let choices = match tokio::time::timeout(self.timeout, job).await {
            Ok(Ok(Ok(c))) => c,
            _ => return Err(()),
        };
        self.cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(host, (Instant::now(), choices.clone()));
        Ok(choices)
    }
}

/// Parses a PAC answer such as `PROXY p1:8080; SOCKS5 s:1080; DIRECT` (the
/// string form returned by `FindProxyForURL`, also used by WinHTTP).
pub fn parse_pac_result(s: &str) -> Vec<ProxyChoice> {
    let mut out = Vec::new();
    for part in s.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (kind, rest) = match part.split_once(char::is_whitespace) {
            Some((k, r)) => (k.to_ascii_uppercase(), r.trim()),
            None => (part.to_ascii_uppercase(), ""),
        };
        let choice = match kind.as_str() {
            "DIRECT" => Some(ProxyChoice::Direct),
            "PROXY" | "HTTP" => endpoint(ProxyKind::Http, rest),
            "SOCKS" | "SOCKS5" => endpoint(ProxyKind::Socks5, rest),
            // HTTPS proxies (TLS to the proxy) are not supported (Q18).
            _ => None,
        };
        if let Some(c) = choice {
            out.push(c);
        }
        if out.len() >= MAX_CHOICES {
            break;
        }
    }
    out
}

fn endpoint(kind: ProxyKind, hostport: &str) -> Option<ProxyChoice> {
    let hostport = hostport.trim();
    let (host, port) = hostport.rsplit_once(':')?;
    if host.is_empty() {
        return None;
    }
    Some(ProxyChoice::Proxy(ProxyEndpoint {
        kind,
        host: host.to_string(),
        port: port.parse().ok()?,
        username: None,
        password: None,
    }))
}

fn os_pac_resolver() -> Option<Arc<dyn PacResolver>> {
    #[cfg(target_os = "macos")]
    {
        Some(Arc::new(mac::MacPac))
    }
    #[cfg(windows)]
    {
        Some(Arc::new(win::WinPac))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

#[cfg(target_os = "macos")]
pub use mac::MacSystemProxy;
#[cfg(windows)]
pub use win::WinSystemProxy;

#[cfg(target_os = "macos")]
mod mac {
    //! macOS: System Settings proxies via SystemConfiguration, PAC via
    //! CFNetwork (the JavaScript runs in Apple's engine, see ADR-009 S4).

    use std::ffi::c_void;

    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::runloop::{CFRunLoop, CFRunLoopRunInMode, CFRunLoopSource};
    use core_foundation::string::CFString;
    use core_foundation::url::CFURL;
    use core_foundation_sys::array::CFArrayRef;
    use core_foundation_sys::base::CFIndex;
    use core_foundation_sys::dictionary::CFDictionaryRef;
    use core_foundation_sys::error::CFErrorRef;
    use core_foundation_sys::runloop::CFRunLoopSourceRef;
    use core_foundation_sys::string::CFStringRef;
    use core_foundation_sys::url::CFURLRef;
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;

    use super::super::proxy::{
        ProxyChoice, ProxyEndpoint, ProxyKind, SystemProxy, SystemProxySource, split_bypass,
    };
    use super::PacResolver;

    #[repr(C)]
    struct StreamClientContext {
        version: CFIndex,
        info: *mut c_void,
        retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
        release: Option<extern "C" fn(*const c_void)>,
        copy_description: Option<extern "C" fn(*const c_void) -> CFStringRef>,
    }

    type PacCallback = extern "C" fn(*mut c_void, CFArrayRef, CFErrorRef);

    #[link(name = "CFNetwork", kind = "framework")]
    unsafe extern "C" {
        fn CFNetworkCopySystemProxySettings() -> CFDictionaryRef;
        fn CFNetworkCopyProxiesForURL(url: CFURLRef, settings: CFDictionaryRef) -> CFArrayRef;
        fn CFNetworkExecuteProxyAutoConfigurationURL(
            script_url: CFURLRef,
            target: CFURLRef,
            cb: PacCallback,
            ctx: *mut StreamClientContext,
        ) -> CFRunLoopSourceRef;
        fn CFNetworkExecuteProxyAutoConfigurationScript(
            script: CFStringRef,
            target: CFURLRef,
            cb: PacCallback,
            ctx: *mut StreamClientContext,
        ) -> CFRunLoopSourceRef;
        static kCFProxyTypeKey: CFStringRef;
        static kCFProxyHostNameKey: CFStringRef;
        static kCFProxyPortNumberKey: CFStringRef;
        static kCFProxyAutoConfigurationURLKey: CFStringRef;
        static kCFProxyAutoConfigurationJavaScriptKey: CFStringRef;
        static kCFProxyTypeNone: CFStringRef;
        static kCFProxyTypeHTTP: CFStringRef;
        static kCFProxyTypeHTTPS: CFStringRef;
        static kCFProxyTypeSOCKS: CFStringRef;
        static kCFProxyTypeAutoConfigurationURL: CFStringRef;
        static kCFProxyTypeAutoConfigurationJavaScript: CFStringRef;
    }

    fn dict_get(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<CFType> {
        d.find(CFString::new(key)).map(|v| (*v).clone())
    }

    fn dict_str(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
        dict_get(d, key)?
            .downcast::<CFString>()
            .map(|s| s.to_string())
    }

    fn dict_i64(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
        dict_get(d, key)?.downcast::<CFNumber>()?.to_i64()
    }

    fn ep(
        kind: ProxyKind,
        d: &CFDictionary<CFString, CFType>,
        host: &str,
        port: &str,
        default: u16,
    ) -> Option<ProxyEndpoint> {
        let host = dict_str(d, host)?;
        let port = dict_i64(d, port).map_or(default, |p| p as u16);
        (!host.is_empty()).then_some(ProxyEndpoint {
            kind,
            host,
            port,
            username: None,
            password: None,
        })
    }

    /// Reads System Settings (Network > Proxies).
    pub struct MacSystemProxy;

    impl SystemProxySource for MacSystemProxy {
        fn read(&self) -> SystemProxy {
            let Some(store) = SCDynamicStoreBuilder::new("flashtrans-proxy").build() else {
                return SystemProxy::default();
            };
            let Some(d) = store.get_proxies() else {
                return SystemProxy::default();
            };
            let on = |k: &str| dict_i64(&d, k) == Some(1);
            let https = if on("HTTPSEnable") {
                ep(ProxyKind::Http, &d, "HTTPSProxy", "HTTPSPort", 443)
            } else {
                None
            }
            .or_else(|| {
                on("HTTPEnable")
                    .then(|| ep(ProxyKind::Http, &d, "HTTPProxy", "HTTPPort", 80))
                    .flatten()
            })
            .or_else(|| {
                on("SOCKSEnable")
                    .then(|| ep(ProxyKind::Socks5, &d, "SOCKSProxy", "SOCKSPort", 1080))
                    .flatten()
            });
            let bypass = dict_get(&d, "ExceptionsList")
                .and_then(|v| v.downcast::<CFArray>())
                .map(|a| {
                    a.iter()
                        .map(|p| {
                            // SAFETY: ExceptionsList holds CFStrings.
                            unsafe { CFString::wrap_under_get_rule(*p as CFStringRef) }.to_string()
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .map(|s| split_bypass(&s))
                .unwrap_or_default();
            SystemProxy {
                https,
                bypass,
                pac_enabled: on("ProxyAutoConfigEnable") || on("ProxyAutoDiscoveryEnable"),
            }
        }
    }

    struct PacState {
        result: Option<Vec<ProxyChoice>>,
        failed: bool,
    }

    extern "C" fn pac_done(client: *mut c_void, proxies: CFArrayRef, error: CFErrorRef) {
        // SAFETY: `client` is the `PacState` that outlives the run loop below.
        let st = unsafe { &mut *(client as *mut PacState) };
        if !error.is_null() || proxies.is_null() {
            st.failed = true;
        } else {
            let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(proxies) };
            st.result = Some(entries_to_choices(&arr));
        }
        CFRunLoop::get_current().stop();
    }

    fn entries_to_choices(arr: &CFArray<CFType>) -> Vec<ProxyChoice> {
        let mut out = Vec::new();
        for item in arr.iter() {
            let Some(d) = item.downcast::<CFDictionary>() else {
                continue;
            };
            // SAFETY: the dictionary holds CFString keys and CFType values.
            let d: CFDictionary<CFString, CFType> =
                unsafe { CFDictionary::wrap_under_get_rule(d.as_concrete_TypeRef()) };
            let key = |k: CFStringRef| unsafe { CFString::wrap_under_get_rule(k) }.to_string();
            let ty = unsafe { dict_str(&d, &key(kCFProxyTypeKey)) }.unwrap_or_default();
            let host = unsafe { dict_str(&d, &key(kCFProxyHostNameKey)) };
            let port = unsafe { dict_i64(&d, &key(kCFProxyPortNumberKey)) };
            let kind = |k: CFStringRef| ty == key(k);
            let choice = unsafe {
                if kind(kCFProxyTypeNone) {
                    Some(ProxyChoice::Direct)
                } else if kind(kCFProxyTypeHTTP) || kind(kCFProxyTypeHTTPS) {
                    // "HTTPS" here means a proxy for https URLs, spoken to as HTTP CONNECT.
                    host.zip(port).map(|(h, p)| {
                        ProxyChoice::Proxy(ProxyEndpoint {
                            kind: ProxyKind::Http,
                            host: h,
                            port: p as u16,
                            username: None,
                            password: None,
                        })
                    })
                } else if kind(kCFProxyTypeSOCKS) {
                    host.zip(port).map(|(h, p)| {
                        ProxyChoice::Proxy(ProxyEndpoint {
                            kind: ProxyKind::Socks5,
                            host: h,
                            port: p as u16,
                            username: None,
                            password: None,
                        })
                    })
                } else {
                    None
                }
            };
            if let Some(c) = choice {
                out.push(c);
            }
        }
        out
    }

    /// Evaluates the PAC for `target` on a private run loop mode (<= 5 s).
    fn run_pac(
        make_source: impl FnOnce(PacCallback, *mut StreamClientContext) -> CFRunLoopSourceRef,
    ) -> Result<Vec<ProxyChoice>, ()> {
        let mut st = PacState {
            result: None,
            failed: false,
        };
        let mut ctx = StreamClientContext {
            version: 0,
            info: &mut st as *mut PacState as *mut c_void,
            retain: None,
            release: None,
            copy_description: None,
        };
        let src = make_source(pac_done, &mut ctx);
        if src.is_null() {
            return Err(());
        }
        // SAFETY: `src` is a +1 reference we own.
        let source = unsafe { CFRunLoopSource::wrap_under_create_rule(src) };
        let rl = CFRunLoop::get_current();
        let mode = CFString::new("io.github.nihs-labs.flashtransai.pac");
        rl.add_source(&source, mode.as_concrete_TypeRef());
        // SAFETY: plain CF call on the current thread's run loop.
        unsafe { CFRunLoopRunInMode(mode.as_concrete_TypeRef(), 4.5, 0) };
        rl.remove_source(&source, mode.as_concrete_TypeRef());
        if st.failed {
            return Err(());
        }
        st.result.ok_or(())
    }

    pub struct MacPac;

    impl PacResolver for MacPac {
        fn resolve(&self, url: &url::Url) -> Result<Vec<ProxyChoice>, ()> {
            let cf_url = cfurl(url.as_str()).ok_or(())?;
            // SAFETY: both CF objects are valid for the calls.
            let settings = unsafe { CFNetworkCopySystemProxySettings() };
            if settings.is_null() {
                return Err(());
            }
            let list =
                unsafe { CFNetworkCopyProxiesForURL(cf_url.as_concrete_TypeRef(), settings) };
            // SAFETY: both are +1 (Copy rule) references.
            let _settings: CFDictionary = unsafe { CFDictionary::wrap_under_create_rule(settings) };
            if list.is_null() {
                return Err(());
            }
            let list: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(list) };
            let mut out = Vec::new();
            for item in list.iter() {
                let Some(d) = item.downcast::<CFDictionary>() else {
                    continue;
                };
                let d: CFDictionary<CFString, CFType> =
                    unsafe { CFDictionary::wrap_under_get_rule(d.as_concrete_TypeRef()) };
                let key = |k: CFStringRef| unsafe { CFString::wrap_under_get_rule(k) }.to_string();
                let ty = unsafe { dict_str(&d, &key(kCFProxyTypeKey)) }.unwrap_or_default();
                if ty == unsafe { key(kCFProxyTypeAutoConfigurationURL) } {
                    let pac = unsafe { dict_get(&d, &key(kCFProxyAutoConfigurationURLKey)) }
                        .and_then(|v| v.downcast::<CFURL>())
                        .ok_or(())?;
                    let got = run_pac(|cb, ctx| unsafe {
                        CFNetworkExecuteProxyAutoConfigurationURL(
                            pac.as_concrete_TypeRef(),
                            cf_url.as_concrete_TypeRef(),
                            cb,
                            ctx,
                        )
                    })?;
                    out.extend(got);
                } else if ty == unsafe { key(kCFProxyTypeAutoConfigurationJavaScript) } {
                    let script =
                        unsafe { dict_str(&d, &key(kCFProxyAutoConfigurationJavaScriptKey)) }
                            .ok_or(())?;
                    let script = CFString::new(&script);
                    let got = run_pac(|cb, ctx| unsafe {
                        CFNetworkExecuteProxyAutoConfigurationScript(
                            script.as_concrete_TypeRef(),
                            cf_url.as_concrete_TypeRef(),
                            cb,
                            ctx,
                        )
                    })?;
                    out.extend(got);
                } else {
                    out.extend(entries_to_choices(&CFArray::from_CFTypes(
                        std::slice::from_ref(&*item),
                    )));
                }
            }
            Ok(out)
        }
    }

    fn cfurl(s: &str) -> Option<CFURL> {
        use core_foundation::url::CFURLCreateWithString;
        // SAFETY: `s` is a valid CFString; a null base URL is allowed.
        let u = unsafe {
            CFURLCreateWithString(
                core_foundation_sys::base::kCFAllocatorDefault,
                CFString::new(s).as_concrete_TypeRef(),
                std::ptr::null(),
            )
        };
        (!u.is_null()).then(|| unsafe { CFURL::wrap_under_create_rule(u) })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        unsafe extern "C" {
            fn _dyld_image_count() -> u32;
            fn _dyld_get_image_name(i: u32) -> *const std::ffi::c_char;
        }

        fn loaded(name: &str) -> bool {
            // SAFETY: dyld introspection functions; names are NUL-terminated.
            (0..unsafe { _dyld_image_count() }).any(|i| {
                let p = unsafe { _dyld_get_image_name(i) };
                !p.is_null()
                    && unsafe { std::ffi::CStr::from_ptr(p) }
                        .to_string_lossy()
                        .contains(name)
            })
        }

        /// SPEC-027 S4 (macOS): CFNetwork evaluates a PAC script for us. The
        /// script is the one a company would publish; the answer must come back
        /// as proxy choices in order.
        #[test]
        fn ac_027_60_cfnetwork_evaluates_a_pac_script() {
            let script = CFString::new(
                "function FindProxyForURL(url, host) { \
                   if (shExpMatch(host, \"*.example.org\")) return \"PROXY p1.corp:8080; PROXY p2.corp:8080; DIRECT\"; \
                   return \"DIRECT\"; }",
            );
            let before = loaded("JavaScriptCore");
            let target = cfurl("https://api.example.org/v1/x").expect("url");
            let got = run_pac(|cb, ctx| unsafe {
                CFNetworkExecuteProxyAutoConfigurationScript(
                    script.as_concrete_TypeRef(),
                    target.as_concrete_TypeRef(),
                    cb,
                    ctx,
                )
            })
            .expect("pac result");
            assert_eq!(got.len(), 3, "{got:?}");
            assert!(
                matches!(&got[0], ProxyChoice::Proxy(p) if p.host == "p1.corp" && p.port == 8080)
            );
            assert!(matches!(&got[1], ProxyChoice::Proxy(p) if p.host == "p2.corp"));
            assert_eq!(got[2], ProxyChoice::Direct);
            let other = cfurl("https://example.org/").expect("url");
            let got = run_pac(|cb, ctx| unsafe {
                CFNetworkExecuteProxyAutoConfigurationScript(
                    script.as_concrete_TypeRef(),
                    other.as_concrete_TypeRef(),
                    cb,
                    ctx,
                )
            })
            .expect("pac result");
            assert_eq!(got, vec![ProxyChoice::Direct]);
            // S4: is the JavaScript engine inside this process? (Recorded in ADR-009.)
            eprintln!(
                "S4: JavaScriptCore loaded in the app process: before PAC = {before}, after = {}",
                loaded("JavaScriptCore")
            );
        }

        #[test]
        fn ac_027_59_system_proxy_source_reads_without_panicking() {
            let sys = MacSystemProxy.read();
            eprintln!(
                "system proxy on this machine: pac={} https={:?}",
                sys.pac_enabled, sys.https
            );
        }
    }
}

#[cfg(windows)]
mod win {
    //! Windows: "Internet Options" via WinHTTP, PAC / WPAD through the WinHTTP
    //! auto-proxy service, out of process (`RUN_OUTPROCESS_ONLY`).

    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{PCWSTR, PWSTR};

    use super::super::proxy::{
        ProxyChoice, SystemProxy, SystemProxySource, parse_proxy_url, split_bypass,
    };
    use super::{PacResolver, parse_pac_result};

    fn pwstr_to_string(p: PWSTR) -> Option<String> {
        if p.is_null() {
            return None;
        }
        // SAFETY: WinHTTP returns NUL-terminated UTF-16 strings.
        let s = unsafe { p.to_string() }.ok();
        // SAFETY: WinHTTP allocated the string with GlobalAlloc.
        unsafe {
            let _ = windows::Win32::Foundation::GlobalFree(Some(
                windows::Win32::Foundation::HGLOBAL(p.0 as *mut _),
            ));
        }
        s
    }

    fn ie_config() -> Option<WINHTTP_CURRENT_USER_IE_PROXY_CONFIG> {
        let mut cfg = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        // SAFETY: `cfg` is a valid out parameter.
        unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut cfg) }.ok()?;
        Some(cfg)
    }

    /// "Internet Options": `ProxyServer` + `ProxyOverride`, auto-detect, PAC URL.
    pub struct WinSystemProxy;

    impl SystemProxySource for WinSystemProxy {
        fn read(&self) -> SystemProxy {
            let Some(cfg) = ie_config() else {
                return SystemProxy::default();
            };
            let auto_detect = cfg.fAutoDetect.as_bool();
            let pac_url = pwstr_to_string(cfg.lpszAutoConfigUrl);
            let server = pwstr_to_string(cfg.lpszProxy);
            let bypass = pwstr_to_string(cfg.lpszProxyBypass).unwrap_or_default();
            // "http=h:p;https=h:p;ftp=…" or one "h:p" for all.
            let https = server.as_deref().and_then(|s| {
                let mut generic = None;
                let mut http = None;
                for part in s.split([';', ' ']).map(str::trim).filter(|p| !p.is_empty()) {
                    match part.split_once('=') {
                        Some(("https", v)) => return parse_proxy_url(v),
                        Some(("http", v)) => http = parse_proxy_url(v),
                        Some(_) => {}
                        None => generic = parse_proxy_url(part),
                    }
                }
                generic.or(http)
            });
            let bypass: Vec<String> = split_bypass(&bypass)
                .into_iter()
                .filter(|e| e != "<local>")
                .collect();
            SystemProxy {
                https,
                bypass,
                pac_enabled: auto_detect || pac_url.is_some(),
            }
        }
    }

    pub struct WinPac;

    impl PacResolver for WinPac {
        fn resolve(&self, url: &url::Url) -> Result<Vec<ProxyChoice>, ()> {
            let ie = ie_config();
            let pac_url = ie
                .as_ref()
                .and_then(|c| pwstr_to_string(c.lpszAutoConfigUrl));
            let auto_detect = ie.as_ref().is_some_and(|c| c.fAutoDetect.as_bool());
            // SAFETY: plain WinHTTP session without proxy of its own.
            let session = unsafe {
                WinHttpOpen(
                    PCWSTR::null(),
                    WINHTTP_ACCESS_TYPE_NO_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                )
            };
            if session.is_null() {
                return Err(());
            }
            let target: Vec<u16> = url.as_str().encode_utf16().chain(Some(0)).collect();
            let pac_w: Option<Vec<u16>> = pac_url
                .as_ref()
                .map(|u| u.encode_utf16().chain(Some(0)).collect());
            let mut opts = WINHTTP_AUTOPROXY_OPTIONS {
                dwFlags: WINHTTP_AUTOPROXY_RUN_OUTPROCESS_ONLY,
                fAutoLogonIfChallenged: true.into(),
                ..Default::default()
            };
            if let Some(p) = &pac_w {
                opts.dwFlags |= WINHTTP_AUTOPROXY_CONFIG_URL;
                opts.lpszAutoConfigUrl = PCWSTR(p.as_ptr());
            } else if auto_detect {
                opts.dwFlags |= WINHTTP_AUTOPROXY_AUTO_DETECT;
                opts.dwAutoDetectFlags =
                    WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
            } else {
                // SAFETY: closing the handle we just opened.
                unsafe {
                    let _ = WinHttpCloseHandle(session);
                }
                return Err(());
            }
            let mut info = WINHTTP_PROXY_INFO::default();
            // SAFETY: `target` and `opts` outlive the call; `info` is an out parameter.
            let res = unsafe {
                WinHttpGetProxyForUrl(session, PCWSTR(target.as_ptr()), &mut opts, &mut info)
            };
            // SAFETY: closing the handle we opened.
            unsafe {
                let _ = WinHttpCloseHandle(session);
            }
            res.map_err(|_| ())?;
            let list = pwstr_to_string(info.lpszProxy);
            let _ = pwstr_to_string(info.lpszProxyBypass);
            match (info.dwAccessType, list) {
                (WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(l)) => {
                    // "p1:8080;p2:8080" (no scheme words): treat as PROXY entries.
                    let as_pac = l
                        .split([';', ' '])
                        .filter(|s| !s.is_empty())
                        .map(|s| {
                            format!(
                                "PROXY {}",
                                s.trim_start_matches("http=").trim_start_matches("https=")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(";");
                    Ok(parse_pac_result(&as_pac))
                }
                _ => Ok(vec![ProxyChoice::Direct]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn ac_027_60_parse_pac_answer() {
        let v = parse_pac_result("PROXY p1:8080; PROXY p2:8080; DIRECT");
        assert_eq!(v.len(), 3);
        assert!(matches!(&v[0], ProxyChoice::Proxy(p) if p.host == "p1" && p.port == 8080));
        assert_eq!(v[2], ProxyChoice::Direct);
        let v = parse_pac_result("SOCKS5 s:1080; HTTPS x:1; PROXY bad");
        assert_eq!(v.len(), 1);
        assert!(matches!(&v[0], ProxyChoice::Proxy(p) if p.kind == ProxyKind::Socks5));
    }

    struct Counting {
        calls: Arc<AtomicUsize>,
        delay: Duration,
        fail: bool,
    }
    impl PacResolver for Counting {
        fn resolve(&self, _url: &url::Url) -> Result<Vec<ProxyChoice>, ()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            if self.fail {
                Err(())
            } else {
                Ok(parse_pac_result("PROXY p1:8080; DIRECT"))
            }
        }
    }

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    #[tokio::test]
    async fn ac_027_60_result_is_remembered_per_host() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = PacCache::new(
            Arc::new(Counting {
                calls: calls.clone(),
                delay: Duration::ZERO,
                fail: false,
            }),
            PAC_TIMEOUT,
            PAC_TTL,
        );
        c.resolve(&url("https://api.example.org/a")).await.unwrap();
        c.resolve(&url("https://api.example.org/b")).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        c.resolve(&url("https://hf.co/a")).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        c.clear();
        c.resolve(&url("https://hf.co/a")).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn ac_027_61_failure_and_timeout_are_errors_and_not_remembered() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = PacCache::new(
            Arc::new(Counting {
                calls: calls.clone(),
                delay: Duration::ZERO,
                fail: true,
            }),
            PAC_TIMEOUT,
            PAC_TTL,
        );
        assert!(c.resolve(&url("https://hf.co/")).await.is_err());
        assert!(c.resolve(&url("https://hf.co/")).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // Too slow: gives up after the timeout.
        let slow = PacCache::new(
            Arc::new(Counting {
                calls,
                delay: Duration::from_millis(600),
                fail: false,
            }),
            Duration::from_millis(100),
            PAC_TTL,
        );
        let t = Instant::now();
        assert!(slow.resolve(&url("https://hf.co/")).await.is_err());
        assert!(t.elapsed() < Duration::from_millis(500));
    }

    struct Recording(Mutex<Vec<String>>);
    impl PacResolver for Recording {
        fn resolve(&self, url: &url::Url) -> Result<Vec<ProxyChoice>, ()> {
            self.0.lock().unwrap().push(url.to_string());
            Ok(vec![ProxyChoice::Direct])
        }
    }

    #[tokio::test]
    async fn ac_027_61_pac_only_sees_scheme_and_host() {
        let rec = Arc::new(Recording(Mutex::new(Vec::new())));
        let c = PacCache::new(rec.clone(), PAC_TIMEOUT, PAC_TTL);
        c.resolve(&url(
            "https://api.example.org:8443/version-policy.signed.json?key=SECRET#frag",
        ))
        .await
        .unwrap();
        assert_eq!(
            *rec.0.lock().unwrap(),
            vec!["https://api.example.org/".to_string()]
        );
    }

    #[tokio::test]
    async fn nfr_027_07_remembered_lookup_is_fast() {
        let c = PacCache::new(
            Arc::new(Counting {
                calls: Arc::new(AtomicUsize::new(0)),
                delay: Duration::ZERO,
                fail: false,
            }),
            PAC_TIMEOUT,
            PAC_TTL,
        );
        let u = url("https://hf.co/");
        c.resolve(&u).await.unwrap();
        let t = Instant::now();
        for _ in 0..1000 {
            c.resolve(&u).await.unwrap();
        }
        assert!(
            t.elapsed() / 1000 < Duration::from_millis(1),
            "{:?}",
            t.elapsed()
        );
    }
}
