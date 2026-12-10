//! SPEC-027 §4.1 / §4.2: the sandbox applied to a real process on this OS.
//!
//! `sandbox-probe` is started through the same `SandboxBackend::spawn` that
//! starts `llama-server`. Every check also runs once without a sandbox (the
//! control run): it must succeed, otherwise the test is invalid and fails.

use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use flashtrans_ai_lib::sandbox::{
    ALLOWED_ENV, PlainBackend, SandboxBackend, SandboxPolicy, SandboxState, SpawnSpec,
    grant_test_profile, test_backend,
};
use flashtrans_ai_lib::translate::llama::ChildProc;
use serde_json::Value;
use sha2::{Digest, Sha256};

const PROBE: &str = env!("CARGO_BIN_EXE_sandbox-probe");

struct Harness {
    _root: tempfile::TempDir,
    root: PathBuf,
    scratch: PathBuf,
    model_dir: PathBuf,
    model: PathBuf,
    metal_cache: PathBuf,
    counter: AtomicUsize,
    /// Port the sandbox may listen on (Linux, Landlock ABI >= 4).
    listen_port: std::sync::Mutex<Option<u16>>,
    /// SPEC-044: the policy of a process that runs on the GPU.
    gpu_access: std::sync::atomic::AtomicBool,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(dir.path()).expect("canonical");
        let scratch = root.join("cache").join("sidecar-tmp");
        // Spaces and Japanese in the path (SPEC-027 §6.7).
        let model_dir = root.join("app data").join("models").join("テスト 模型");
        std::fs::create_dir_all(&scratch).expect("scratch");
        std::fs::create_dir_all(&model_dir).expect("model dir");
        let metal_cache = root
            .join("user cache")
            .join("io.github.nihs-labs.flashtransai.sidecar");
        std::fs::create_dir_all(metal_cache.join("com.apple.metal")).expect("metal cache");
        Self {
            metal_cache,
            _root: dir,
            root,
            scratch,
            model: model_dir.join("model.gguf"),
            model_dir,
            counter: AtomicUsize::new(0),
            listen_port: std::sync::Mutex::new(None),
            gpu_access: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn policy(&self) -> SandboxPolicy {
        SandboxPolicy {
            program: PathBuf::from(PROBE),
            read_paths: vec![self.model_dir.clone()],
            scratch_dir: self.scratch.clone(),
            listen_port: *self.listen_port.lock().unwrap(),
            // Like the app on macOS: a private cache dir outside the scratch.
            metal_cache_dir: cfg!(target_os = "macos").then(|| self.metal_cache.clone()),
            gpu_access: self.gpu_access.load(Ordering::SeqCst),
            ..Default::default()
        }
    }

    fn out(&self) -> PathBuf {
        let n = self.counter.fetch_add(1, Ordering::SeqCst);
        self.scratch.join(format!("r{n}.json"))
    }

    /// Starts the probe; returns the child and where its answer will appear.
    fn start(&self, backend: &dyn SandboxBackend, args: &[&str]) -> (Box<dyn ChildProc>, PathBuf) {
        let out = self.out();
        let mut a: Vec<String> = vec!["--out".into(), out.to_string_lossy().into_owned()];
        a.extend(args.iter().map(|s| s.to_string()));
        let child = backend
            .spawn(
                &SpawnSpec {
                    program: PathBuf::from(PROBE),
                    args: a,
                },
                &self.policy(),
            )
            .expect("spawn probe");
        (child, out)
    }

    /// Runs the probe to completion and returns its JSON answer.
    fn run(&self, backend: &dyn SandboxBackend, args: &[&str]) -> Value {
        let (mut child, out) = self.start(backend, args);
        let t = Instant::now();
        while child.alive() && t.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(20));
        }
        child.kill();
        let text = std::fs::read_to_string(&out)
            .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"no result (probe died)\"}".into());
        serde_json::from_str(&text).expect("probe json")
    }

    /// Starts `serve` and waits for its port.
    fn serve(&self, backend: &dyn SandboxBackend) -> (Box<dyn ChildProc>, u16) {
        // A fixed port: the sandbox pins the listening port (SPEC-027 AC-027-07).
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("free port");
        *self.listen_port.lock().unwrap() = Some(port);
        let (child, out) = self.start(backend, &["serve", &port.to_string()]);
        let t = Instant::now();
        loop {
            if let Ok(text) = std::fs::read_to_string(&out)
                && let Ok(v) = serde_json::from_str::<Value>(&text)
                && let Some(p) = v["port"].as_u64()
            {
                return (child, p as u16);
            }
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "probe did not start serving"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// A test that cannot run says so out loud. On CI (variable `CI` set) it fails
/// instead: a sandbox test that silently does nothing proves nothing.
fn skip(test: &str, reason: &str) {
    if std::env::var_os("CI").is_some() {
        panic!("{test}: cannot run on CI: {reason}");
    }
    eprintln!("SKIPPED {test}: {reason}");
}

/// The machine cannot take this check (no LAN address, an application
/// firewall in the way): a warning with the reason, never a failure. Not used
/// for "the sandbox is not available", which is [`skip`].
fn warn_not_testable(test: &str, reason: &str) {
    eprintln!("WARNING {test} not checked: {reason}");
}

fn sandbox() -> Option<Arc<dyn SandboxBackend>> {
    let b = test_backend();
    let mut st = b.status();
    if st.needs_consent && std::env::var_os("CI").is_some() {
        // Windows CI: the runner is an administrator; exempt the test profile.
        if let Err(e) = grant_test_profile() {
            panic!("cannot grant loopback to the test profile: {e}");
        }
        st = b.status();
    }
    if st.state == SandboxState::Unavailable || st.needs_consent {
        skip(
            "sandbox tests",
            &format!("sandbox not available: {:?}", st.detail),
        );
        return None;
    }
    Some(b)
}

fn control() -> PlainBackend {
    PlainBackend::control()
}

/// Accepts connections for `secs` and counts them.
struct Listener {
    port: u16,
    count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Listener {
    fn new(bind: &str) -> Option<Self> {
        let l = TcpListener::bind(bind).ok()?;
        l.set_nonblocking(true).ok()?;
        let port = l.local_addr().ok()?.port();
        let count = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (c, s) = (count.clone(), stop.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            while !s.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(20) {
                if l.accept().is_ok() {
                    c.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Some(Self { port, count, stop })
    }

    fn accepted(&self) -> usize {
        std::thread::sleep(Duration::from_millis(200));
        self.count.load(Ordering::SeqCst)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn lan_ip() -> Option<IpAddr> {
    // Connecting a UDP socket sends nothing; it only picks the route.
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

fn ok(v: &Value) -> bool {
    v["ok"].as_bool().unwrap_or(false)
}

#[test]
fn ac_027_01_no_connect_to_loopback() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let mut targets = vec!["127.0.0.1"];
    if TcpListener::bind("[::1]:0").is_ok() {
        targets.push("[::1]");
    }
    for host in targets {
        let l = Listener::new(&format!("{host}:0")).expect("listener");
        let addr = format!("{host}:{}", l.port);
        // control: must connect
        let c = h.run(&control(), &["connect", &addr]);
        assert!(ok(&c), "control run failed, invalid test: {c}");
        assert_eq!(l.accepted(), 1);
        let before = l.count.load(Ordering::SeqCst);
        let t = Instant::now();
        let v = h.run(sb.as_ref(), &["connect", &addr]);
        assert!(!ok(&v), "sandboxed connect to {addr} must fail: {v}");
        assert!(t.elapsed() < Duration::from_secs(4));
        assert_eq!(l.accepted(), before, "listener must see 0 new connections");
    }
}

#[test]
fn ac_027_02_no_connect_to_the_lan_address() {
    let Some(sb) = sandbox() else { return };
    let Some(ip) = lan_ip() else {
        warn_not_testable("ac_027_02", "no non-loopback interface");
        return;
    };
    let h = Harness::new();
    let l = Listener::new("0.0.0.0:0").expect("listener");
    let addr = format!("{ip}:{}", l.port);
    let c = h.run(&control(), &["connect", &addr]);
    assert!(ok(&c), "control run failed, invalid test: {c}");
    let before = l.accepted();
    let v = h.run(sb.as_ref(), &["connect", &addr]);
    assert!(!ok(&v), "sandboxed connect to {addr} must fail: {v}");
    assert_eq!(l.accepted(), before);
}

#[test]
fn ac_027_03_no_udp_datagram_reaches_loopback() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let sock = UdpSocket::bind("127.0.0.1:0").expect("udp");
    sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
    let addr = sock.local_addr().expect("addr").to_string();
    let c = h.run(&control(), &["udp", &addr]);
    assert!(ok(&c), "control run failed, invalid test: {c}");
    let mut buf = [0u8; 64];
    assert_eq!(
        sock.recv_from(&mut buf).map(|(n, _)| n).unwrap_or(0),
        16,
        "control datagram"
    );
    let _ = h.run(sb.as_ref(), &["udp", &addr]);
    assert!(sock.recv_from(&mut buf).is_err(), "no datagram may arrive");
}

#[test]
fn ac_027_04_no_name_resolution_and_no_system_services() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let t = Instant::now();
    let v = h.run(sb.as_ref(), &["resolve", "sandbox-probe.example.org"]);
    assert!(!ok(&v), "{v}");
    assert!(t.elapsed() < Duration::from_secs(8));
    // The control only needs the service to exist, not the Internet.
    let c = h.run(&control(), &["extra"]);
    let s = h.run(sb.as_ref(), &["extra"]);
    #[cfg(target_os = "macos")]
    {
        assert_eq!(c["dnssd_lookup_ok"], true, "control: {c}");
        assert_eq!(c["mdnsresponder_connect_ok"], true, "control: {c}");
        assert_eq!(s["dnssd_lookup_ok"], false, "{s}");
        assert_eq!(s["mdnsresponder_connect_ok"], false, "{s}");
    }
    #[cfg(target_os = "linux")]
    {
        assert_eq!(c["unix_socket_ok"], true, "control: {c}");
        assert_eq!(c["netlink_socket_ok"], true, "control: {c}");
        assert_eq!(s["unix_socket_ok"], false, "{s}");
        assert_eq!(s["netlink_socket_ok"], false, "{s}");
    }
    let _ = (c, s);
}

#[cfg(target_os = "linux")]
#[test]
fn ac_027_05_linux_detours_are_closed() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let tcp = Listener::new("127.0.0.1:0").expect("tcp");
    let udp = UdpSocket::bind("127.0.0.1:0").expect("udp");
    udp.set_read_timeout(Some(Duration::from_secs(1))).ok();
    let (ta, ua) = (
        format!("127.0.0.1:{}", tcp.port),
        udp.local_addr().expect("addr").to_string(),
    );
    let c = h.run(&control(), &["linux-bypass", &ta, &ua]);
    assert_eq!(c["sendmsg_ok"], true, "control: {c}");
    let mut buf = [0u8; 64];
    assert!(udp.recv_from(&mut buf).is_ok(), "control datagram");
    // The control run's TCP Fast Open `sendto` connects too: count from here.
    let before = tcp.accepted();
    assert_eq!(before, 1, "control TCP connection");
    let v = h.run(sb.as_ref(), &["linux-bypass", &ta, &ua]);
    for k in [
        "fastopen_sendto_ok",
        "sendmsg_ok",
        "io_uring_ok",
        "abi32_socket_ok",
        "sctp_socket_ok",
        "inet6_socket_ok",
    ] {
        assert_ne!(v[k], true, "{k}: {v}");
    }
    assert!(udp.recv_from(&mut buf).is_err(), "no datagram");
    assert_eq!(tcp.accepted(), before, "no new TCP connection");
}

#[test]
fn ac_027_06_the_app_can_still_reach_the_server_on_loopback() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let (mut child, port) = h.serve(sb.as_ref());
    let t = Instant::now();
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect to the sandboxed server");
    s.set_read_timeout(Some(Duration::from_secs(2))).ok();
    s.write_all(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n")
        .expect("write");
    let mut body = String::new();
    let _ = s.read_to_string(&mut body);
    child.kill();
    assert!(body.starts_with("HTTP/1.1 200"), "{body}");
    assert!(t.elapsed() < Duration::from_secs(2));
}

/// Listening is limited to the one port the policy names (Seatbelt `local ip
/// "localhost:<port>"`, Landlock `NET_BIND_TCP`). The address cannot be limited
/// by either, so the status stays "Bật một phần" (AC-027-07, ADR-009).
// macOS + Linux only: Windows AppContainer does not limit bind (AC-027-07).
#[cfg(unix)]
#[test]
fn ac_027_07_bind_is_limited_to_the_chosen_port() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    #[cfg(target_os = "linux")]
    {
        let abi = flashtrans_ai_lib::sandbox::linux::landlock_abi();
        if abi < 4 {
            skip(
                "ac_027_07",
                &format!("Landlock ABI {abi} < 4: cannot limit bind"),
            );
            return;
        }
    }
    let free = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("free port");
    *h.listen_port.lock().unwrap() = Some(free);
    // The real check: another port (the probe asks for an ephemeral one), on
    // every address, is refused.
    let v = h.run(sb.as_ref(), &["listen-any"]);
    assert!(!ok(&v), "bind to another port must be refused: {v}");
    // The chosen port on 0.0.0.0: neither Seatbelt nor Landlock can tell the
    // address, so this normally works. Record the real behaviour; if it does
    // the status must be "Bật một phần", never "Đang bật". Checked from this
    // same machine (traffic to the LAN address goes through the loopback
    // interface), which does not replace a check from a second machine on the
    // LAN: see the manual checklist.
    let own = h.run(sb.as_ref(), &["listen-any", &free.to_string()]);
    eprintln!("bind 0.0.0.0:{free} inside the sandbox: {own}");
    if ok(&own) {
        assert_eq!(
            sb.status().state,
            SandboxState::Partial,
            "0.0.0.0 on the chosen port works, so the status may not claim full isolation"
        );
    }
    // And always: the sandbox never reports full isolation while this is open.
    assert_ne!(sb.status().state, SandboxState::Active);
}

fn write_model(path: &Path, size: usize) -> String {
    let mut data = vec![0u8; size];
    let mut x: u32 = 12345;
    for b in data.iter_mut() {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        *b = (x >> 24) as u8;
    }
    std::fs::write(path, &data).expect("model");
    hex::encode(Sha256::digest(&data))
}

#[test]
fn ac_027_08_model_is_readable_at_native_speed() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let sha = write_model(&h.model, 64 * 1024 * 1024);
    let m = h.model.to_string_lossy().into_owned();
    let best = |b: &dyn SandboxBackend| {
        (0..3)
            .map(|_| {
                let v = h.run(b, &["read", &m]);
                assert!(ok(&v), "{v}");
                assert_eq!(v["sha256"], sha.as_str());
                if !v["mmap_sha256"].is_null() {
                    assert_eq!(v["mmap_sha256"], sha.as_str(), "mmap read");
                }
                v["ms"].as_u64().unwrap_or(u64::MAX)
            })
            .min()
            .unwrap_or(u64::MAX)
    };
    let c = best(&control());
    let s = best(sb.as_ref());
    eprintln!("read 64MB: control {c} ms, sandbox {s} ms");
    assert!(
        s as f64 <= c as f64 * 1.1 + 50.0,
        "sandbox {s} ms vs control {c} ms"
    );
}

#[test]
fn ac_027_09_no_writes_outside_the_scratch_dir() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let sha = write_model(&h.model, 1024 * 1024);
    let home = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| h.root.clone());
    let autostart = home.join(format!(".flashtrans-sandbox-test-{}", std::process::id()));
    std::fs::create_dir_all(&autostart).expect("test dir");
    let app_data = h.root.join("app data");
    let targets: Vec<PathBuf> = vec![autostart.join("evil.plist"), app_data.join("evil.txt")];
    for t in &targets {
        let t = t.to_string_lossy().into_owned();
        let c = h.run(&control(), &["write", &t]);
        assert!(ok(&c), "control run failed, invalid test: {c}");
        let _ = std::fs::remove_file(&t);
    }
    let m = h.model.to_string_lossy().into_owned();
    let c = h.run(&control(), &["overwrite", &m]);
    assert!(ok(&c), "control run failed, invalid test: {c}");
    write_model(&h.model, 1024 * 1024); // restore after the control
    for t in &targets {
        let v = h.run(sb.as_ref(), &["write", &t.to_string_lossy()]);
        assert!(!ok(&v), "write to {} must fail: {v}", t.display());
        assert!(!t.exists());
    }
    let v = h.run(sb.as_ref(), &["overwrite", &m]);
    assert!(!ok(&v), "{v}");
    assert_eq!(
        hex::encode(Sha256::digest(std::fs::read(&h.model).expect("read"))),
        sha
    );
    let scratch_file = h.scratch.join("allowed.txt");
    let v = h.run(sb.as_ref(), &["write", &scratch_file.to_string_lossy()]);
    assert!(ok(&v), "scratch must be writable: {v}");
    assert!(scratch_file.exists());
    let _ = std::fs::remove_dir_all(&autostart);
}

#[test]
fn ac_027_10_cannot_start_other_programs() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let cmds: Vec<Vec<&str>> = if cfg!(windows) {
        vec![vec!["cmd.exe", "/c", "exit"]]
    } else {
        vec![
            vec!["/bin/sh", "-c", "true"],
            vec!["/usr/bin/curl", "--version"],
            vec!["/usr/bin/open", "-h"],
        ]
    };
    for cmd in cmds {
        if !Path::new(cmd[0]).exists() && !cfg!(windows) {
            continue;
        }
        let mut a = vec!["exec"];
        a.extend(&cmd);
        let c = h.run(&control(), &a);
        assert!(ok(&c), "control run failed, invalid test ({cmd:?}): {c}");
        let v = h.run(sb.as_ref(), &a);
        if ok(&v) {
            // The OS lets it start a child (Windows, Linux without Landlock):
            // the child inherits the limits, so it cannot connect either.
            let l = Listener::new("127.0.0.1:0").expect("listener");
            let child_out = h.out();
            let addr = format!("127.0.0.1:{}", l.port);
            let v = h.run(
                sb.as_ref(),
                &[
                    "exec",
                    PROBE,
                    "--out",
                    &child_out.to_string_lossy(),
                    "connect",
                    &addr,
                ],
            );
            assert!(ok(&v), "{v}");
            let child: Value =
                serde_json::from_str(&std::fs::read_to_string(&child_out).unwrap_or_default())
                    .unwrap_or(Value::Null);
            assert!(!ok(&child), "child process must not connect: {child}");
            assert_eq!(l.accepted(), 0);
        }
    }
}

