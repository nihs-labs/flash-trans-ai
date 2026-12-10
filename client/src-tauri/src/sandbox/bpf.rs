//! The seccomp-bpf program of the Linux backend (SPEC-027 §6.3).
//!
//! Built by hand so it is exact and testable on every OS (a tiny BPF
//! interpreter in the tests checks the decisions). Default action: allow.
//! Everything that can open an outgoing connection returns `EPERM` (not kill)
//! so the failure is visible:
//! - `socket`: only `AF_INET` + `SOCK_STREAM` + protocol 0 / TCP (no IPv6, UDP, raw, SCTP,
//!   `AF_UNIX`, `AF_NETLINK`, `AF_PACKET`);
//! - `connect`, `sendmsg`, `sendmmsg`, `io_uring_*`, `ptrace`,
//!   `process_vm_readv/writev`: always;
//! - `sendto`: only without an address and without `MSG_FASTOPEN`;
//! - any ABI other than the native one (32-bit `int 0x80`, x32).
//!
//! `bind` / `listen` / `accept` stay allowed (the server listens on loopback).
//! seccomp cannot read the `sockaddr`, so binding to a non-loopback address is
//! not stopped here (reported in SPEC-027 notes, AC-027-07).

/// One classic BPF instruction (`struct sock_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct SockFilter {
    pub code: u16,
    pub jt: u8,
    pub jf: u8,
    pub k: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

/// The architecture this binary was built for, if supported.
pub fn native_arch() -> Option<Arch> {
    if cfg!(target_arch = "x86_64") {
        Some(Arch::X86_64)
    } else if cfg!(target_arch = "aarch64") {
        Some(Arch::Aarch64)
    } else {
        None
    }
}

pub const RET_ALLOW: u32 = 0x7fff_0000;
pub const RET_EPERM: u32 = 0x0005_0000 | 1;
const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;
const AUDIT_ARCH_AARCH64: u32 = 0xC000_00B7;
const MSG_FASTOPEN: u32 = 0x2000_0000;
const AF_INET: u32 = 2;
const IPPROTO_TCP: u32 = 6;
const SOCK_STREAM: u32 = 1;
const SOCK_TYPE_MASK: u32 = 0xf;

const LD_W_ABS: u16 = 0x20;
const ALU_AND_K: u16 = 0x54;
const JEQ_K: u16 = 0x15;
const JGE_K: u16 = 0x35;
const JSET_K: u16 = 0x45;
const RET_K: u16 = 0x06;

const OFF_NR: u32 = 0;
const OFF_ARCH: u32 = 4;
const fn off_arg_lo(n: u32) -> u32 {
    16 + 8 * n
}
const fn off_arg_hi(n: u32) -> u32 {
    16 + 8 * n + 4
}

struct Nr {
    socket: u32,
    connect: u32,
    sendto: u32,
    sendmsg: u32,
    sendmmsg: u32,
    ptrace: u32,
    process_vm_readv: u32,
    process_vm_writev: u32,
}

const IO_URING: [u32; 3] = [425, 426, 427];

fn numbers(arch: Arch) -> Nr {
    match arch {
        Arch::X86_64 => Nr {
            socket: 41,
            connect: 42,
            sendto: 44,
            sendmsg: 46,
            sendmmsg: 307,
            ptrace: 101,
            process_vm_readv: 310,
            process_vm_writev: 311,
        },
        Arch::Aarch64 => Nr {
            socket: 198,
            connect: 203,
            sendto: 206,
            sendmsg: 211,
            sendmmsg: 269,
            ptrace: 117,
            process_vm_readv: 270,
            process_vm_writev: 271,
        },
    }
}

/// Where a conditional jump goes.
#[derive(Clone, Copy)]
enum To {
    Next,
    Allow,
    Deny,
    /// Instruction index inside the special blocks (resolved by label).
    Label(usize),
}

struct Asm {
    ins: Vec<SockFilter>,
    /// `(instruction index, true = jt / false = jf, target)`
    fix: Vec<(usize, bool, To)>,
    labels: Vec<Option<usize>>,
}

