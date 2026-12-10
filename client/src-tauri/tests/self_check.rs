//! SPEC-056 AC-056-46: the release workflow starts every built binary with `--self-check`.

use std::process::Command;

#[test]
fn ac_056_46_self_check_prints_version_and_arch_and_exits_zero() {
    let home = std::env::temp_dir().join(format!("ft-selfcheck-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("temp dir");
    let started = std::time::Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtrans-ai"))
        .arg("--self-check")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &home)
        .env("APPDATA", &home)
        .env("LOCALAPPDATA", &home)
        .output()
        .expect("run the app binary");
    assert!(out.status.success(), "{:?}", out.status);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        text.trim(),
        format!(
            "FlashTransAI {} {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::ARCH
        )
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
    // Nothing was written to the (fake) data folder: no window, no state.
    let written = std::fs::read_dir(&home).map(|d| d.count()).unwrap_or(0);
    assert_eq!(written, 0, "the self-check must not write anything");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn ac_056_46_self_check_reports_through_exit_code_and_an_optional_result_file() {
    let dir = std::env::temp_dir().join(format!("ft-selfcheck-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("result.txt");
    let status = Command::new(env!("CARGO_BIN_EXE_flashtrans-ai"))
        .arg("--self-check")
        .arg(&file)
        .env("HOME", &dir)
        .status()
        .expect("run");
    assert_eq!(status.code(), Some(0));
    let text = std::fs::read_to_string(&file).expect("result file");
    assert!(text.starts_with(&format!("FlashTransAI {} ", env!("CARGO_PKG_VERSION"))));
    // an unwritable result path is a failure that only the exit code can tell
    let bad = dir.join("missing-dir").join("r.txt");
    let status = Command::new(env!("CARGO_BIN_EXE_flashtrans-ai"))
        .arg("--self-check")
        .arg(&bad)
        .env("HOME", &dir)
        .status()
        .expect("run");
    assert_eq!(status.code(), Some(3));
    let _ = std::fs::remove_dir_all(&dir);
}
