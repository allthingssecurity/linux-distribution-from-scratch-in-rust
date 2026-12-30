//! parent: start hello three times and never collect them. Each hello ends
//! at once, yet stays in the process list in state Z (a zombie) until its
//! parent collects it, or until the parent ends and init collects it.
use std::fs;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

/// The state letter of a process, from /proc/PID/stat: R running,
/// S sleeping, Z ended but not yet collected (a zombie).
fn state(pid: u32) -> String {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // "35 (hello) Z 34 ...": the letter comes after the name in brackets.
    let after_name = stat.rsplit(')').next().unwrap_or("");
    after_name.split_whitespace().next().unwrap_or("?").to_string()
}

/// Start here: start children that end at once, and show them as zombies.
fn main() {
    let mut pids = Vec::new();
    for _ in 0..3 {
        // Dropping the Child that spawn gives back does not collect the process.
        match Command::new("hello").spawn() {
            Ok(child) => pids.push(child.id()),
            Err(e) => eprintln!("parent: cannot start hello: {e}"),
        }
    }
    sleep(Duration::from_millis(500)); // time enough for each hello to end
    for pid in pids {
        println!("parent: pid {pid} (hello) is in state {}", state(pid));
    }
    println!("parent: I end now, and never collected them");
}