impl Asm {
    fn new() -> Self {
        Self {
            ins: Vec::new(),
            fix: Vec::new(),
            labels: Vec::new(),
        }
    }

    fn label(&mut self) -> usize {
        self.labels.push(None);
        self.labels.len() - 1
    }

    fn place(&mut self, l: usize) {
        self.labels[l] = Some(self.ins.len());
    }

    fn ld(&mut self, off: u32) {
        self.ins.push(SockFilter {
            code: LD_W_ABS,
            jt: 0,
            jf: 0,
            k: off,
        });
    }

    fn and(&mut self, k: u32) {
        self.ins.push(SockFilter {
            code: ALU_AND_K,
            jt: 0,
            jf: 0,
            k,
        });
    }

    fn jump(&mut self, code: u16, k: u32, t: To, f: To) {
        let i = self.ins.len();
        self.ins.push(SockFilter {
            code,
            jt: 0,
            jf: 0,
            k,
        });
        self.fix.push((i, true, t));
        self.fix.push((i, false, f));
    }

    /// Jump target that allows: placed inline as its own `ret`.
    fn ret_allow(&mut self) {
        self.ret(RET_ALLOW);
    }

    fn ret(&mut self, k: u32) -> usize {
        self.ins.push(SockFilter {
            code: RET_K,
            jt: 0,
            jf: 0,
            k,
        });
        self.ins.len() - 1
    }

    fn finish(mut self) -> Vec<SockFilter> {
        let allow = self.ret(RET_ALLOW);
        let deny = self.ret(RET_EPERM);
        for (i, is_t, to) in std::mem::take(&mut self.fix) {
            let target = match to {
                To::Next => i + 1,
                To::Allow => allow,
                To::Deny => deny,
                To::Label(l) => self.labels[l].expect("label placed"),
            };
            let delta = target - (i + 1);
            let delta = u8::try_from(delta).expect("jump fits in 8 bits");
            if is_t {
                self.ins[i].jt = delta;
            } else {
                self.ins[i].jf = delta;
            }
        }
        self.ins
    }
}

/// The filter for `arch`.
pub fn build(arch: Arch) -> Vec<SockFilter> {
    let n = numbers(arch);
    let mut a = Asm::new();
    // Only the native ABI.
    a.ld(OFF_ARCH);
    a.jump(
        JEQ_K,
        match arch {
            Arch::X86_64 => AUDIT_ARCH_X86_64,
            Arch::Aarch64 => AUDIT_ARCH_AARCH64,
        },
        To::Next,
        To::Deny,
    );
    a.ld(OFF_NR);
    if arch == Arch::X86_64 {
        // x32 ABI: syscall numbers with bit 30 set.
        a.jump(JGE_K, 0x4000_0000, To::Deny, To::Next);
    }
    for nr in [
        n.connect,
        n.sendmsg,
        n.sendmmsg,
        n.ptrace,
        n.process_vm_readv,
        n.process_vm_writev,
        IO_URING[0],
        IO_URING[1],
        IO_URING[2],
    ] {
        a.jump(JEQ_K, nr, To::Deny, To::Next);
    }
    let l_socket = a.label();
    let l_sendto = a.label();
    a.jump(JEQ_K, n.socket, To::Label(l_socket), To::Next);
    a.jump(JEQ_K, n.sendto, To::Label(l_sendto), To::Allow);

    // socket(domain, type, protocol)
    a.place(l_socket);
    // Only IPv4 TCP: the server listens on 127.0.0.1. No AF_INET6 (an IPv6
    // listener could not be confined to loopback either), and the protocol must
    // be 0 or IPPROTO_TCP (SOCK_STREAM + IPPROTO_SCTP can connect through
    // `setsockopt(SCTP_SOCKOPT_CONNECTX)`).
    let l_proto = a.label();
    let l_proto_ok = a.label();
    a.ld(off_arg_lo(0));
    a.jump(JEQ_K, AF_INET, To::Next, To::Deny);
    a.ld(off_arg_lo(1));
    a.and(SOCK_TYPE_MASK);
    a.jump(JEQ_K, SOCK_STREAM, To::Label(l_proto), To::Deny);
    a.place(l_proto);
    a.ld(off_arg_lo(2));
    a.jump(JEQ_K, 0, To::Label(l_proto_ok), To::Next);
    a.jump(JEQ_K, IPPROTO_TCP, To::Label(l_proto_ok), To::Deny);
    a.place(l_proto_ok);
    a.ret_allow();

    // sendto(fd, buf, len, flags, dest_addr, addrlen)
    a.place(l_sendto);
    a.ld(off_arg_lo(4));
    a.jump(JEQ_K, 0, To::Next, To::Deny);
    a.ld(off_arg_hi(4));
    a.jump(JEQ_K, 0, To::Next, To::Deny);
    a.ld(off_arg_lo(3));
    a.jump(JSET_K, MSG_FASTOPEN, To::Deny, To::Allow);
    a.finish()
}

