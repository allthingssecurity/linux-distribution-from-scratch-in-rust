//! DNS: ask a name server for a name's address. One UDP message out (a
//! 12-byte header, then the question) and one back (the header, the same
//! question, then the answers).
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

/// The question for the IPv4 address of `name`. The name is written as
/// labels, each with its length in front: 6server4test0.
pub fn question(name: &str, id: u16) -> Vec<u8> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend_from_slice(&[0x01, 0x00]); // flags: please ask further if you must ("recursion")
    q.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // 1 question, no answers or other records
    for label in name.trim_end_matches('.').split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]); // the end of the name; type A (an IPv4 address); class IN
    q
}

/// Skip a name in a message: labels up to a 0, or a 2-byte pointer to a
/// name earlier in the message (its top two bits are 1). Gives where the
/// name ends.
fn skip_name(m: &[u8], mut at: usize) -> io::Result<usize> {
    loop {
        let length = *m.get(at).ok_or_else(|| io::Error::other("the answer is cut short"))?;
        if length & 0xc0 == 0xc0 {
            return Ok(at + 2);
        }
        at += 1 + length as usize;
        if length == 0 {
            return Ok(at);
        }
    }
}

/// The addresses in an answer to our question `q`.
pub fn read_answer(m: &[u8], q: &[u8]) -> io::Result<Vec<Ipv4Addr>> {
    if m.len() < 12 || m[0..2] != q[0..2] {
        return Err(io::Error::other("not an answer to our question"));
    }
    match m[3] & 0x0f {
        0 => {}
        3 => return Err(io::Error::other("no such name (answer code 3)")),
        code => return Err(io::Error::other(format!("the name server failed (answer code {code})"))),
    }
    let count = u16::from_be_bytes([m[6], m[7]]);
    let mut at = q.len(); // the question comes back as we sent it
    let mut addresses = Vec::new();
    for _ in 0..count {
        // Each answer: name, type (2), class (2), time to keep (4), length (2), data.
        at = skip_name(m, at)?;
        let header = m.get(at..at + 10).ok_or_else(|| io::Error::other("the answer is cut short"))?;
        let (kind, length) =
            (u16::from_be_bytes([header[0], header[1]]), u16::from_be_bytes([header[8], header[9]]));
        at += 10;
        if kind == 1 && length == 4 && at + 4 <= m.len() {
            addresses.push(Ipv4Addr::new(m[at], m[at + 1], m[at + 2], m[at + 3]));
        }
        at += length as usize; // another kind of answer, such as a CNAME: skipped
    }
    Ok(addresses)
}

/// Print a message's bytes in hex, 16 to a line.
fn show_bytes(bytes: &[u8]) {
    for line in bytes.chunks(16) {
        let hex: Vec<String> = line.iter().map(|b| format!("{b:02x}")).collect();
        println!("  {}", hex.join(" "));
    }
}

/// Ask the name server `server` for `name`'s addresses.
pub fn lookup(name: &str, server: SocketAddr, verbose: bool) -> io::Result<Vec<Ipv4Addr>> {
    let q = question(name, 1);
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.send_to(&q, server)?;
    let mut m = [0u8; 1500];
    let n = socket.recv(&mut m)?;
    if verbose {
        println!("net: the question, {} bytes:", q.len());
        show_bytes(&q);
        println!("net: the answer, {n} bytes:");
        show_bytes(&m[..n]);
    }
    read_answer(&m[..n], &q)
}

/// The name server from /etc/resolv.conf (its first "nameserver" line).
pub fn name_server() -> io::Result<Ipv4Addr> {
    let text = std::fs::read_to_string("/etc/resolv.conf")?;
    let line = text.lines().find_map(|line| line.strip_prefix("nameserver "));
    line.and_then(|a| a.trim().parse().ok())
        .ok_or_else(|| io::Error::other("no nameserver in /etc/resolv.conf"))
}