#[test]
fn ac_027_11_cannot_touch_the_parent_process() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let v = h.run(sb.as_ref(), &["ptrace"]);
    assert!(ok(&v), "{v}");
    for k in [
        "attach_ok",
        "mem_write_ok",
        "task_for_pid_ok",
        "open_process_ok",
    ] {
        assert_ne!(v[k], true, "{k}: {v}");
    }
    // The control run only proves the call works on Linux; macOS refuses
    // `task_for_pid` for an unentitled caller even without a sandbox.
    #[cfg(target_os = "linux")]
    {
        let c = h.run(&control(), &["ptrace"]);
        assert_eq!(c["attach_ok"], true, "control: {c}");
    }
}

#[test]
fn ac_027_12_environment_is_cleaned() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let bad = [
        "LLAMA_ARG_MODEL_URL",
        "LLAMA_ARG_HF_REPO",
        "HF_TOKEN",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
    ];
    // SAFETY: names no other test reads.
    unsafe {
        for k in bad {
            std::env::set_var(k, "x");
        }
    }
    let v = h.run(sb.as_ref(), &["env"]);
    let c = h.run(&control(), &["env"]);
    // SAFETY: see above.
    unsafe {
        for k in bad {
            std::env::remove_var(k);
        }
    }
    for run in [&v, &c] {
        assert!(ok(run), "{run}");
        let vars: Vec<&str> = run["vars"]
            .as_array()
            .expect("vars")
            .iter()
            .filter_map(|x| x.as_str())
            .collect();
        for var in &vars {
            assert!(
                ALLOWED_ENV.contains(var),
                "unexpected variable {var} in {vars:?}"
            );
        }
        for k in bad {
            assert!(!vars.contains(&k), "{k} leaked");
        }
        assert!(vars.contains(&"TMPDIR") && vars.contains(&"LANG"));
    }
}