#[cfg(test)]
pub(crate) mod sim {
    //! Minimal classic-BPF interpreter for the seccomp subset used above.
    use super::*;

    pub struct Data {
        pub nr: u32,
        pub arch: u32,
        pub args: [u64; 6],
    }

    pub fn run(prog: &[SockFilter], d: &Data) -> u32 {
        let mut acc: u32 = 0;
        let mut pc = 0usize;
        loop {
            let i = prog[pc];
            pc += 1;
            match i.code {
                LD_W_ABS => {
                    acc = match i.k {
                        0 => d.nr,
                        4 => d.arch,
                        k if (16..64).contains(&k) => {
                            let idx = ((k - 16) / 8) as usize;
                            let hi = (k - 16) % 8 == 4;
                            let v = d.args[idx];
                            if hi { (v >> 32) as u32 } else { v as u32 }
                        }
                        k => panic!("unexpected load offset {k}"),
                    }
                }
                ALU_AND_K => acc &= i.k,
                JEQ_K => pc += if acc == i.k { i.jt } else { i.jf } as usize,
                JGE_K => pc += if acc >= i.k { i.jt } else { i.jf } as usize,
                JSET_K => pc += if acc & i.k != 0 { i.jt } else { i.jf } as usize,
                RET_K => return i.k,
                c => panic!("unexpected opcode {c:#x}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sim::{Data, run};
    use super::*;

    fn decide(arch: Arch, nr: u32, args: [u64; 6]) -> u32 {
        let native = match arch {
            Arch::X86_64 => AUDIT_ARCH_X86_64,
            Arch::Aarch64 => AUDIT_ARCH_AARCH64,
        };
        run(
            &build(arch),
            &Data {
                nr,
                arch: native,
                args,
            },
        )
    }

    fn each_arch(f: impl Fn(Arch)) {
        f(Arch::X86_64);
        f(Arch::Aarch64);
    }

    #[test]
    fn ac_027_05_socket_only_tcp_over_ip() {
        each_arch(|a| {
            let n = numbers(a);
            let sock = |dom: u64, ty: u64| decide(a, n.socket, [dom, ty, 0, 0, 0, 0]);
            assert_eq!(sock(2, 1), RET_ALLOW, "AF_INET stream");
            assert_eq!(
                sock(2, 1 | 0o2000000),
                RET_ALLOW,
                "AF_INET stream + CLOEXEC"
            );
            let sock3 =
                |dom: u64, ty: u64, proto: u64| decide(a, n.socket, [dom, ty, proto, 0, 0, 0]);
            assert_eq!(sock3(2, 1, 6), RET_ALLOW, "IPPROTO_TCP");
            assert_eq!(sock3(2, 1, 132), RET_EPERM, "SOCK_STREAM + IPPROTO_SCTP");
            assert_eq!(sock3(2, 1, 17), RET_EPERM, "SOCK_STREAM + IPPROTO_UDP");
            assert_eq!(sock3(2, 5, 132), RET_EPERM, "SOCK_SEQPACKET + SCTP");
            assert_eq!(sock(10, 1), RET_EPERM, "AF_INET6 stream");
            assert_eq!(
                sock(10, 1 | 0o2000000),
                RET_EPERM,
                "AF_INET6 stream + CLOEXEC"
            );
            assert_eq!(sock(2, 2), RET_EPERM, "UDP");
            assert_eq!(sock(2, 3), RET_EPERM, "raw");
            assert_eq!(sock(1, 1), RET_EPERM, "AF_UNIX");
            assert_eq!(sock(16, 3), RET_EPERM, "AF_NETLINK");
            assert_eq!(sock(17, 3), RET_EPERM, "AF_PACKET");
        });
    }

    #[test]
    fn ac_027_05_connect_sendmsg_io_uring_ptrace_are_refused() {
        each_arch(|a| {
            let n = numbers(a);
            for nr in [
                n.connect,
                n.sendmsg,
                n.sendmmsg,
                n.ptrace,
                n.process_vm_readv,
                n.process_vm_writev,
                425,
                426,
                427,
            ] {
                assert_eq!(decide(a, nr, [0; 6]), RET_EPERM, "nr {nr}");
            }
        });
    }

    #[test]
    fn ac_027_05_sendto_needs_no_address_and_no_fastopen() {
        each_arch(|a| {
            let n = numbers(a);
            // send() = sendto with NULL address
            assert_eq!(decide(a, n.sendto, [3, 1, 10, 0, 0, 0]), RET_ALLOW);
            assert_eq!(
                decide(a, n.sendto, [3, 1, 10, 0, 0x7fff_0000_1000, 16]),
                RET_EPERM
            );
            assert_eq!(decide(a, n.sendto, [3, 1, 10, 0, 0x1000, 16]), RET_EPERM);
            assert_eq!(
                decide(a, n.sendto, [3, 1, 10, 0x2000_0000, 0, 0]),
                RET_EPERM,
                "MSG_FASTOPEN"
            );
        });
    }

    #[test]
    fn ac_027_05_other_abi_is_refused_not_killed() {
        let prog = build(Arch::X86_64);
        // 32-bit (AUDIT_ARCH_I386) socketcall
        let r = run(
            &prog,
            &Data {
                nr: 102,
                arch: 0x4000_0003,
                args: [0; 6],
            },
        );
        assert_eq!(r, RET_EPERM);
        // x32 ABI
        let r = run(
            &prog,
            &Data {
                nr: 0x4000_0000 | 41,
                arch: AUDIT_ARCH_X86_64,
                args: [2, 1, 0, 0, 0, 0],
            },
        );
        assert_eq!(r, RET_EPERM);
    }

    #[test]
    fn ac_027_06_what_a_server_needs_stays_allowed() {
        each_arch(|a| {
            // read, write, mmap, futex, bind, listen, accept4, clone… are not named.
            for nr in [0u32, 1, 9, 202, 49, 50, 288, 56, 435] {
                // bind/listen numbers differ per arch; none of these is one of the blocked numbers.
                let blocked = {
                    let n = numbers(a);
                    [
                        n.socket,
                        n.connect,
                        n.sendto,
                        n.sendmsg,
                        n.sendmmsg,
                        n.ptrace,
                        n.process_vm_readv,
                        n.process_vm_writev,
                        425,
                        426,
                        427,
                    ]
                    .contains(&nr)
                };
                if !blocked {
                    assert_eq!(decide(a, nr, [0; 6]), RET_ALLOW, "nr {nr}");
                }
            }
        });
    }

    #[test]
    fn program_is_small_and_ends_with_the_two_returns() {
        let p = build(Arch::X86_64);
        assert!(p.len() < 80, "{}", p.len());
        assert_eq!(p[p.len() - 2].k, RET_ALLOW);
        assert_eq!(p[p.len() - 1].k, RET_EPERM);
    }
}
