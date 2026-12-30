//! The code our programs share. `sys` holds the few C library functions
//! that Rust's standard library does not offer.
pub mod netlink;
pub mod sys;
pub mod tools;
pub mod uevent;
