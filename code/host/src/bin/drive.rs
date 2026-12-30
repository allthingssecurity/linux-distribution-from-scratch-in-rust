//! drive: start QEMU (or any program), show everything it prints, and type
//! into its console from a script, as you would at the keyboard.
//!   drive [-m MONITOR.sock] SCRIPT -- qemu-system-aarch64 ...
//! Script lines:
//!   $ COMMAND      type COMMAND and Enter, then wait for the shell's next
//!                  prompt (a line ending in "# " or "$ "), or for QEMU to end
//!   expect TEXT    wait until TEXT appears
//!   send TEXT      type TEXT; \n is Enter, \x03 is Ctrl-C, \x1a is Ctrl-Z
//!   sleep MS       wait MS milliseconds
//!   monitor CMD    give CMD to QEMU's monitor (its control console), through
//!                  the socket given with -m; shown as "(qemu) CMD"
//!   end            wait for QEMU to end by itself (after a power off)
//!   stop           stop QEMU now
//!   # ...          a comment
//! A wait gives up after 30 seconds. At the end of the script, drive waits
//! for QEMU to end, as `end` does.
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{ChildStdin, Command, Stdio, exit};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

/// Text from the script as bytes to type: \n, \r, \xHH and \\ are understood.
fn unescape(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b'\\' => out.push(b'\\'),
                b'x' if i + 3 < bytes.len() => {
                    out.push(u8::from_str_radix(&text[i + 2..i + 4], 16).unwrap_or(b'?'));
                    i += 2;
                }
                other => out.extend_from_slice(&[b'\\', other]),
            }
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// Everything the program has printed so far, and whether it has ended.
struct Screen {
    text: Vec<u8>,
    ended: bool,
}

/// Copy what the program prints to our own output (without the \r of
/// each line end) and keep it on the screen for the waits below.
fn copy_output(mut from: impl Read + Send + 'static, screen: Arc<Mutex<Screen>>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            let n = match from.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let shown: Vec<u8> = buffer[..n].iter().copied().filter(|&b| b != b'\r').collect();
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(&shown);
            let _ = out.flush();
            screen.lock().unwrap().text.extend_from_slice(&shown);
        }
        screen.lock().unwrap().ended = true;
    })
}

