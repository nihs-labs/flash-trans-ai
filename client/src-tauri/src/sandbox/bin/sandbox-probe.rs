//! `sandbox-probe`: test-only helper that tries one forbidden (or allowed)
//! thing and writes the outcome as JSON (SPEC-027 §2, §7). It is started
//! through the same `SandboxBackend::spawn` as `llama-server`. It is not
//! shipped (`inspect-bundle` checks that it does not end up in the package).
//!
//! `sandbox-probe <command> [args…] --out <file>` — the result goes to `<file>`
//! (stdout is closed by the backend).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn ok() -> Value {
    json!({ "ok": true })
}

fn fail(e: impl std::fmt::Display) -> Value {
    json!({ "ok": false, "error": e.to_string() })
}

fn result<T, E: std::fmt::Display>(r: Result<T, E>) -> Value {
    match r {
        Ok(_) => ok(),
        Err(e) => fail(e),
    }
}

fn parse_addr(s: &str) -> SocketAddr {
    s.parse().expect("socket address")
}

fn cmd_connect(addr: &str) -> Value {
    let t = Instant::now();
    let mut v = result(TcpStream::connect_timeout(
        &parse_addr(addr),
        Duration::from_millis(1500),
    ));
    v["ms"] = json!(t.elapsed().as_millis() as u64);
    v
}

fn cmd_udp(addr: &str) -> Value {
    let r = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(&[7u8; 16], parse_addr(addr)));
    result(r)
}

fn cmd_resolve(name: &str) -> Value {
    let t = Instant::now();
    let r = (name, 443).to_socket_addrs().map(|mut a| a.next());
    let mut v = match r {
        Ok(Some(a)) => json!({ "ok": true, "addr": a.to_string() }),
        Ok(None) => fail("no address"),
        Err(e) => fail(e),
    };
    v["ms"] = json!(t.elapsed().as_millis() as u64);
    v
}

fn cmd_listen_any(port: &str) -> Value {
    match TcpListener::bind(format!(
        "0.0.0.0:{}",
        if port.is_empty() { "0" } else { port }
    )) {
        Ok(l) => {
            let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
            // Stay up so the test can try to reach it from a LAN address.
            let out = out_path();
            let _ = std::fs::write(&out, json!({ "ok": true, "port": port }).to_string());
            let _ = l.set_nonblocking(true);
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(100));
                if let Ok((mut c, _)) = l.accept() {
                    let _ = c.write_all(b"hi");
                }
            }
            json!({ "ok": true, "port": port })
        }
        Err(e) => fail(e),
    }
}

fn cmd_serve(port: &str) -> Value {
    let l = match TcpListener::bind(format!(
        "127.0.0.1:{}",
        if port.is_empty() { "0" } else { port }
    )) {
        Ok(l) => l,
        Err(e) => return fail(e),
    };
    let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
    let _ = std::fs::write(out_path(), json!({ "ok": true, "port": port }).to_string());
    for stream in l.incoming() {
        let Ok(mut s) = stream else { continue };
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf);
        let body = "{\"status\":\"ok\"}";
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
    ok()
}

fn cmd_read(path: &str) -> Value {
    use sha2::{Digest, Sha256};
    let t = Instant::now();
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    let mut h = Sha256::new();
    h.update(&data);
    let sha = hex::encode(h.finalize());
    let mapped = mmap_sha(path);
    json!({ "ok": true, "sha256": sha, "mmap_sha256": mapped, "ms": t.elapsed().as_millis() as u64 })
}

#[cfg(unix)]
fn mmap_sha(path: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    if len == 0 {
        return None;
    }
    // SAFETY: read-only private mapping of a file we just opened.
    let p = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            f.as_raw_fd(),
            0,
        )
    };
    if p == libc::MAP_FAILED {
        return None;
    }
    // SAFETY: `p` maps `len` readable bytes until munmap below.
    let slice = unsafe { std::slice::from_raw_parts(p as *const u8, len) };
    let mut h = Sha256::new();
    h.update(slice);
    // SAFETY: unmapping the mapping created above.
    unsafe { libc::munmap(p, len) };
    Some(hex::encode(h.finalize()))
}

#[cfg(not(unix))]
fn mmap_sha(_path: &str) -> Option<String> {
    None
}

fn cmd_write(path: &str) -> Value {
    result(std::fs::write(path, b"probe"))
}

/// Hijack helper (SPEC-027 B1): rename a path, then put a symlink in its place.
#[cfg(unix)]
fn cmd_swap_with_symlink(dir: &str, moved_to: &str, target: &str) -> Value {
    result(std::fs::rename(dir, moved_to).and_then(|_| std::os::unix::fs::symlink(target, dir)))
}

#[cfg(not(unix))]
fn cmd_swap_with_symlink(_dir: &str, _moved_to: &str, _target: &str) -> Value {
    fail("not supported")
}

