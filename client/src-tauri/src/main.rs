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
    // Only the app's own profile; the test profile only in a debug build or on CI.
    #[cfg(windows)]
    {
        let all: Vec<String> = std::env::args().collect();
        if let Some(code) = flashtrans_ai_lib::sandbox::grant_cli(
            &all,
            cfg!(debug_assertions),
            std::env::var_os("CI").is_some(),
            flashtrans_ai_lib::sandbox::run_grant_helper,
        ) {
            std::process::exit(code);
        }
    }
    // SPEC-057 AC-057-17: the Store build needs the WebView2 Runtime; say so before any window exists.
    if let Some(code) = flashtrans_ai_lib::startup_preflight() {
        std::process::exit(code);
    }
    flashtrans_ai_lib::run()
}
