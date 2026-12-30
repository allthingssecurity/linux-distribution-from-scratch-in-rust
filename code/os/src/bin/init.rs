//! init: process 1, the first program the kernel starts, and the one that
//! must never end. It mounts the file systems the kernel fills itself,
//! names the machine, starts the programs listed in /etc/start, collects
//! every process that ends, and powers the machine off (SIGTERM) or starts
//! it again (SIGINT) when a signal asks it to.
use ghar::sys::*;
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

/// Print one line of init's log: `init: WORD details`.
fn log(text: &str) {
    println!("init: {text}");
}

/// Mount the file systems that the kernel fills itself: /proc (processes),
/// /sys (devices), /dev (device files), /dev/pts (terminals), /run (scratch).
fn mount_all() {
    let mounts = [
        ("proc", "/proc"),
        ("sysfs", "/sys"),
        ("devtmpfs", "/dev"),
        ("devpts", "/dev/pts"),
        ("tmpfs", "/run"),
    ];
    let mut done = Vec::new();
    for (kind, dir) in mounts {
        let _ = fs::create_dir_all(dir);
        match mount(kind, dir, kind, 0) {
            Ok(()) => done.push(format!("{kind} {dir}")),
            // The kernel mounts devtmpfs on /dev itself when the root is a disk.
            Err(e) if e.raw_os_error() == Some(EBUSY) => done.push(format!("{kind} {dir} (already)")),
            Err(e) => log(&format!("FAILED to mount {kind} on {dir}: {}", error_text(&e))),
        }
    }
    log(&format!("MOUNT {}", done.join(", ")));
}

/// Give the machine its name, read from /etc/hostname.
fn set_hostname() {
    let name = fs::read_to_string("/etc/hostname").unwrap_or_default();
    let name = name.trim();
    match sethostname(name) {
        Ok(()) => log(&format!("HOSTNAME {name}")),
        Err(e) => log(&format!("FAILED to set the host name: {}", error_text(&e))),
    }
}

/// The console's own terminal device, such as /dev/ttyAMA0. Opening
/// /dev/console never makes it a controlling terminal, so open the device
/// behind it.
fn console_device() -> String {
    let active = fs::read_to_string("/sys/class/tty/console/active").unwrap_or_default();
    let name = active.split_whitespace().last().unwrap_or("console");
    format!("/dev/{name}")
}

/// Runs in the new process just before its program starts (between fork
/// and exec). Every program gets an empty signal mask: init blocks signals
/// for itself, and a child starts with its parent's mask. The program
/// that init keeps running on the console also gets a session of its own,
/// with the console's terminal as its controlling terminal.
fn prepare_child(on_console: bool, console: &str) -> std::io::Result<()> {
    unblock_all_signals();
    if on_console {
        setsid()?;
        let terminal = fs::OpenOptions::new().read(true).write(true).open(console)?;
        take_terminal(&terminal)?;
        for fd in 0..3 {
            dup2(&terminal, fd)?;
        }
    }
    Ok(())
}

/// How init runs one line of /etc/start.
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// Start it, and wait until it ends before going on to the next line.
    Wait,
    /// Start it and go on at once (the line ends with `&`).
    Background,
    /// Start it, and start it again whenever it ends (`respawn` in front).
    Respawn,
}

/// One line of /etc/start: the program with its words, and how to run it.
#[derive(Clone)]
struct Line {
    words: Vec<String>,
    how: How,
}

/// Read /etc/start: one program per line, started in order. `#` starts a
/// comment; `&` at the end means "do not wait for it"; `respawn` in front
/// means "start it again whenever it ends".
fn read_start_list() -> Vec<Line> {
    let text = fs::read_to_string("/etc/start").unwrap_or_default();
    let mut list = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words: Vec<String> = line.split_whitespace().map(String::from).collect();
        let mut how = How::Wait;
        if words.last().is_some_and(|word| word == "&") {
            words.pop();
            how = How::Background;
        }
        if words.first().is_some_and(|word| word == "respawn") {
            words.remove(0);
            how = How::Respawn;
        }
        if !words.is_empty() {
            list.push(Line { words, how });
        }
    }
    list
}

/// What init keeps track of: the start list, how far it has got, and the
/// programs it started that are still running.
struct Init {
    list: Vec<Line>,
    next: usize,
    waiting_for: Option<i32>,
    running: Vec<(i32, Line)>,
    restarts: Vec<Instant>,
    console: String,
}