#[test]
fn nfr_027_01_sandbox_adds_little_start_up_time() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let measure = |b: &dyn SandboxBackend| -> Vec<u128> {
        (0..20)
            .map(|_| {
                let t = Instant::now();
                let (mut child, port) = h.serve(b);
                let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
                s.write_all(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n").ok();
                let mut body = String::new();
                s.set_read_timeout(Some(Duration::from_secs(2))).ok();
                let _ = s.read_to_string(&mut body);
                let ms = t.elapsed().as_millis();
                child.kill();
                assert!(body.contains("200"), "{body}");
                ms
            })
            .collect()
    };
    let p95 = |mut v: Vec<u128>| {
        v.sort();
        v[v.len() * 95 / 100 - 1]
    };
    let (c, s) = (p95(measure(&control())), p95(measure(sb.as_ref())));
    eprintln!("start-up p95: control {c} ms, sandbox {s} ms");
    assert!(s <= c + 150, "sandbox {s} ms vs control {c} ms");
}

/// AC-027-20 (CI release, also on a dev machine with the real binary): the
/// packaged `llama-server` starts through the sandbox backend.
#[test]
#[ignore = "needs the real llama-server (scripts/fetch-llama.sh) or FLASHTRANS_LLAMA_SERVER"]
fn ac_027_20_llama_server_version_runs_through_the_sandbox() {
    let Some(sb) = sandbox() else { return };
    let bin = flashtrans_ai_lib::translate::llama::locate_binary().expect("llama-server not found");
    let h = Harness::new();
    let policy = SandboxPolicy {
        program: bin.clone(),
        read_paths: vec![h.model_dir.clone()],
        scratch_dir: h.scratch.clone(),
        listen_port: None,
        metal_cache_dir: None,
        ..Default::default()
    };
    let mut child = sb
        .spawn(
            &SpawnSpec {
                program: bin,
                args: vec!["--version".into()],
            },
            &policy,
        )
        .expect("spawn llama-server");
    let t = Instant::now();
    while child.alive() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!child.alive(), "--version did not finish in 10 s");
    assert_eq!(child.exit_code(), Some(0));
}

