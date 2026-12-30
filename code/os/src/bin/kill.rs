//! kill: send a signal to processes. `kill 35` sends SIGTERM to process 35;
//! `kill -9 1` and `kill -KILL 1` send SIGKILL to process 1.
use ghar::sys::{SIGTERM, error_text, kill, signal_name};

/// A signal given as a number (9) or a name without SIG (KILL).
fn parse_signal(text: &str) -> Option<i32> {
    match text.parse() {
        Ok(number) => Some(number),
        Err(_) => (1..32).find(|&n| signal_name(n) == format!("SIG{text}")),
    }
}

/// Start here: `kill [-SIGNAL] PID...` sends the signal to each process.
fn main() {
    let mut signal = SIGTERM;
    let mut status = 0;
    for word in std::env::args().skip(1) {
        if let Some(name) = word.strip_prefix('-') {
            signal = parse_signal(name).unwrap_or(SIGTERM);
            continue;
        }
        let result = match word.parse() {
            Ok(pid) => kill(pid, signal).map_err(|e| error_text(&e)),
            Err(_) => Err("not a process number".to_string()),
        };
        if let Err(text) = result {
            eprintln!("kill: {word}: {text}");
            status = 1;
        }
    }
    std::process::exit(status);
}
