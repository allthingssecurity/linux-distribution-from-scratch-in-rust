//! hello: say which process we are and which process started us, then end.
use std::os::unix::process::parent_id;

/// Start here: print our process number and our parent's.
fn main() {
    println!("hello: I am pid {}, my parent is pid {}", std::process::id(), parent_id());
}
