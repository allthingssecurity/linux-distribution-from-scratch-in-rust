//! The code our programs share. `sys` holds the few C library functions
//! that Rust's standard library does not offer.
pub mod dhcp;
pub mod dns;
pub mod ed25519;
pub mod http;
pub mod netlink;
pub mod sha512;
pub mod shacrypt;
pub mod sys;
pub mod tar;
pub mod tools;
pub mod uevent;
