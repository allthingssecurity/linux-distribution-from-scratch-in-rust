//! sys.rs: the C library functions our programs need that Rust's standard
//! library does not offer. They are part of musl, the C library that is
//! already inside every one of our programs, so declaring them is enough.
//! Each one gets a small wrapper here that turns its -1 into a Rust error,
//! so that `unsafe` stays in this file. The numbers are Linux's; they are
//! the same on arm64 and x86-64.
use std::ffi::{CString, c_char, c_int, c_ulong, c_void};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;

/// The C functions, declared the way musl declares them.
mod c {
    use super::*;
    unsafe extern "C" {
        pub fn mount(
            src: *const c_char,
            dir: *const c_char,
            kind: *const c_char,
            flags: c_ulong,
            data: *const c_void,
        ) -> c_int;
        pub fn sethostname(name: *const c_char, len: usize) -> c_int;
        pub fn sync();
        pub fn reboot(how: c_int) -> c_int;
        pub fn kill(pid: c_int, signal: c_int) -> c_int;
        pub fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
        pub fn sigemptyset(set: *mut SigSet) -> c_int;
        pub fn sigaddset(set: *mut SigSet, signal: c_int) -> c_int;
        pub fn sigprocmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;
        pub fn sigwaitinfo(set: *const SigSet, info: *mut SigInfo) -> c_int;
        pub fn umount(dir: *const c_char) -> c_int;
        pub fn signal(signal: c_int, action: usize) -> usize;
        pub fn setsid() -> c_int;
        pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        pub fn tcsetpgrp(fd: c_int, group: c_int) -> c_int;
        pub fn dup2(from: c_int, to: c_int) -> c_int;
        pub fn socket(family: c_int, kind: c_int, protocol: c_int) -> c_int;
        pub fn bind(fd: c_int, address: *const c_void, length: u32) -> c_int;
        pub fn setsockopt(fd: c_int, level: c_int, name: c_int, value: *const c_void, length: u32) -> c_int;
        pub fn setgroups(count: usize, groups: *const u32) -> c_int;
        pub fn setgid(gid: u32) -> c_int;
        pub fn setuid(uid: u32) -> c_int;
        pub fn tcgetattr(fd: c_int, settings: *mut Termios) -> c_int;
        pub fn tcsetattr(fd: c_int, when: c_int, settings: *const Termios) -> c_int;
    }
}

/// Turn a C function's answer into a Rust one: -1 means it failed, and
/// the reason (errno) goes into an io::Error.
fn check(answer: c_int) -> io::Result<c_int> {
    if answer == -1 { Err(io::Error::last_os_error()) } else { Ok(answer) }
}

/// A Rust string as a C string: the same bytes and a zero byte at the end.
fn cstr(text: &str) -> CString {
    CString::new(text).expect("no zero byte inside")
}

/// An error in words, with its C name and number, such as
/// "No such file or directory (ENOENT, 2)".
pub fn error_text(error: &io::Error) -> String {
    let Some(number) = error.raw_os_error() else { return error.to_string() };
    let words = io::Error::from_raw_os_error(number).to_string();
    let words = words.split(" (os error").next().unwrap_or("");
    format!("{words} ({}, {number})", errno_name(number))
}

/// The C name of an error number.
fn errno_name(number: i32) -> &'static str {
    match number {
        1 => "EPERM",
        2 => "ENOENT",
        3 => "ESRCH",
        4 => "EINTR",
        5 => "EIO",
        10 => "ECHILD",
        11 => "EAGAIN",
        13 => "EACCES",
        16 => "EBUSY",
        17 => "EEXIST",
        19 => "ENODEV",
        20 => "ENOTDIR",
        21 => "EISDIR",
        22 => "EINVAL",
        25 => "ENOTTY",
        28 => "ENOSPC",
        30 => "EROFS",
        38 => "ENOSYS",
        39 => "ENOTEMPTY",
        98 => "EADDRINUSE",
        101 => "ENETUNREACH",
        110 => "ETIMEDOUT",
        111 => "ECONNREFUSED",
        113 => "EHOSTUNREACH",
        117 => "EUCLEAN",
        _ => "E?",
    }
}