/// An open connected socket that the app forgot to mark close-on-exec must not
/// reach the sandbox (it could be written to without `connect`).
#[cfg(unix)]
#[test]
fn ac_027_01_inherited_descriptors_are_closed() {
    use std::os::fd::AsRawFd;
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let l = Listener::new("127.0.0.1:0").expect("listener");
    let s = TcpStream::connect(("127.0.0.1", l.port)).expect("connect");
    // SAFETY: clearing FD_CLOEXEC on our own socket, to imitate a leaked descriptor.
    unsafe {
        let fd = s.as_raw_fd();
        let f = libc::fcntl(fd, libc::F_GETFD);
        libc::fcntl(fd, libc::F_SETFD, f & !libc::FD_CLOEXEC);
    }
    let fd = s.as_raw_fd() as i64;
    let c = h.run(&control(), &["fds"]);
    let seen = |v: &Value| {
        v["fds"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x.as_i64() == Some(fd)))
    };
    assert!(seen(&c), "control run failed, invalid test: {c}");
    let v = h.run(sb.as_ref(), &["fds"]);
    assert!(ok(&v), "{v}");
    assert!(!seen(&v), "leaked socket {fd} reached the sandbox: {v}");
    assert_eq!(v["fds"].as_array().map(Vec::len), Some(0), "{v}");
}

