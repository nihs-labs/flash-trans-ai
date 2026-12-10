//! `--self-check` of the release workflow (SPEC-056 AC-056-46) and its extras for the Microsoft Store package
//! (SPEC-057): the result file carries `distribution=…` (AC-057-21) and `--self-check sidecar <fixture> <result>`
//! proves that the sandboxed `llama-server` of the package can read a model file kept in the app data folder
//! (AC-057-23). Nothing here runs in a normal start of the app.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::distribution::Distribution;
use crate::sandbox::{self, SandboxBackend, SandboxPolicy, SpawnSpec};
use crate::translate::llama::ChildProc;

/// The word after `--self-check` that selects the sidecar check.
pub const SIDECAR_ARG: &str = "sidecar";
/// How long the sidecar may take to show that it read the model (AC-057-23: ≤ 30 s; the job allows a bit more).
pub const SIDECAR_WAIT: Duration = Duration::from_secs(25);
/// The word after `--self-check` that runs `llama-server --version` from where the app found it (AC-057-24: files
/// under WindowsApps only start inside the package context, so the packaged app runs it).
pub const LLAMA_VERSION_ARG: &str = "llama-version";
/// AC-057-24 / AC-022-13: `--version` must finish within this.
pub const LLAMA_VERSION_LIMIT: Duration = Duration::from_secs(10);

/// Pure: the result file text and the exit code of `--self-check llama-version` for the outcome of the run
/// (`code` = exit code of `llama-server`, `None` = killed after the limit or no code).
pub fn llama_version_report(code: Option<i32>, elapsed: Duration) -> (String, i32) {
    let text = format!(
        "exit={}\nms={}\n",
        code.map_or("none".to_string(), |c| c.to_string()),
        elapsed.as_millis()
    );
    let ok = code == Some(0) && elapsed <= LLAMA_VERSION_LIMIT;
    (text, if ok { 0 } else { 1 })
}

/// `--self-check llama-version <result>`: 0 when `llama-server --version` exited 0 within the limit, 1 when not,
/// 2 when the binary or the result path is missing, 3 when the result file cannot be written.
pub fn run_llama_version_check(args: &[String]) -> i32 {
    let Some(result) = args.iter().find(|a| !a.starts_with("--")) else {
        return 2;
    };
    let Some(program) = crate::translate::llama::locate_binary() else {
        return if std::fs::write(result, "exit=none\nerror=llama-server not found\n").is_err() {
            3
        } else {
            2
        };
    };
    let mut cmd = std::process::Command::new(&program);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let start = Instant::now();
    let code = match cmd.spawn() {
        Ok(mut child) => loop {
            match child.try_wait() {
                Ok(Some(st)) => break st.code(),
                Ok(None) if start.elapsed() > LLAMA_VERSION_LIMIT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break None,
            }
        },
        Err(_) => None,
    };
    let (text, rc) = llama_version_report(code, start.elapsed());
    if std::fs::write(result, text).is_err() {
        return 3;
    }
    rc
}

/// `FlashTransAI <version> <arch>` then `distribution=store|direct` (AC-057-21). The first line is what the
/// SPEC-056 consumers compare by prefix.
pub fn result_text(first_line: &str, dist: Distribution) -> String {
    format!("{first_line}\ndistribution={}\n", dist.as_str())
}

/// The identifier of this app (`tauri.conf.json`), the name of its data folder.
pub fn app_identifier() -> String {
    serde_json::from_str::<serde_json::Value>(include_str!("../tauri.conf.json"))
        .ok()
        .and_then(|v| v["identifier"].as_str().map(str::to_string))
        .unwrap_or_else(|| "io.github.nihs-labs.flashtransai".to_string())
}

/// The app data folder the way Tauri computes it (`<data dir>/<identifier>`); `env` and `os` are injected.
pub fn app_data_dir_from(
    env: impl Fn(&str) -> Option<OsString>,
    os: &str,
    identifier: &str,
) -> Option<PathBuf> {
    let base = match os {
        "windows" => PathBuf::from(env("APPDATA")?),
        "macos" => PathBuf::from(env("HOME")?).join("Library/Application Support"),
        _ => match env("XDG_DATA_HOME") {
            Some(d) if !d.is_empty() => PathBuf::from(d),
            _ => PathBuf::from(env("HOME")?).join(".local/share"),
        },
    };
    Some(base.join(identifier))
}