// ---- Mounting, the machine's name, powering off ----

/// mount(2) flags: change an existing mount; make it read-only.
pub const MS_RDONLY: c_ulong = 1;
pub const MS_REMOUNT: c_ulong = 32;
/// The "already mounted" error.
pub const EBUSY: i32 = 16;

/// Mount a file system of the type `kind`, from `source`, on the folder `dir`.
pub fn mount(source: &str, dir: &str, kind: &str, flags: c_ulong) -> io::Result<()> {
    let (source, dir, kind) = (cstr(source), cstr(dir), cstr(kind));
    let answer = unsafe { c::mount(source.as_ptr(), dir.as_ptr(), kind.as_ptr(), flags, std::ptr::null()) };
    check(answer).map(|_| ())
}

/// Take away the file system mounted on `dir`.
pub fn umount(dir: &str) -> io::Result<()> {
    let dir = cstr(dir);
    check(unsafe { c::umount(dir.as_ptr()) }).map(|_| ())
}

/// Give the machine a name (the kernel keeps it; /proc/sys/kernel/hostname shows it).
pub fn sethostname(name: &str) -> io::Result<()> {
    check(unsafe { c::sethostname(name.as_ptr().cast(), name.len()) }).map(|_| ())
}

/// Ask the kernel to write every changed file out to its disk.
pub fn sync() {
    unsafe { c::sync() }
}

/// reboot(2) requests: power off, or start again.
pub const RB_POWER_OFF: c_int = 0x4321_fedc;
pub const RB_AUTOBOOT: c_int = 0x0123_4567;

/// Power the machine off or start it again. Returns only if that failed.
pub fn reboot(how: c_int) -> io::Error {
    unsafe { c::reboot(how) };
    io::Error::last_os_error()
}

// ---- Processes and signals ----

pub const SIGHUP: c_int = 1;
pub const SIGINT: c_int = 2;
pub const SIGQUIT: c_int = 3;
pub const SIGKILL: c_int = 9;
pub const SIGTERM: c_int = 15;
pub const SIGCHLD: c_int = 17;
pub const SIGCONT: c_int = 18;
pub const SIGTSTP: c_int = 20;
pub const SIGTTIN: c_int = 21;
pub const SIGTTOU: c_int = 22;

/// The name of a signal number.
pub fn signal_name(signal: c_int) -> &'static str {
    match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        9 => "SIGKILL",
        10 => "SIGUSR1",
        12 => "SIGUSR2",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        17 => "SIGCHLD",
        18 => "SIGCONT",
        19 => "SIGSTOP",
        20 => "SIGTSTP",
        21 => "SIGTTIN",
        22 => "SIGTTOU",
        _ => "SIG?",
    }
}

/// Send `signal` to the process `pid` (-1: to every process we may signal).
pub fn kill(pid: i32, signal: c_int) -> io::Result<()> {
    check(unsafe { c::kill(pid, signal) }).map(|_| ())
}

/// waitpid(2) options: do not wait if nobody has ended yet.
pub const WNOHANG: c_int = 1;
/// Also come back when a child is stopped (Ctrl-Z), not only when it ends.
pub const WUNTRACED: c_int = 2;

/// Collect a child that has ended: `pid` -1 means any child. Gives the
/// child's pid and its status word; pid 0 means none has ended yet (WNOHANG).
pub fn waitpid(pid: i32, options: c_int) -> io::Result<(i32, i32)> {
    let mut status = 0;
    let pid = check(unsafe { c::waitpid(pid, &mut status, options) })?;
    Ok((pid, status))
}