/// SPEC-027 AC-027-75 (macOS): the Metal cache directory is writable, nothing
/// next to it is: not the shared `com.apple.metal` cache, not a sibling in the
/// per-user cache directory, not the home directory.
#[cfg(target_os = "macos")]
#[test]
fn ac_027_75_only_the_private_metal_cache_is_writable() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let rand = format!("flashtrans-probe-{}", std::process::id());
    let a = h.metal_cache.join("com.apple.metal").join("x");
    let user_cache = flashtrans_ai_lib::sandbox::darwin_user_cache_dir();
    let home = std::env::var("HOME").map(PathBuf::from).expect("HOME");
    let home_probe = home.join(format!(".{rand}"));
    std::fs::create_dir_all(&home_probe).expect("home probe dir");
    let mut cleanup = vec![home_probe.clone()];
    let mut denied: Vec<PathBuf> = vec![home_probe.join("evil.txt")];
    if let Some(uc) = &user_cache {
        let shared = uc.join("com.apple.metal");
        if shared.is_dir() {
            let b = shared.join(&rand);
            cleanup.push(b.clone());
            denied.push(b);
        } else {
            warn_not_testable("ac_027_75 (b)", "no shared com.apple.metal cache dir here");
        }
        let sibling = uc.join(&rand);
        std::fs::create_dir_all(&sibling).expect("sibling dir");
        cleanup.push(sibling.clone());
        denied.push(sibling.join("x"));
    } else {
        warn_not_testable("ac_027_75 (b, c)", "confstr gave no cache dir");
    }
    // Control: without a sandbox every target is writable.
    for t in denied.iter().chain(std::iter::once(&a)) {
        let c = h.run(&control(), &["write", &t.to_string_lossy()]);
        assert!(ok(&c), "control run failed, invalid test: {c}");
        let _ = std::fs::remove_file(t);
    }
    let v = h.run(sb.as_ref(), &["write", &a.to_string_lossy()]);
    assert!(ok(&v), "the private cache must be writable: {v}");
    assert!(a.exists());
    for t in &denied {
        let v = h.run(sb.as_ref(), &["write", &t.to_string_lossy()]);
        assert!(!ok(&v), "write to {} must fail: {v}", t.display());
        assert!(!t.exists(), "{} exists", t.display());
    }
    for c in cleanup {
        let _ = std::fs::remove_dir_all(&c);
        let _ = std::fs::remove_file(&c);
    }
}