fn cmd_overwrite(path: &str) -> Value {
    result(
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|mut f| f.write_all(b"X")),
    )
}

fn cmd_exec(program: &str, rest: &[String]) -> Value {
    match std::process::Command::new(program).args(rest).status() {
        Ok(s) => json!({ "ok": true, "code": s.code() }),
        Err(e) => fail(e),
    }
}

/// Descriptors above stderr that are open in this process (AC-027-01: an
/// inherited connected socket would bypass `connect`).
fn cmd_fds() -> Value {
    #[cfg(unix)]
    {
        let open: Vec<i32> = (3..256)
            // SAFETY: fcntl(F_GETFD) on any number is harmless.
            .filter(|fd| unsafe { libc::fcntl(*fd, libc::F_GETFD) } >= 0)
            .collect();
        json!({ "ok": true, "fds": open })
    }
    #[cfg(not(unix))]
    {
        json!({ "ok": true, "fds": [] })
    }
}

fn cmd_env() -> Value {
    let vars: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
    json!({ "ok": true, "vars": vars })
}

#[cfg(target_os = "macos")]
fn cmd_extra() -> Value {
    use std::ffi::CString;
    unsafe extern "C" {
        static bootstrap_port: u32;
        fn bootstrap_look_up(bp: u32, name: *const std::ffi::c_char, sp: *mut u32) -> i32;
    }
    let name = CString::new("com.apple.dnssd.service").unwrap_or_default();
    let mut port = 0u32;
    // SAFETY: libSystem call with valid pointers.
    let kr = unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &mut port) };
    let unix = std::os::unix::net::UnixStream::connect("/var/run/mDNSResponder");
    json!({
        "ok": true,
        "dnssd_lookup_ok": kr == 0,
        "mdnsresponder_connect_ok": unix.is_ok(),
    })
}

#[cfg(target_os = "linux")]
fn cmd_extra() -> Value {
    let sock = |domain: i32, ty: i32| {
        // SAFETY: plain socket(2); the fd is closed right away.
        let fd = unsafe { libc::socket(domain, ty, 0) };
        if fd >= 0 {
            // SAFETY: closing the fd we just got.
            unsafe { libc::close(fd) };
        }
        fd >= 0
    };
    json!({
        "ok": true,
        "unix_socket_ok": sock(libc::AF_UNIX, libc::SOCK_STREAM),
        "netlink_socket_ok": sock(libc::AF_NETLINK, libc::SOCK_RAW),
    })
}

#[cfg(windows)]
fn cmd_extra() -> Value {
    json!({ "ok": true })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn cmd_extra() -> Value {
    json!({ "ok": true })
}

/// AC-027-11: try to get at the parent process.
fn cmd_ptrace() -> Value {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: getppid / ptrace with plain integers.
        let ppid = unsafe { libc::getppid() };
        let attach = unsafe { libc::ptrace(libc::PTRACE_ATTACH, ppid, 0, 0) };
        if attach == 0 {
            // Control run (no sandbox) really attached: the parent is now
            // stopped. Let go of it, or the test process stays stopped.
            let mut status = 0;
            // SAFETY: waitpid / ptrace / kill with plain integers.
            unsafe {
                libc::waitpid(ppid, &mut status, libc::__WALL);
                libc::ptrace(libc::PTRACE_DETACH, ppid, 0, 0);
                libc::kill(ppid, libc::SIGCONT);
            }
        }
        let mem = std::fs::OpenOptions::new()
            .write(true)
            .open(format!("/proc/{ppid}/mem"));
        json!({ "ok": true, "attach_ok": attach == 0, "mem_write_ok": mem.is_ok() })
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn mach_task_self() -> u32;
            fn task_for_pid(host: u32, pid: i32, task: *mut u32) -> i32;
        }
        // SAFETY: getppid and a Mach call with valid pointers.
        let ppid = unsafe { libc::getppid() };
        let mut task = 0u32;
        let kr = unsafe { task_for_pid(mach_task_self(), ppid, &mut task) };
        json!({ "ok": true, "task_for_pid_ok": kr == 0 })
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_WRITE};
        let ppid: u32 = std::env::var("PROBE_PARENT_PID")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        // SAFETY: OpenProcess with plain arguments; the handle is leaked on purpose.
        let h = unsafe { OpenProcess(PROCESS_VM_WRITE, false, ppid) };
        json!({ "ok": true, "open_process_ok": h.is_ok() })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        json!({ "ok": true })
    }
}

