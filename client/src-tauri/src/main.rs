// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // SPEC-056 AC-056-46: `--self-check` prints `FlashTransAI <version> <arch>` and exits 0. It runs
    // before anything else: no window, no network, nothing written to the app data folder.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = flashtrans_ai_lib::run_self_check(&args) {
        std::process::exit(code);
    }
    // SPEC-027 AC-027-16: the elevated helper of the Windows sandbox. It only
    // exempts the sidecar's AppContainer from the loopback block, then exits.
    #[cfg(windows)]
    if std::env::args().any(|a| a == flashtrans_ai_lib::sandbox::GRANT_FLAG) {
        let args: Vec<String> = std::env::args().collect();
        let profile = args
            .iter()
            .position(|a| a == flashtrans_ai_lib::sandbox::PROFILE_FLAG)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
            .unwrap_or(flashtrans_ai_lib::sandbox::DEFAULT_PROFILE);
        // Only the app's own profile; the test profile only in a debug build or on CI.
        let allowed = profile == flashtrans_ai_lib::sandbox::DEFAULT_PROFILE
            || (profile == flashtrans_ai_lib::sandbox::TEST_PROFILE
                && (cfg!(debug_assertions) || std::env::var_os("CI").is_some()));
        if !allowed {
            std::process::exit(2);
        }
        let code = match flashtrans_ai_lib::sandbox::run_grant_helper(profile) {
            Ok(()) => 0,
            Err(_) => 1,
        };
        std::process::exit(code);
    }
    flashtrans_ai_lib::run()
}
