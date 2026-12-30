//! DHCP (RFC 2131): how a machine with no address gets one. Four messages,
//! all UDP, from port 68 to port 67 and back:
//!   DISCOVER  "is there a DHCP server?"    (sent to everyone: 255.255.255.255)
//!   OFFER     "you may have 10.0.2.15"     (from the server)
//!   REQUEST   "I take 10.0.2.15"           (to everyone again)
//!   ACK       "it is yours, with these settings"
use crate::sys::bind_to_device;
use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

/// The message types (option 53).
const DISCOVER: u8 = 1;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const ACK: u8 = 5;

/// The options of a message: code and value.
type Options = Vec<(u8, Vec<u8>)>;

/// What the server gave us.
pub struct Lease {
    pub address: Ipv4Addr,
    pub prefix: u8,
    pub router: Option<Ipv4Addr>,
    pub name_server: Option<Ipv4Addr>,
    pub seconds: u32,
}

/// The card's hardware (MAC) address, from /sys/class/net/NAME/address.
pub fn mac_address(name: &str) -> io::Result<[u8; 6]> {
    let text = std::fs::read_to_string(format!("/sys/class/net/{name}/address"))?;
    let bytes: Vec<u8> = text.trim().split(':').filter_map(|h| u8::from_str_radix(h, 16).ok()).collect();
    bytes.try_into().map_err(|_| io::Error::other("a MAC address has 6 bytes"))
}

/// A message from us: the fixed part (236 bytes), the "magic cookie" that
/// says options follow, then the options as code, length, value.
fn message(mac: &[u8; 6], xid: u32, kind: u8, extra: &[(u8, [u8; 4])]) -> Vec<u8> {
    let mut m = vec![0u8; 236];
    m[0] = 1; // a request (2 is a reply)
    m[1] = 1; // the hardware is Ethernet,
    m[2] = 6; // with 6-byte addresses
    m[4..8].copy_from_slice(&xid.to_be_bytes()); // which exchange this is
    m[10] = 0x80; // please answer to everyone: we cannot take a reply to an address yet
    m[28..34].copy_from_slice(mac);
    m.extend_from_slice(&[99, 130, 83, 99]); // the magic cookie
    m.extend_from_slice(&[53, 1, kind]); // option 53: the message type
    m.extend_from_slice(&[55, 4, 1, 3, 6, 51]); // option 55: please send mask, router, name server, lease time
    for (code, value) in extra {
        m.extend_from_slice(&[*code, 4]);
        m.extend_from_slice(value);
    }
    m.push(255); // the end of the options
    m.resize(300, 0); // old servers want at least 300 bytes
    m
}

/// The options of a reply, after the cookie at byte 236: code and value.
fn options(m: &[u8]) -> Options {
    let mut found = Vec::new();
    let mut i = 240;
    while i + 1 < m.len() && m[i] != 255 {
        if m[i] == 0 {
            i += 1; // a pad byte
            continue;
        }
        let (code, length) = (m[i], m[i + 1] as usize);
        found.push((code, m[i + 2..(i + 2 + length).min(m.len())].to_vec()));
        i += 2 + length;
    }
    found
}

/// The value of option `code` as an IPv4 address, if the reply has it.
fn address_option(options: &Options, code: u8) -> Option<Ipv4Addr> {
    let (_, value) = options.iter().find(|(c, v)| *c == code && v.len() >= 4)?;
    Some(Ipv4Addr::new(value[0], value[1], value[2], value[3]))
}

/// Wait for the reply of type `kind` to our exchange `xid`. Gives the
/// address it offers (bytes 16 to 19) and its options.
fn wait_for(socket: &UdpSocket, xid: u32, kind: u8) -> io::Result<(Ipv4Addr, Options)> {
    let mut m = [0u8; 1500];
    loop {
        let n = socket.recv(&mut m)?;
        if n < 240 || m[0] != 2 || m[4..8] != xid.to_be_bytes() {
            continue; // not a reply to us
        }
        let options = options(&m[..n]);
        if options.iter().any(|(code, value)| *code == 53 && value.first() == Some(&kind)) {
            return Ok((Ipv4Addr::new(m[16], m[17], m[18], m[19]), options));
        }
    }
}

/// Wait until the card is really up. Bringing it up only asks; the kernel
/// finishes the job a little later, and until then it drops what we send.
fn wait_until_up(name: &str) -> io::Result<()> {
    for _ in 0..500 {
        let state = std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"))?;
        if state.trim() == "up" {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(io::Error::other(format!("{name} is not up after 5 s: is the cable in?")))
}

/// Send a message to everyone, and wait for the reply of type `kind`.
/// If none comes within a second, send it again, up to 5 times: a message
/// sent may be lost on the way.
fn exchange(socket: &UdpSocket, m: &[u8], xid: u32, kind: u8) -> io::Result<(Ipv4Addr, Options)> {
    let mut tries = 0;
    loop {
        socket.send_to(m, (Ipv4Addr::BROADCAST, 67))?;
        match wait_for(socket, xid, kind) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && tries < 4 => tries += 1,
            result => return result,
        }
    }
}

/// A UDP socket on port 68, the client's port, tied to the card `name`,
/// once the card is up.
fn open_socket(name: &str) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind("0.0.0.0:68")?;
    socket.set_broadcast(true)?;
    // With no address and no route, the kernel would not know where to
    // send 255.255.255.255: tie the socket to the card.
    bind_to_device(&socket, name)?;
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    wait_until_up(name)?;
    Ok(socket)
}

/// The lease the server gave: our address, and the options of its answer.
fn lease_from(address: Ipv4Addr, options: &Options) -> Lease {
    let mask = address_option(options, 1).unwrap_or(Ipv4Addr::new(255, 255, 255, 0));
    Lease {
        address,
        prefix: u32::from(mask).count_ones() as u8,
        router: address_option(options, 3),
        name_server: address_option(options, 6),
        seconds: address_option(options, 51).map(u32::from).unwrap_or(0),
    }
}

/// Get a lease for the card `name`, which must be up. With `verbose`,
/// print each message as it goes.
pub fn get_lease(name: &str, verbose: bool) -> io::Result<Lease> {
    let mac = mac_address(name)?;
    let socket = open_socket(name)?;
    // The exchange's number: from the MAC address, so every run is the same.
    let xid = u32::from_be_bytes([mac[2], mac[3], mac[4], mac[5]]);
    if verbose {
        println!("net: DHCPDISCOVER to everyone, exchange {xid:#010x}");
    }
    let (offered, options) = exchange(&socket, &message(&mac, xid, DISCOVER, &[]), xid, OFFER)?;
    let server = address_option(&options, 54).unwrap_or(Ipv4Addr::UNSPECIFIED); // 54: the server's own address
    if verbose {
        println!("net: DHCPOFFER from {server}: {offered}");
        println!("net: DHCPREQUEST to everyone: {offered}, from {server}");
    }
    // 50: the address we ask for; 54: the server whose offer we take.
    let request = message(&mac, xid, REQUEST, &[(50, offered.octets()), (54, server.octets())]);
    let (address, options) = exchange(&socket, &request, xid, ACK)?;
    let lease = lease_from(address, &options);
    if verbose {
        let mask = Ipv4Addr::from(u32::MAX << (32 - lease.prefix));
        println!("net: DHCPACK from {server}: {address}, mask {mask}, for {} s", lease.seconds);
    }
    Ok(lease)
}