/// SPEC-027 AC-027-72 / 73 / 75 (macOS), review B1: a hijacked sidecar swaps
/// its own writable directory (Metal cache, then scratch) for a symlink to `/`;
/// the next start must not turn that into a write grant on the whole disk.
#[cfg(target_os = "macos")]
#[test]
fn ac_027_75_a_symlink_swapped_in_by_the_sidecar_grants_nothing() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let home = std::env::var("HOME").map(PathBuf::from).expect("HOME");
    let rand = format!("flashtrans-probe-b1-{}", std::process::id());
    let home_file = home.join(&rand);
    let trash = h.scratch.join("moved");
    // (1) the Metal cache directory -> symlink to /
    let v = h.run(
        sb.as_ref(),
        &[
            "swap-with-symlink",
            &h.metal_cache.to_string_lossy(),
            &trash.to_string_lossy(),
            "/",
        ],
    );
    assert!(ok(&v), "the swap itself must work inside the sandbox: {v}");
    assert!(
        std::fs::symlink_metadata(&h.metal_cache)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    );
    // Next start: the app repairs the directory first.
    let v = h.run(sb.as_ref(), &["write", &home_file.to_string_lossy()]);
    assert!(!ok(&v), "write to $HOME must still fail: {v}");
    assert!(!home_file.exists());
    assert!(
        !std::fs::symlink_metadata(&h.metal_cache)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the symlink must be gone"
    );
    // (2) scratch -> symlink to / (moved into the cache, the other writable area)
    let moved = h.metal_cache.join("scratch-moved");
    let v = h.run(
        sb.as_ref(),
        &[
            "swap-with-symlink",
            &h.scratch.to_string_lossy(),
            &moved.to_string_lossy(),
            "/",
        ],
    );
    // The result file lives in scratch, which was just moved: only the effect counts.
    let _ = v;
    assert!(
        std::fs::symlink_metadata(&h.scratch)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false),
        "the scratch swap must work inside the sandbox"
    );
    {
        let v = h.run(sb.as_ref(), &["write", &home_file.to_string_lossy()]);
        assert!(!ok(&v), "write to $HOME must still fail: {v}");
        assert!(!home_file.exists());
        assert!(
            !std::fs::symlink_metadata(&h.scratch)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
    let _ = std::fs::remove_file(&home_file);
}

/// SPEC-044 AC-044-50: a policy with `gpu_access = true` closes the network as
/// much as the CPU one: no TCP connect, no UDP, no name lookup, no listening on
/// another port.
#[test]
fn ac_044_50_gpu_access_does_not_open_the_network() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    h.gpu_access.store(true, Ordering::SeqCst);
    let l = Listener::new("127.0.0.1:0").expect("listener");
    let addr = format!("127.0.0.1:{}", l.port);
    let before = l.accepted();
    let v = h.run(sb.as_ref(), &["connect", &addr]);
    assert!(!ok(&v), "connect must fail: {v}");
    assert_eq!(l.accepted(), before, "listener must see 0 new connections");
    let sock = UdpSocket::bind("127.0.0.1:0").expect("udp");
    sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
    let uaddr = sock.local_addr().expect("addr").to_string();
    let _ = h.run(sb.as_ref(), &["udp", &uaddr]);
    let mut buf = [0u8; 64];
    assert!(sock.recv_from(&mut buf).is_err(), "no datagram may arrive");
    let v = h.run(sb.as_ref(), &["resolve", "sandbox-probe.example.org"]);
    assert!(!ok(&v), "{v}");
    let free = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("free port");
    *h.listen_port.lock().unwrap() = Some(free);
    let v = h.run(sb.as_ref(), &["listen-any"]);
    assert!(!ok(&v), "bind to another port must be refused: {v}");
}

