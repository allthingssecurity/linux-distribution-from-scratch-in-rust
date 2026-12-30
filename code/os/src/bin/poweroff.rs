//! poweroff: ask init (process 1) to power the machine off by sending it
//! SIGTERM, then wait: init ends every other process, this one too.
use ghar::sys::{SIGTERM, error_text, kill};
use std::thread::sleep;
use std::time::Duration;

/// Start here: ask init to power the machine off.
fn main() {
    if let Err(e) = kill(1, SIGTERM) {
        eprintln!("poweroff: cannot ask init: {}", error_text(&e));
        std::process::exit(1);
    }
    loop {
        sleep(Duration::from_secs(3600));
    }
}