impl Init {
    /// Start the program of one line. Gives its pid, or None if it could not start.
    fn start(&self, line: &Line) -> Option<i32> {
        let mut command = Command::new(&line.words[0]);
        command.args(&line.words[1..]).env_clear().env("PATH", "/bin:/sbin:/usr/bin").env("HOME", "/root");
        let on_console = line.how == How::Respawn;
        let console = self.console.clone();
        unsafe {
            command.pre_exec(move || prepare_child(on_console, &console));
        }
        // Said before the program starts: it may print before init could.
        log(&format!("START {}", line.words.join(" ")));
        match command.spawn() {
            Ok(child) => Some(child.id() as i32),
            Err(e) => {
                log(&format!("FAILED to start {}: {}", line.words[0], error_text(&e)));
                None
            }
        }
    }

    /// Start the lines of the list in order, until one that init must wait for.
    fn start_more(&mut self) {
        while self.waiting_for.is_none() && self.next < self.list.len() {
            let line = self.list[self.next].clone();
            self.next += 1;
            if let Some(pid) = self.start(&line) {
                if line.how == How::Wait {
                    self.waiting_for = Some(pid);
                }
                self.running.push((pid, line));
            }
        }
    }

    /// Collect (reap) every child that has ended, so that it leaves the
    /// process list, and say how it ended. Then go on with the list.
    fn collect(&mut self) {
        // waitpid fails (ECHILD) when init has no children at all.
        while let Ok((pid, status)) = waitpid(-1, WNOHANG) {
            if pid == 0 {
                break; // there are children, but none has ended
            }
            let how = describe_status(status);
            match self.running.iter().position(|(p, _)| *p == pid) {
                Some(i) => {
                    let (_, line) = self.running.remove(i);
                    log(&format!("ENDED {} (pid {pid}), {how}", line.words[0]));
                    if line.how == How::Respawn {
                        self.respawn(line);
                    }
                }
                None => log(&format!("ENDED pid {pid}, {how} (init did not start it)")),
            }
            if self.waiting_for == Some(pid) {
                self.waiting_for = None;
            }
        }
        self.start_more();
    }

    /// Start a respawn line again. If it keeps ending at once (5 times in
    /// 10 seconds), wait first, so a broken program cannot keep the
    /// machine busy starting it.
    fn respawn(&mut self, line: Line) {
        self.restarts.retain(|time| time.elapsed() < Duration::from_secs(10));
        if self.restarts.len() >= 5 {
            log(&format!("WAIT {} keeps ending; starting it again in 10 s", line.words[0]));
            std::thread::sleep(Duration::from_secs(10));
            self.restarts.clear();
        }
        self.restarts.push(Instant::now());
        if let Some(pid) = self.start(&line) {
            self.running.push((pid, line));
        }
    }
}

/// Collect children as they end, for up to `limit`. True if none is left.
fn wait_for_everyone(limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        match waitpid(-1, WNOHANG) {
            Err(_) => return true, // ECHILD: no children left
            Ok((0, _)) => std::thread::sleep(Duration::from_millis(10)),
            Ok(_) => {} // one more collected
        }
    }
    false
}

/// End every other process, write everything out to disk, then power off
/// (RB_POWER_OFF) or start again (RB_AUTOBOOT), as `sender` asked.
fn shutdown(how: i32, sender: i32) -> ! {
    let word = if how == RB_POWER_OFF { "POWEROFF" } else { "REBOOT" };
    log(&format!("{word} asked by pid {sender}"));
    log("STOP sending SIGTERM to every process");
    let _ = kill(-1, SIGTERM);
    if !wait_for_everyone(Duration::from_secs(2)) {
        log("STOP some did not end within 2 s: sending SIGKILL to every process");
        let _ = kill(-1, SIGKILL);
        while waitpid(-1, 0).is_ok() {} // collect them all
    }
    sync();
    match mount("", "/", "", MS_REMOUNT | MS_RDONLY) {
        Ok(()) => log("SYNC done, / is now read-only"),
        Err(_) => log("SYNC done"),
    }
    let error = reboot(how);
    log(&format!("FAILED to {word}: {}", error_text(&error)));
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// Start here: mount, name the machine, start the list, then wait for
/// signals and handle each one, for ever.
pub fn main() {
    if std::process::id() != 1 {
        eprintln!("init: I must be process 1");
        std::process::exit(1);
    }
    mount_all();
    set_hostname();
    // The signals init answers wait (blocked) until init asks for them.
    let signals = [SIGCHLD, SIGTERM, SIGINT];
    block_signals(&signals);
    let mut init = Init {
        list: read_start_list(),
        next: 0,
        waiting_for: None,
        running: Vec::new(),
        restarts: Vec::new(),
        console: console_device(),
    };
    log(&format!("CONSOLE {}", init.console));
    init.start_more();
    loop {
        let (signal, sender) = wait_signal(&signals);
        match signal {
            SIGCHLD => init.collect(),
            SIGTERM => shutdown(RB_POWER_OFF, sender),
            SIGINT => shutdown(RB_AUTOBOOT, sender),
            _ => {}
        }
    }
}