/// llama.cpp prints `llama_model_loader: loaded meta data with N key-value pairs …` once it has read the file; an
/// unreadable file gives a load error instead.
pub fn log_shows_model_read(log: &str) -> bool {
    log.lines()
        .any(|l| l.contains("llama_model_loader") && l.contains("loaded meta data with"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarReport {
    pub mechanism: Option<String>,
    pub loopback_exempt: bool,
    pub model_read: bool,
    pub error: Option<String>,
    pub log_tail: String,
}

impl SidecarReport {
    /// The text of the result file; the workflow greps `sandbox=` and `model_read=`.
    pub fn render(&self) -> String {
        let mut out = format!(
            "sandbox={}\nloopback_exempt={}\nmodel_read={}\n",
            self.mechanism.as_deref().unwrap_or("none"),
            self.loopback_exempt,
            self.model_read
        );
        if let Some(e) = &self.error {
            out.push_str(&format!("error={e}\n"));
        }
        out.push_str("log:\n");
        out.push_str(&self.log_tail);
        out.push('\n');
        out
    }

    pub fn ok(&self) -> bool {
        self.mechanism.is_some() && self.model_read && self.error.is_none()
    }
}

fn tail(log: &str, lines: usize) -> String {
    let all: Vec<&str> = log.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

pub struct SidecarCheck<'a> {
    pub backend: &'a dyn SandboxBackend,
    pub program: &'a Path,
    pub app_data: &'a Path,
    pub fixture: &'a Path,
    pub loopback_exempt: bool,
    pub wait: Duration,
}

/// Copies the fixture to `<app_data>/models/`, starts `llama-server` on it through `backend` and waits for the
/// loader to show that it read the file. Always cleans up the copy, the scratch folder and the process.
pub fn sidecar_check(c: &SidecarCheck<'_>) -> SidecarReport {
    let mut report = SidecarReport {
        mechanism: None,
        loopback_exempt: c.loopback_exempt,
        model_read: false,
        error: None,
        log_tail: String::new(),
    };
    let models = c.app_data.join("models");
    let model = models.join("self-check.gguf");
    let scratch = c.app_data.join("self-check-scratch");
    let result = (|| -> Result<(), String> {
        std::fs::create_dir_all(&models).map_err(|e| format!("models folder: {e}"))?;
        std::fs::copy(c.fixture, &model).map_err(|e| format!("copy fixture: {e}"))?;
        sandbox::reset_scratch(&scratch).map_err(|e| format!("scratch folder: {e}"))?;
        let status = c.backend.status();
        report.mechanism = status.mechanism.clone();
        if status.blocks_start() {
            return Err(format!(
                "sandbox unavailable: {}",
                status.detail.unwrap_or_default()
            ));
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("port: {e}"))?
            .port();
        let log_file = scratch.join("llama.log");
        let policy = SandboxPolicy::for_llama(c.program, &model, &scratch, port, None);
        let spec = SpawnSpec {
            program: c.program.to_path_buf(),
            args: vec![
                "-m".into(),
                model.to_string_lossy().into_owned(),
                "--host".into(),
                "127.0.0.1".into(),
                "--port".into(),
                port.to_string(),
                "--log-file".into(),
                log_file.to_string_lossy().into_owned(),
                // The `llama_model_loader: loaded meta data with …` line is only logged at debug verbosity
                // (llama.cpp b12551); without it a model that was read cannot be told from one that was not.
                "-lv".into(),
                "4".into(),
            ],
        };
        let mut child = c.backend.spawn(&spec, &policy).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + c.wait;
        let mut log = String::new();
        loop {
            log = std::fs::read(&log_file)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or(log);
            if log_shows_model_read(&log) || !child.alive() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        stop(child.as_mut());
        // The process may write the last lines while it stops.
        log = std::fs::read(&log_file)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or(log);
        report.model_read = log_shows_model_read(&log);
        report.log_tail = tail(&log, 40);
        if !report.model_read {
            return Err("llama-server did not show that it read the model file".into());
        }
        Ok(())
    })();
    if let Err(e) = result {
        report.error = Some(e);
    }
    let _ = std::fs::remove_file(&model);
    let _ = std::fs::remove_dir_all(&scratch);
    report
}

fn stop(child: &mut dyn ChildProc) {
    if child.alive() {
        child.kill();
    }
}

/// `--self-check sidecar <fixture> <result> [--profile <name>]`: exit code 0 when the sandboxed sidecar read the
/// model, 1 when not, 2 when the profile is not allowed here, 3 when the result file cannot be written.
pub fn run_sidecar_self_check(args: &[String]) -> i32 {
    let positional: Vec<&String> = {
        let mut out = Vec::new();
        let mut skip = false;
        for a in args {
            if skip {
                skip = false;
            } else if a == sandbox::PROFILE_FLAG {
                skip = true;
            } else if !a.starts_with("--") {
                out.push(a);
            }
        }
        out
    };
    let (Some(fixture), Some(result)) = (positional.first(), positional.get(1)) else {
        return 2;
    };
    let profile =
        sandbox::flag_value(args, sandbox::PROFILE_FLAG).unwrap_or(sandbox::DEFAULT_PROFILE);
    if !sandbox::profile_allowed(
        profile,
        cfg!(debug_assertions),
        std::env::var_os("CI").is_some(),
    ) {
        return 2;
    }
    let report = match (
        crate::translate::llama::locate_binary(),
        app_data_dir_from(
            |k| std::env::var_os(k),
            std::env::consts::OS,
            &app_identifier(),
        ),
    ) {
        (Some(program), Some(app_data)) => {
            let backend = sandbox::backend_for_profile(profile);
            sidecar_check(&SidecarCheck {
                backend: backend.as_ref(),
                program: &program,
                app_data: &app_data,
                fixture: Path::new(fixture.as_str()),
                loopback_exempt: sandbox::loopback_exempt(profile),
                wait: SIDECAR_WAIT,
            })
        }
        (program, data) => SidecarReport {
            mechanism: None,
            loopback_exempt: false,
            model_read: false,
            error: Some(format!(
                "missing: llama-server={} app_data={}",
                program.is_some(),
                data.is_some()
            )),
            log_tail: String::new(),
        },
    };
    if std::fs::write(result.as_str(), report.render()).is_err() {
        return 3;
    }
    if report.ok() { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::{SandboxError, SandboxStatus};
    use std::sync::Mutex;

    struct Child {
        alive: bool,
        killed: bool,
    }
    impl ChildProc for Child {
        fn pid(&self) -> u32 {
            1
        }
        fn alive(&mut self) -> bool {
            self.alive
        }
        fn kill(&mut self) {
            self.alive = false;
            self.killed = true;
        }
    }

    /// Writes `log` where the real sidecar would (`--log-file`), as if it had started.
    struct FakeBackend {
        status: SandboxStatus,
        log: String,
        seen: Mutex<Vec<(PathBuf, Vec<String>, bool)>>,
    }
    impl SandboxBackend for FakeBackend {
        fn status(&self) -> SandboxStatus {
            self.status.clone()
        }
        fn spawn(
            &self,
            spec: &SpawnSpec,
            policy: &SandboxPolicy,
        ) -> Result<Box<dyn ChildProc>, SandboxError> {
            let model = policy.read_paths[0].join("self-check.gguf");
            self.seen
                .lock()
                .unwrap()
                .push((model.clone(), spec.args.clone(), model.exists()));
            std::fs::write(policy.scratch_dir.join("llama.log"), &self.log)
                .map_err(|e| SandboxError::Spawn(e.to_string()))?;
            Ok(Box::new(Child {
                alive: true,
                killed: false,
            }))
        }
    }

    fn run(log: &str, status: SandboxStatus) -> (SidecarReport, FakeBackend, PathBuf) {
        let dir = tempfile::tempdir().unwrap().keep();
        let fixture = dir.join("fx.gguf");
        std::fs::write(&fixture, b"GGUF").unwrap();
        let app_data = dir.join("data");
        let backend = FakeBackend {
            status,
            log: log.to_string(),
            seen: Mutex::new(Vec::new()),
        };
        let report = sidecar_check(&SidecarCheck {
            backend: &backend,
            program: Path::new("llama-server"),
            app_data: &app_data,
            fixture: &fixture,
            loopback_exempt: true,
            wait: Duration::from_millis(300),
        });
        (report, backend, app_data)
    }

    #[test]
    fn ac_057_21_result_file_has_a_second_line_with_the_distribution() {
        let t = result_text("FlashTransAI 1.3.0 x86_64", Distribution::Store);
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines, ["FlashTransAI 1.3.0 x86_64", "distribution=store"]);
        assert!(result_text("x", Distribution::Direct).ends_with("distribution=direct\n"));
    }

    #[test]
    fn ac_057_23_sidecar_check_copies_the_model_into_app_data_and_reads_the_loader_line() {
        let log = "llama_model_loader: loaded meta data with 3 key-value pairs and 0 tensors from x (version GGUF V3)\n";
        let (r, backend, app_data) = run(log, SandboxStatus::active("windows_appcontainer"));
        assert!(r.ok(), "{r:?}");
        assert!(r.render().contains("sandbox=windows_appcontainer"));
        assert!(r.render().contains("model_read=true"));
        let seen = backend.seen.lock().unwrap();
        // The model was where the app keeps models when the sidecar started, and `-m` points at it.
        assert_eq!(seen[0].0, app_data.join("models").join("self-check.gguf"));
        assert!(seen[0].2, "the copy existed at spawn time");
        assert!(
            seen[0]
                .1
                .contains(&seen[0].0.to_string_lossy().into_owned())
        );
        // Debug verbosity, or llama.cpp b12551 never logs the loader line (checked against the real binary).
        let a = &seen[0].1;
        assert!(a.windows(2).any(|w| w[0] == "-lv" && w[1] == "4"), "{a:?}");
        // Cleaned up afterwards.
        assert!(!app_data.join("models/self-check.gguf").exists());
        assert!(!app_data.join("self-check-scratch").exists());
    }

    #[test]
    fn ac_057_23_open_errors_are_not_a_read_and_a_missing_sandbox_is_reported() {
        let log = "llama_model_load: error loading model: failed to open self-check.gguf: Access is denied\n";
        let (r, _, _) = run(log, SandboxStatus::active("windows_appcontainer"));
        assert!(!r.ok());
        assert!(!r.model_read && r.error.is_some());
        assert!(r.render().contains("model_read=false"));
        let (r, _, _) = run("", SandboxStatus::unavailable("no appcontainer"));
        assert!(!r.ok() && r.mechanism.is_none());
        assert!(r.render().contains("sandbox=none"));
        assert!(!log_shows_model_read("loaded meta data with 3"));
    }

    #[test]
    fn ac_057_24_llama_version_report_needs_exit_0_within_10_s() {
        let (text, rc) = llama_version_report(Some(0), Duration::from_millis(120));
        assert_eq!((text.as_str(), rc), ("exit=0\nms=120\n", 0));
        assert_eq!(llama_version_report(Some(1), Duration::from_millis(5)).1, 1);
        assert_eq!(llama_version_report(None, Duration::from_secs(11)).1, 1);
        assert_eq!(
            llama_version_report(Some(0), Duration::from_millis(10_001)).1,
            1
        );
        assert!(
            llama_version_report(None, Duration::ZERO)
                .0
                .starts_with("exit=none\n")
        );
        assert_eq!(run_llama_version_check(&[]), 2);
    }

    #[test]
    fn ac_057_23_app_data_is_computed_like_tauri_does() {
        let env = |k: &str| match k {
            "APPDATA" => Some("C:\\Users\\u\\AppData\\Roaming".into()),
            "HOME" => Some("/opt/u".into()),
            _ => None,
        };
        let id = app_identifier();
        assert_eq!(id, "io.github.nihs-labs.flashtransai");
        assert_eq!(
            app_data_dir_from(env, "windows", &id),
            Some(PathBuf::from("C:\\Users\\u\\AppData\\Roaming").join(&id))
        );
        assert_eq!(
            app_data_dir_from(env, "macos", &id),
            Some(PathBuf::from("/opt/u/Library/Application Support").join(&id))
        );
        assert_eq!(
            app_data_dir_from(env, "linux", &id),
            Some(PathBuf::from("/opt/u/.local/share").join(&id))
        );
        assert_eq!(app_data_dir_from(|_| None, "windows", &id), None);
    }

    #[test]
    fn ac_057_22_test_profile_needs_a_debug_build_or_ci() {
        use sandbox::{DEFAULT_PROFILE, TEST_PROFILE, profile_allowed};
        assert!(profile_allowed(DEFAULT_PROFILE, false, false));
        assert!(!profile_allowed(TEST_PROFILE, false, false));
        assert!(profile_allowed(TEST_PROFILE, true, false));
        assert!(profile_allowed(TEST_PROFILE, false, true));
        assert!(!profile_allowed("Other", true, true));
    }

    #[test]
    fn ac_057_22_grant_helper_reports_through_exit_code_and_result_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("grant.txt");
        let args = |extra: &[&str]| -> Vec<String> {
            [
                "--grant-sidecar-loopback",
                "--result",
                file.to_str().unwrap(),
            ]
            .iter()
            .chain(extra)
            .map(|s| s.to_string())
            .collect()
        };
        // No flag: not the helper.
        assert_eq!(sandbox::grant_cli(&[], true, true, |_| Ok(())), None);
        let ok = sandbox::grant_cli(
            &args(&["--profile", "FlashTransAI.Sidecar.Test"]),
            false,
            true,
            |p| {
                assert_eq!(p, "FlashTransAI.Sidecar.Test");
                Ok(())
            },
        );
        assert_eq!(ok, Some(0));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "ok");
        let bad = sandbox::grant_cli(&args(&[]), false, false, |_| Err("denied".into()));
        assert_eq!(bad, Some(1));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "error: denied");
        // The test profile is refused in a release build outside CI.
        let refused = sandbox::grant_cli(
            &args(&["--profile", "FlashTransAI.Sidecar.Test"]),
            false,
            false,
            |_| Ok(()),
        );
        assert_eq!(refused, Some(2));
    }
}