/// A status word from waitpid in words: "exit status 0", or "ended by
/// signal 9 (SIGKILL)".
pub fn describe_status(status: i32) -> String {
    let signal = status & 0x7f;
    if status & 0xff == 0x7f {
        let signal = (status >> 8) & 0xff;
        return format!("stopped by signal {signal} ({})", signal_name(signal));
    }
    if signal == 0 {
        format!("exit status {}", (status >> 8) & 0xff)
    } else {
        format!("ended by signal {signal} ({})", signal_name(signal))
    }
}

/// A set of signals: musl's sigset_t, 128 bytes, one bit per signal.
#[repr(C)]
#[allow(dead_code)] // only C reads the bits
pub struct SigSet([u64; 16]);

/// What the kernel tells about a signal that arrived: musl's siginfo_t, 128
/// bytes. We read the number and, for a signal sent by kill, the sender.
#[repr(C)]
#[allow(dead_code)] // the fields we do not read must still be there
pub struct SigInfo {
    signal: c_int,
    errno: c_int,
    code: c_int,
    pad: c_int,
    sender: c_int,
    sender_uid: u32,
    rest: [u64; 13],
}

/// The set holding these signals.
fn signal_set(signals: &[c_int]) -> SigSet {
    let mut set = SigSet([0; 16]);
    unsafe { c::sigemptyset(&mut set) };
    for &signal in signals {
        unsafe { c::sigaddset(&mut set, signal) };
    }
    set
}

/// Block these signals: from now on they wait (stay pending) until we ask
/// for them with wait_signal.
pub fn block_signals(signals: &[c_int]) {
    const SIG_BLOCK: c_int = 0;
    unsafe { c::sigprocmask(SIG_BLOCK, &signal_set(signals), std::ptr::null_mut()) };
}

/// Wait until one of these (blocked) signals arrives. Gives its number and
/// the pid of the process that sent it (0 if the kernel sent it).
pub fn wait_signal(signals: &[c_int]) -> (c_int, i32) {
    let set = signal_set(signals);
    let mut info: SigInfo = unsafe { std::mem::zeroed() };
    loop {
        let signal = unsafe { c::sigwaitinfo(&set, &mut info) };
        if signal > 0 {
            return (signal, info.sender);
        }
    }
}

/// Unblock every signal: the mask a newly started program should have.
pub fn unblock_all_signals() {
    const SIG_SETMASK: c_int = 2;
    unsafe { c::sigprocmask(SIG_SETMASK, &signal_set(&[]), std::ptr::null_mut()) };
}

/// Let the kernel ignore this signal for us (SIG_IGN). This survives exec.
pub fn ignore_signal(signal: c_int) {
    unsafe { c::signal(signal, 1) };
}

/// Give a signal its default action back (SIG_DFL).
pub fn default_signal(signal: c_int) {
    unsafe { c::signal(signal, 0) };
}

// ---- Sessions and the terminal ----

/// Start a new session with this process as its leader. The new session
/// has no controlling terminal until its leader takes one (TIOCSCTTY, or by
/// opening a terminal that is nobody's yet).
pub fn setsid() -> io::Result<()> {
    check(unsafe { c::setsid() }).map(|_| ())
}

/// Make the terminal open on `fd` the controlling terminal of our session.
pub fn take_terminal(fd: &impl AsRawFd) -> io::Result<()> {
    const TIOCSCTTY: c_ulong = 0x540E;
    check(unsafe { c::ioctl(fd.as_raw_fd(), TIOCSCTTY, 0) }).map(|_| ())
}

/// Make the file descriptor `to` (0, 1 or 2, say) a copy of the file `from`.
pub fn dup2(from: &impl AsRawFd, to: c_int) -> io::Result<()> {
    check(unsafe { c::dup2(from.as_raw_fd(), to) }).map(|_| ())
}

/// Make the process group `group` the terminal's foreground group: the one
/// that reads the keyboard and gets Ctrl-C.
pub fn set_foreground(fd: c_int, group: i32) -> io::Result<()> {
    check(unsafe { c::tcsetpgrp(fd, group) }).map(|_| ())
}

