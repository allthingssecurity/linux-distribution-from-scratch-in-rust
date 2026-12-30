//! net: set up the network by hand, through rtnetlink messages.
//!   net [-v] up IFACE                 bring the interface up
//!   net [-v] addr IFACE ADDRESS/BITS  give it an address
//!   net [-v] route GATEWAY IFACE      add the default route
//!   net routes                        list the routing table
//!   net connect ADDRESS:PORT          open a TCP connection, to test
//!   net [-v] dhcp IFACE               all of the above, with what DHCP gives
//!   net [-v] lookup NAME [SERVER[:PORT]]  ask a name server for NAME's address
//!   net fetch URL                     fetch a file by HTTP, and print it
//! -v prints every message sent and received.
use ghar::netlink::{Netlink, interface_index};
use ghar::sys::error_text;
use std::io;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// What net understands.
const USAGE: &str = "usage: net [-v] up IFACE | addr IFACE ADDRESS/BITS | route GATEWAY IFACE | routes
           | connect ADDRESS:PORT | dhcp IFACE | lookup NAME [SERVER[:PORT]] | fetch URL";

/// Parse "10.0.2.15/24" into an address and a prefix length.
fn parse_address(text: &str) -> io::Result<(Ipv4Addr, u8)> {
    let (address, bits) = text.split_once('/').unwrap_or((text, "24"));
    let address = address.parse().map_err(|_| io::Error::other(format!("{address}: not an address")))?;
    let bits = bits.parse().map_err(|_| io::Error::other(format!("{bits}: not a prefix length")))?;
    Ok((address, bits))
}

/// Open a TCP connection, say so, and close it.
fn connect(target: &str) -> io::Result<()> {
    let address: SocketAddr =
        target.parse().map_err(|_| io::Error::other(format!("{target}: not ADDRESS:PORT")))?;
    TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
    println!("net: connected to {address}");
    Ok(())
}

/// An address as /proc/net/route writes it: 8 hex digits, the bytes in
/// the computer's own order (on our machines, the low byte first).
fn hex_address(hex: &str) -> Ipv4Addr {
    Ipv4Addr::from(u32::from_str_radix(hex, 16).unwrap_or(0).to_ne_bytes())
}

/// List the routes from /proc/net/route, the kernel's table, one per line:
/// where to (address/bits, or default), through which gateway and card.
fn list_routes() -> io::Result<()> {
    let table = std::fs::read_to_string("/proc/net/route")?;
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (card, destination, gateway, mask) = (fields[0], fields[1], fields[2], fields[7]);
        let bits = u32::from(hex_address(mask)).count_ones();
        let to =
            if bits == 0 { "default".to_string() } else { format!("{}/{bits}", hex_address(destination)) };
        match hex_address(gateway) {
            Ipv4Addr::UNSPECIFIED => println!("{to} on {card}"),
            gateway => println!("{to} via {gateway} on {card}"),
        }
    }
    Ok(())
}

/// Set the card up with DHCP: bring it (and lo) up, get a lease, give the
/// card the address, add the default route, and write the name server
/// into /etc/resolv.conf.
fn dhcp(name: &str, verbose: bool) -> io::Result<()> {
    let mut netlink = Netlink::open(false)?;
    let index = interface_index(name)?;
    netlink.link_up(interface_index("lo")?)?;
    netlink.link_up(index)?;
    let lease = ghar::dhcp::get_lease(name, verbose)?;
    netlink.add_address(index, lease.address, lease.prefix)?;
    let mut said = format!("net: {name} has {}/{} from DHCP", lease.address, lease.prefix);
    if let Some(router) = lease.router {
        netlink.add_default_route(index, router)?;
        said += &format!(", default route via {router}");
    }
    if let Some(server) = lease.name_server {
        std::fs::write("/etc/resolv.conf", format!("nameserver {server}\n"))?;
        said += &format!(", name server {server}");
    }
    println!("{said}");
    Ok(())
}

/// Look a name up: at SERVER[:PORT] if given, else at the name server in
/// /etc/resolv.conf, port 53.
fn lookup(name: &str, server: Option<&str>, verbose: bool) -> io::Result<()> {
    let server: SocketAddr = match server {
        Some(text) if text.contains(':') => {
            text.parse().map_err(|_| io::Error::other("SERVER is ADDRESS:PORT"))?
        }
        Some(text) => SocketAddr::from((text.parse::<Ipv4Addr>().map_err(io::Error::other)?, 53)),
        None => SocketAddr::from((ghar::dns::name_server()?, 53)),
    };
    let addresses = ghar::dns::lookup(name, server, verbose)?;
    for address in &addresses {
        println!("{name} is {address}");
    }
    if addresses.is_empty() {
        println!("{name} has no IPv4 address");
    }
    Ok(())
}

/// Fetch a file by HTTP and print it, after its status.
fn fetch(url: &str) -> io::Result<()> {
    let (status, body) = ghar::http::get(url)?;
    println!("net: status {status}, {} bytes:", body.len());
    io::stdout().write_all(&body)
}

/// Do what the words ask. Gives a message for words that make no sense.
fn run(words: &[&str], verbose: bool) -> io::Result<()> {
    match words {
        ["up", name] => {
            Netlink::open(verbose)?.link_up(interface_index(name)?)?;
            println!("net: {name} is up");
        }
        ["addr", name, address] => {
            let (address, bits) = parse_address(address)?;
            Netlink::open(verbose)?.add_address(interface_index(name)?, address, bits)?;
            println!("net: {name} has the address {address}/{bits}");
        }
        ["route", gateway, name] => {
            let gateway =
                gateway.parse().map_err(|_| io::Error::other(format!("{gateway}: not an address")))?;
            Netlink::open(verbose)?.add_default_route(interface_index(name)?, gateway)?;
            println!("net: the default route goes to {gateway} through {name}");
        }
        ["routes"] => list_routes()?,
        ["connect", target] => connect(target)?,
        ["dhcp", name] => dhcp(name, verbose)?,
        ["lookup", name] => lookup(name, None, verbose)?,
        ["lookup", name, server] => lookup(name, Some(server), verbose)?,
        ["fetch", url] => fetch(url)?,
        _ => return Err(io::Error::other(USAGE)),
    }
    Ok(())
}

/// Start here: run the command given, and print its error if it fails.
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verbose = args.first().is_some_and(|a| a == "-v");
    let words: Vec<&str> = args.iter().skip(verbose as usize).map(String::as_str).collect();
    if let Err(e) = run(&words, verbose) {
        eprintln!("net: {}", error_text(&e));
        std::process::exit(1);
    }
}
