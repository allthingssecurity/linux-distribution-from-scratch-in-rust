//! The first /init that stays: it prints one line, then sleeps for ever,
//! so process 1 never ends.
use std::thread::sleep;
use std::time::Duration;

fn main() {
    println!("init: HELLO I am process {}", std::process::id());
    loop {
        sleep(Duration::from_secs(3600));
    }
}