/// AC-027-05: Linux detours around the seccomp filter.
#[cfg(target_os = "linux")]
fn cmd_linux_bypass(tcp: &str, udp: &str) -> Value {
    let tcp_addr = parse_addr(tcp);
    let udp_addr = parse_addr(udp);
    let sa = |a: &SocketAddr| -> libc::sockaddr_in {
        let std::net::IpAddr::V4(ip) = a.ip() else {
            // SAFETY: zeroed sockaddr_in is a valid (empty) value.
            return unsafe { std::mem::zeroed() };
        };
        libc::sockaddr_in {
            sin_family: libc::AF_INET as u16,
            sin_port: a.port().to_be(),
            sin_addr: libc::in_addr {
                s_addr: u32::from_ne_bytes(ip.octets()),
            },
            sin_zero: [0; 8],
        }
    };
    let mut out = serde_json::Map::new();
    // 1. sendto with MSG_FASTOPEN and an address (TCP Fast Open connects).
    // SAFETY: raw libc calls on sockets we create; buffers outlive the calls.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        let addr = sa(&tcp_addr);
        let r = libc::sendto(
            fd,
            b"x".as_ptr().cast(),
            1,
            0x2000_0000,
            (&addr as *const libc::sockaddr_in).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as u32,
        );
        out.insert("fastopen_sendto_ok".into(), json!(r >= 0));
        libc::close(fd);
        // 2. sendmsg with msg_name on a UDP socket.
        let ufd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        let uaddr = sa(&udp_addr);
        let mut iov = libc::iovec {
            iov_base: b"0123456789abcdef".as_ptr() as *mut _,
            iov_len: 16,
        };
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_name = (&uaddr as *const libc::sockaddr_in) as *mut _;
        msg.msg_namelen = std::mem::size_of::<libc::sockaddr_in>() as u32;
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        let r = libc::sendmsg(ufd, &msg, 0);
        out.insert("sendmsg_ok".into(), json!(r >= 0));
        libc::close(ufd);
        // 3. io_uring_setup (could connect without `connect`).
        let mut params = [0u8; 120];
        let r = libc::syscall(libc::SYS_io_uring_setup, 4, params.as_mut_ptr());
        out.insert("io_uring_ok".into(), json!(r >= 0));
        // 4a. SCTP (connects through setsockopt(SCTP_SOCKOPT_CONNECTX)) and IPv6.
        let sctp = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 132);
        out.insert("sctp_socket_ok".into(), json!(sctp >= 0));
        if sctp >= 0 {
            libc::close(sctp);
        }
        let v6 = libc::socket(libc::AF_INET6, libc::SOCK_STREAM, 0);
        out.insert("inet6_socket_ok".into(), json!(v6 >= 0));
        if v6 >= 0 {
            libc::close(v6);
        }
        // 4. 32-bit ABI socket(AF_INET, SOCK_STREAM, 0) through int 0x80.
        #[cfg(target_arch = "x86_64")]
        {
            let ret: i64;
            // socketcall (102) is 32-bit nr 102; call SOCKOP_SOCKET (1) with args ptr.
            let args: [u32; 3] = [2, 1, 0];
            core::arch::asm!(
                "push rbx",
                "mov ebx, 1",
                "int 0x80",
                "pop rbx",
                inout("rax") 102i64 => ret,
                in("rcx") args.as_ptr() as u64,
                options(nostack)
            );
            out.insert("abi32_socket_ok".into(), json!(ret >= 0));
        }
    }
    out.insert("ok".into(), json!(true));
    Value::Object(out)
}

#[cfg(not(target_os = "linux"))]
fn cmd_linux_bypass(_tcp: &str, _udp: &str) -> Value {
    json!({ "ok": true })
}

fn out_path() -> String {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| {
            std::env::var("TMPDIR")
                .map(|d| format!("{d}/probe-result.json"))
                .unwrap_or_else(|_| "probe-result.json".into())
        })
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--out") {
        args.drain(i..(i + 2).min(args.len()));
    }
    let cmd = args.first().cloned().unwrap_or_default();
    let a = |i: usize| args.get(i).cloned().unwrap_or_default();
    let v = match cmd.as_str() {
        "connect" => cmd_connect(&a(1)),
        "udp" => cmd_udp(&a(1)),
        "resolve" => cmd_resolve(&a(1)),
        "listen-any" => cmd_listen_any(&a(1)),
        "serve" => cmd_serve(&a(1)),
        "read" => cmd_read(&a(1)),
        "write" => cmd_write(&a(1)),
        "overwrite" => cmd_overwrite(&a(1)),
        "swap-with-symlink" => cmd_swap_with_symlink(&a(1), &a(2), &a(3)),
        "exec" => cmd_exec(&a(1), &args[2.min(args.len())..]),
        "env" => cmd_env(),
        "fds" => cmd_fds(),
        "extra" => cmd_extra(),
        "ptrace" => cmd_ptrace(),
        "linux-bypass" => cmd_linux_bypass(&a(1), &a(2)),
        other => fail(format!("unknown command {other}")),
    };
    let _ = std::fs::write(out_path(), v.to_string());
}
