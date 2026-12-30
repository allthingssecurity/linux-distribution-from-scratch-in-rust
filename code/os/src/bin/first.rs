//! The first /init: print one line and end. The kernel does not allow
//! process 1 to end, and stops everything (a kernel panic).
fn main() {
    println!("init: HELLO I am process {}", std::process::id());
}