// ---- Netlink sockets: messages to and from the kernel ----

pub const AF_NETLINK: c_int = 16;
pub const NETLINK_ROUTE: c_int = 0;
pub const NETLINK_KOBJECT_UEVENT: c_int = 15;

/// struct sockaddr_nl: the address of a netlink socket.
#[repr(C)]
#[allow(dead_code)] // only the kernel reads them
struct NetlinkAddress {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}

/// Open a netlink socket for `protocol`, joined to the message `groups`
/// (a bit mask; 0 for none). It is read and written like a file.
pub fn netlink_socket(protocol: c_int, groups: u32) -> io::Result<File> {
    const SOCK_RAW: c_int = 3;
    const SOCK_CLOEXEC: c_int = 0o2000000;
    let fd = check(unsafe { c::socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, protocol) })?;
    let socket = unsafe { File::from_raw_fd(fd) };
    let address = NetlinkAddress { family: AF_NETLINK as u16, pad: 0, pid: 0, groups };
    let size = std::mem::size_of::<NetlinkAddress>() as u32;
    check(unsafe { c::bind(fd, (&raw const address).cast(), size) })?;
    Ok(socket)
}

/// Make reads on a socket give up after `ms` milliseconds (EAGAIN).
pub fn set_read_timeout(socket: &impl AsRawFd, ms: u64) -> io::Result<()> {
    const SOL_SOCKET: c_int = 1;
    const SO_RCVTIMEO: c_int = 20;
    let time: [i64; 2] = [(ms / 1000) as i64, (ms % 1000 * 1000) as i64]; // seconds, microseconds
    let size = std::mem::size_of_val(&time) as u32;
    let answer =
        unsafe { c::setsockopt(socket.as_raw_fd(), SOL_SOCKET, SO_RCVTIMEO, time.as_ptr().cast(), size) };
    check(answer).map(|_| ())
}

/// Tie a socket to one network interface: it sends and receives through
/// that card only, even when the card has no address and there is no route.
pub fn bind_to_device(socket: &impl AsRawFd, name: &str) -> io::Result<()> {
    const SOL_SOCKET: c_int = 1;
    const SO_BINDTODEVICE: c_int = 25;
    let answer = unsafe {
        c::setsockopt(
            socket.as_raw_fd(),
            SOL_SOCKET,
            SO_BINDTODEVICE,
            name.as_ptr().cast(),
            name.len() as u32,
        )
    };
    check(answer).map(|_| ())
}

// ---- Users ----

/// Become the user `uid` with the group `gid`, for good. The order matters:
/// the groups and the group id can be changed only while we are still root.
pub fn become_user(uid: u32, gid: u32) -> io::Result<()> {
    check(unsafe { c::setgroups(1, &gid) })?;
    check(unsafe { c::setgid(gid) })?;
    check(unsafe { c::setuid(uid) })?;
    Ok(())
}

/// The terminal's settings: musl's struct termios.
#[repr(C)]
#[allow(dead_code)] // the fields we do not read must still be there
#[derive(Clone, Copy)]
pub struct Termios {
    input: u32,
    output: u32,
    control: u32,
    local: u32,
    line: u8,
    chars: [u8; 32],
    input_speed: u32,
    output_speed: u32,
}

/// Turn the terminal's echo (showing each key typed) on or off.
pub fn set_echo(fd: c_int, on: bool) -> io::Result<()> {
    const ECHO: u32 = 0o10;
    const TCSANOW: c_int = 0;
    let mut settings: Termios = unsafe { std::mem::zeroed() };
    check(unsafe { c::tcgetattr(fd, &mut settings) })?;
    if on {
        settings.local |= ECHO;
    } else {
        settings.local &= !ECHO;
    }
    check(unsafe { c::tcsetattr(fd, TCSANOW, &settings) }).map(|_| ())
}