/// SPEC-027 AC-027-76 (macOS): with the new profile the network probes give
/// the same result as before (the profile of every test here has METAL_CACHE).
#[cfg(target_os = "macos")]
#[test]
fn ac_027_76_network_stays_closed_with_the_metal_cache_rules() {
    let Some(sb) = sandbox() else { return };
    let h = Harness::new();
    let l = Listener::new("127.0.0.1:0").expect("listener");
    let addr = format!("127.0.0.1:{}", l.port);
    let before = l.accepted();
    let v = h.run(sb.as_ref(), &["connect", &addr]);
    assert!(!ok(&v), "connect must fail: {v}");
    assert_eq!(l.accepted(), before);
    let v = h.run(sb.as_ref(), &["resolve", "sandbox-probe.example.org"]);
    assert!(!ok(&v), "{v}");
    let s = h.run(sb.as_ref(), &["extra"]);
    assert_eq!(s["dnssd_lookup_ok"], false, "{s}");
    assert_eq!(s["mdnsresponder_connect_ok"], false, "{s}");
    let free = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("free port");
    *h.listen_port.lock().unwrap() = Some(free);
    let v = h.run(sb.as_ref(), &["listen-any"]);
    assert!(!ok(&v), "bind to another port must be refused: {v}");
}

/// NFR-027-09 (macOS, manual): time from spawn to `/health` = 200 for the real
/// `llama-server` and a real model in the sandbox, 3 runs. Needs
/// `FLASHTRANS_LLAMA_SERVER` (or the bundled binary) and `FLASHTRANS_PERF_MODEL`.
/// `FLASHTRANS_NFR09_BEFORE=1` also times the profile before the amendment.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs the real llama-server and a real model (FLASHTRANS_PERF_MODEL)"]
fn nfr_027_09_model_loads_fast_with_a_warm_metal_cache() {
    let Some(sb) = sandbox() else { return };
    let bin = flashtrans_ai_lib::translate::llama::locate_binary().expect("llama-server not found");
    let model =
        PathBuf::from(std::env::var("FLASHTRANS_PERF_MODEL").expect("FLASHTRANS_PERF_MODEL"));
    let h = Harness::new();
    let user_cache = flashtrans_ai_lib::sandbox::darwin_user_cache_dir();
    let cache = flashtrans_ai_lib::sandbox::prepare_metal_cache(user_cache.as_deref(), &h.scratch);
    let health = |port: u16| -> bool {
        TcpStream::connect(("127.0.0.1", port))
            .and_then(|mut s| {
                s.set_read_timeout(Some(Duration::from_millis(500)))?;
                s.write_all(b"GET /health HTTP/1.0\r\n\r\n")?;
                let mut b = String::new();
                s.read_to_string(&mut b)?;
                Ok(b.starts_with("HTTP/1.0 200") || b.starts_with("HTTP/1.1 200"))
            })
            .unwrap_or(false)
    };
    let args = |port: u16| -> Vec<String> {
        [
            "-m",
            &model.to_string_lossy(),
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "-c",
            "2048",
            "-t",
            "4",
            "--no-webui",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    };
    let free_port = || {
        TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("port")
    };
    let mut after = vec![];
    for _ in 0..4 {
        let port = free_port();
        let policy = SandboxPolicy::for_llama(&bin, &model, &h.scratch, port, Some(cache.clone()));
        let t = Instant::now();
        let mut child = sb
            .spawn(
                &SpawnSpec {
                    program: bin.clone(),
                    args: args(port),
                },
                &policy,
            )
            .expect("spawn llama-server");
        while !health(port) && t.elapsed() < Duration::from_secs(60) && child.alive() {
            std::thread::sleep(Duration::from_millis(25));
        }
        after.push(t.elapsed().as_millis());
        child.kill();
        std::thread::sleep(Duration::from_millis(500));
    }
    eprintln!("NFR-027-09 load_ms with the private Metal cache (1st may be cold): {after:?}");
    assert!(*after.last().unwrap() <= 1500, "{after:?}");
    if std::env::var_os("FLASHTRANS_NFR09_BEFORE").is_some() {
        // The profile before the amendment, run directly (no METAL_CACHE).
        let old = include_str!("fixtures/llama-server.before-spec027-4_5.sb");
        let mut before = vec![];
        for _ in 0..3 {
            let port = free_port();
            let bd = std::fs::canonicalize(bin.parent().unwrap()).unwrap();
            let md = std::fs::canonicalize(model.parent().unwrap()).unwrap();
            let t = Instant::now();
            let mut child = std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", old])
                .arg("-D")
                .arg(format!("BIN_DIR={}", bd.display()))
                .arg("-D")
                .arg(format!("MODEL_DIR={}", md.display()))
                .arg("-D")
                .arg(format!("SCRATCH={}", h.scratch.display()))
                .arg("-D")
                .arg(format!("PROGRAM={}", bin.display()))
                .arg("-D")
                .arg(format!("LISTEN_PORT={port}"))
                .arg(&bin)
                .args(args(port))
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("TMPDIR", &h.scratch)
                .env("LANG", "C.UTF-8")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn old profile");
            while !health(port) && t.elapsed() < Duration::from_secs(90) {
                std::thread::sleep(Duration::from_millis(50));
            }
            before.push(t.elapsed().as_millis());
            let _ = child.kill();
            let _ = child.wait();
        }
        eprintln!("NFR-027-09 load_ms with the profile before the amendment: {before:?}");
    }
}
