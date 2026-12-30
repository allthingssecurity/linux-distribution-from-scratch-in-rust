//! rtnetlink: how a program changes the kernel's network settings. Each
//! request is a message on a NETLINK_ROUTE socket: a 16-byte header, a
//! fixed part, then attributes. The kernel answers each one with an "ack":
//! a message of type NLMSG_ERROR that holds 0 when all went well, or an
//! error number.
use crate::sys::*;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::Ipv4Addr;

/// Message types: a new link setting, a new address, a new route.
pub const RTM_NEWLINK: u16 = 16;
pub const RTM_NEWADDR: u16 = 20;
pub const RTM_NEWROUTE: u16 = 24;
/// The answer's type.
const NLMSG_ERROR: u16 = 2;
/// Header flags: this is a request; please answer it; make the thing;
/// fail if it is already there.
const NLM_F_REQUEST: u16 = 1;
const NLM_F_ACK: u16 = 4;
const NLM_F_EXCL: u16 = 0x200;
const NLM_F_CREATE: u16 = 0x400;
/// The address family of IPv4.
const AF_INET: u8 = 2;

/// A NETLINK_ROUTE socket, the number of the next request, and whether to
/// print each message.
pub struct Netlink {
    socket: File,
    sequence: u32,
    verbose: bool,
}

/// The name of a message type, for printing.
fn type_name(kind: u16) -> &'static str {
    match kind {
        NLMSG_ERROR => "NLMSG_ERROR",
        RTM_NEWLINK => "RTM_NEWLINK",
        RTM_NEWADDR => "RTM_NEWADDR",
        RTM_NEWROUTE => "RTM_NEWROUTE",
        _ => "?",
    }
}

/// Print a message: its header in words, then the rest in hex, four bytes
/// to a group.
pub fn show_message(bytes: &[u8]) {
    let number = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
    let half = |at: usize| u16::from_ne_bytes([bytes[at], bytes[at + 1]]);
    println!(
        "  header: length {}, type {} ({}), flags {:#06x}, sequence {}, port {}",
        number(0),
        half(4),
        type_name(half(4)),
        half(6),
        number(8),
        number(12)
    );
    let groups: Vec<String> =
        bytes[16..].chunks(4).map(|g| g.iter().map(|b| format!("{b:02x}")).collect::<String>()).collect();
    for line in groups.chunks(8) {
        println!("  {}", line.join(" "));
    }
}

/// Add an attribute to a message body: its length (2 bytes), its type
/// (2 bytes), the value, then zeros up to a multiple of 4.
pub fn add_attribute(body: &mut Vec<u8>, kind: u16, value: &[u8]) {
    body.extend_from_slice(&(4 + value.len() as u16).to_ne_bytes());
    body.extend_from_slice(&kind.to_ne_bytes());
    body.extend_from_slice(value);
    while !body.len().is_multiple_of(4) {
        body.push(0);
    }
}

/// The kernel's number for a network interface, such as eth0.
pub fn interface_index(name: &str) -> io::Result<u32> {
    let text = std::fs::read_to_string(format!("/sys/class/net/{name}/ifindex"))?;
    text.trim().parse().map_err(io::Error::other)
}

impl Netlink {
    /// Open the socket. With `verbose`, every message is printed.
    pub fn open(verbose: bool) -> io::Result<Netlink> {
        Ok(Netlink { socket: netlink_socket(NETLINK_ROUTE, 0)?, sequence: 1, verbose })
    }

    /// Send one request (the header is put in front of `body`), and read
    /// the kernel's answer. An answer with an error number becomes an Err.
    pub fn request(&mut self, kind: u16, flags: u16, body: &[u8]) -> io::Result<()> {
        let mut message = Vec::new();
        message.extend_from_slice(&(16 + body.len() as u32).to_ne_bytes());
        message.extend_from_slice(&kind.to_ne_bytes());
        message.extend_from_slice(&(flags | NLM_F_REQUEST | NLM_F_ACK).to_ne_bytes());
        message.extend_from_slice(&self.sequence.to_ne_bytes());
        message.extend_from_slice(&0u32.to_ne_bytes()); // port: we let the kernel fill it in
        message.extend_from_slice(body);
        self.sequence += 1;
        if self.verbose {
            println!("net: sending {} bytes:", message.len());
            show_message(&message);
        }
        self.socket.write_all(&message)?;
        let mut answer = [0u8; 4096];
        let n = self.socket.read(&mut answer)?;
        if self.verbose {
            println!("net: the kernel answers with {n} bytes:");
            show_message(&answer[..n]);
        }
        // The answer's body starts with the error number: 0 or minus an errno.
        let kind = u16::from_ne_bytes([answer[4], answer[5]]);
        let error = i32::from_ne_bytes(answer[16..20].try_into().unwrap());
        if n < 20 || kind != NLMSG_ERROR {
            return Err(io::Error::other("the kernel's answer is not an ack"));
        }
        if error != 0 {
            return Err(io::Error::from_raw_os_error(-error));
        }
        Ok(())
    }

    /// Bring a link up. The body is a struct ifinfomsg: family, a pad byte,
    /// type (2 bytes), the interface's index, its flags, and which flags
    /// to change: only IFF_UP (1).
    pub fn link_up(&mut self, index: u32) -> io::Result<()> {
        const IFF_UP: u32 = 1;
        let mut body = vec![0u8, 0, 0, 0];
        body.extend_from_slice(&index.to_ne_bytes());
        body.extend_from_slice(&IFF_UP.to_ne_bytes());
        body.extend_from_slice(&IFF_UP.to_ne_bytes());
        self.request(RTM_NEWLINK, 0, &body)
    }

    /// Give an interface an address such as 10.0.2.15/24. The body is a
    /// struct ifaddrmsg (family, prefix length, flags, scope, index), then
    /// the address twice, as IFA_LOCAL (2) and IFA_ADDRESS (1).
    pub fn add_address(&mut self, index: u32, address: Ipv4Addr, prefix: u8) -> io::Result<()> {
        const IFA_ADDRESS: u16 = 1;
        const IFA_LOCAL: u16 = 2;
        let mut body = vec![AF_INET, prefix, 0, 0];
        body.extend_from_slice(&index.to_ne_bytes());
        add_attribute(&mut body, IFA_LOCAL, &address.octets());
        add_attribute(&mut body, IFA_ADDRESS, &address.octets());
        self.request(RTM_NEWADDR, NLM_F_CREATE | NLM_F_EXCL, &body)
    }

    /// Add the default route: everything with no nearer route goes to the
    /// gateway, through the interface. The body is a struct rtmsg: family,
    /// destination length 0 (that is what makes it the default), source
    /// length, type of service, table (254: main), protocol (3: set at
    /// boot), scope (0: anywhere), type (1: unicast), flags (4 bytes); then
    /// RTA_GATEWAY (5) and RTA_OIF (4), the interface out.
    pub fn add_default_route(&mut self, index: u32, gateway: Ipv4Addr) -> io::Result<()> {
        const RTA_OIF: u16 = 4;
        const RTA_GATEWAY: u16 = 5;
        let mut body = vec![AF_INET, 0, 0, 0, 254, 3, 0, 1, 0, 0, 0, 0];
        add_attribute(&mut body, RTA_GATEWAY, &gateway.octets());
        add_attribute(&mut body, RTA_OIF, &index.to_ne_bytes());
        self.request(RTM_NEWROUTE, NLM_F_CREATE | NLM_F_EXCL, &body)
    }
}