/// Wait until `done` says yes about the screen. False after 30 seconds.
fn wait_until(screen: &Arc<Mutex<Screen>>, done: impl Fn(&Screen) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < WAIT {
        if done(&screen.lock().unwrap()) {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

/// True if, after byte `from`, a line has ended and the last line is a
/// shell prompt: it ends with "# " or "$ ".
fn prompt_after(screen: &Screen, from: usize) -> bool {
    let new = &screen.text[from.min(screen.text.len())..];
    let Some(last_newline) = new.iter().rposition(|&b| b == b'\n') else { return false };
    let last_line = &new[last_newline + 1..];
    last_line.ends_with(b"# ") || last_line.ends_with(b"$ ")
}

/// What drive keeps while it plays a script: the program's keyboard (its
/// input), its screen, how far `expect` has read, and QEMU's monitor.
struct Driver {
    keyboard: ChildStdin,
    screen: Arc<Mutex<Screen>>,
    seen: usize,
    monitor_path: String,
    monitor: Option<UnixStream>,
}

impl Driver {
    /// `$ COMMAND`: type it and Enter, and wait for the next prompt.
    fn command(&mut self, text: &str) {
        let from = self.screen.lock().unwrap().text.len();
        let _ = self.keyboard.write_all(format!("{text}\n").as_bytes());
        if !wait_until(&self.screen, |s| s.ended || prompt_after(s, from)) {
            fail(&format!("no prompt came back after {text:?}"));
        }
        self.seen = self.screen.lock().unwrap().text.len();
    }

    /// `expect TEXT`: wait until TEXT appears after what was seen before.
    fn expect(&mut self, text: &str) {
        let want = unescape(text);
        let seen = self.seen;
        let found = |s: &Screen| s.text[seen..].windows(want.len()).position(|w| w == want.as_slice());
        if !wait_until(&self.screen, |s| found(s).is_some()) {
            fail(&format!("did not see {text:?}"));
        }
        self.seen += found(&self.screen.lock().unwrap()).unwrap() + want.len();
    }

    /// `monitor CMD`: give CMD to QEMU's monitor, and read away its answer.
    fn monitor(&mut self, command: &str) {
        if self.monitor.is_none() {
            let path = &self.monitor_path;
            let socket = UnixStream::connect(path).unwrap_or_else(|e| fail(&format!("monitor {path}: {e}")));
            socket.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
            self.monitor = Some(socket);
        }
        // Our line goes on a line of its own, between what the machine prints.
        {
            let mut screen = self.screen.lock().unwrap();
            let new_line = if screen.text.ends_with(b"\n") { "" } else { "\n" };
            let line = format!("{new_line}(qemu) {command}\n");
            print!("{line}");
            let _ = std::io::stdout().flush();
            screen.text.extend_from_slice(line.as_bytes());
        }
        let socket = self.monitor.as_mut().unwrap();
        socket.write_all(format!("{command}\n").as_bytes()).unwrap();
        let mut answer = [0u8; 4096];
        while matches!(socket.read(&mut answer), Ok(n) if n > 0) {}
    }
}

/// Wait for the program to end by itself, or say that it did not.
fn wait_for_end(screen: &Arc<Mutex<Screen>>) {
    if !wait_until(screen, |s| s.ended) {
        fail("QEMU did not stop by itself within 30 s");
    }
}

/// The process number of QEMU, once it runs: fail stops it too.
static CHILD: AtomicU32 = AtomicU32::new(0);

/// Print an error and stop, and stop QEMU if it runs. (Left running, it
/// would keep the monitor socket, and the next demo's commands would go to
/// the wrong machine. That happened.)
fn fail(text: &str) -> ! {
    println!("\ndrive: {text}");
    let pid = CHILD.load(Ordering::Relaxed);
    if pid != 0 {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
    exit(1);
}

/// Read drive's arguments: the monitor's socket (after -m), the script,
/// and the command that starts the program to drive.
fn read_args() -> (String, String, Vec<String>) {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut monitor_path = String::new();
    if args.first().is_some_and(|a| a == "-m") && args.len() > 1 {
        monitor_path = args[1].clone();
        args.drain(..2);
    }
    if args.len() < 3 || args[1] != "--" {
        fail("usage: drive [-m MONITOR.sock] SCRIPT -- COMMAND ARGS...");
    }
    let script = std::fs::read_to_string(&args[0]).unwrap_or_else(|e| fail(&format!("{}: {e}", args[0])));
    (monitor_path, script, args[2..].to_vec())
}

/// Play the script's lines one by one. Gives false if it said `stop`.
fn play(driver: &mut Driver, script: &str) -> bool {
    for line in script.lines().map(str::trim_start).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "$" => driver.command(rest),
            "send" => {
                let _ = driver.keyboard.write_all(&unescape(rest));
            }
            "expect" => driver.expect(rest),
            "sleep" => thread::sleep(Duration::from_millis(rest.parse().unwrap_or(0))),
            "monitor" => driver.monitor(rest),
            "end" => wait_for_end(&driver.screen),
            "stop" => return false,
            _ => fail(&format!("a script line drive does not know: {line}")),
        }
    }
    true
}

/// Start here: start the program, play the script on it, wait for its end.
fn main() {
    let (monitor_path, script, command) = read_args();
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| fail(&format!("{}: {e}", command[0])));
    CHILD.store(child.id(), Ordering::Relaxed);
    let screen = Arc::new(Mutex::new(Screen { text: Vec::new(), ended: false }));
    let copier = copy_output(child.stdout.take().unwrap(), screen.clone());
    let keyboard = child.stdin.take().unwrap();
    let mut driver = Driver { keyboard, screen: screen.clone(), seen: 0, monitor_path, monitor: None };
    if !play(&mut driver, &script) {
        let _ = child.kill();
    }
    wait_for_end(&screen); // after stop, at once: the program has ended
    let _ = child.wait();
    let _ = copier.join();
}
