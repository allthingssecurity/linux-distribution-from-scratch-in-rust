//! stamp: time how long a command takes to print some text, many times.
//!   stamp TEXT COUNT -- COMMAND ARGS...
//! Each time, it starts the command, waits until TEXT appears in what the
//! command prints, notes the milliseconds, and stops the command. At the
//! end it prints every time, sorted, then the median and the slowest.
//! ./run time uses it to time boots: QEMU starting -> the login prompt.
use std::io::Read;
use std::process::{ChildStdout, Command, Stdio, exit};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Start a thread that reads what the command prints, and sends it here
/// in pieces, as it comes.
fn read_in_pieces(mut output: ChildStdout) -> mpsc::Receiver<Vec<u8>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut piece = [0u8; 4096];
        while let Ok(n) = output.read(&mut piece) {
            if n == 0 || send.send(piece[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    receive
}

/// Start the command once; give the milliseconds until TEXT appeared, or
/// None if it did not within 30 seconds.
fn time_once(text: &str, command: &[String]) -> Option<u128> {
    let start = Instant::now();
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| fail(&format!("{}: {e}", command[0])));
    let receive = read_in_pieces(child.stdout.take().unwrap());
    let mut seen = Vec::new();
    let mut found = None;
    while let Ok(piece) = receive.recv_timeout(Duration::from_secs(30).saturating_sub(start.elapsed())) {
        seen.extend_from_slice(&piece);
        if seen.windows(text.len()).any(|w| w == text.as_bytes()) {
            found = Some(start.elapsed().as_millis());
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// Print a message and stop.
fn fail(message: &str) -> ! {
    eprintln!("stamp: {message}");
    exit(1);
}

/// Start here: run the command COUNT times and print what each run took.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 || args[2] != "--" {
        fail("usage: stamp TEXT COUNT -- COMMAND ARGS...");
    }
    let count: usize = args[1].parse().unwrap_or_else(|_| fail("COUNT is a number"));
    let mut times = Vec::new();
    for _ in 0..count {
        match time_once(&args[0], &args[3..]) {
            Some(ms) => times.push(ms),
            None => fail(&format!("{:?} did not appear within 30 s", args[0])),
        }
    }
    times.sort();
    let all: Vec<String> = times.iter().map(|ms| ms.to_string()).collect();
    println!("stamp: {count} runs, in ms: {}", all.join(" "));
    println!("stamp: median {} ms, slowest {} ms", times[count / 2], times[count - 1]);
}
