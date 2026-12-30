//! HTTP/1.0: fetch a file from a web server. We send the request line and
//! a Host line; the server answers with a status line, header lines, an
//! empty line and the file, and closes the connection.
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Split "http://host:port/path" into host, port and path.
fn split_url(url: &str) -> io::Result<(&str, u16, &str)> {
    let rest = url.strip_prefix("http://").ok_or_else(|| io::Error::other("only http:// addresses"))?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| io::Error::other("the port is a number"))?),
        None => (host_port, 80),
    };
    Ok((host, port, path))
}

/// GET the file at `url`. Gives the status (200, 404...) and the file.
pub fn get(url: &str) -> io::Result<(u16, Vec<u8>)> {
    let (host, port, path) = split_url(url)?;
    let address = match host.parse() {
        Ok(address) => address,
        Err(_) => {
            let server = SocketAddr::from((crate::dns::name_server()?, 53));
            let found = crate::dns::lookup(host, server, false)?;
            *found.first().ok_or_else(|| io::Error::other(format!("{host} has no address")))?
        }
    };
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from((address, port)), Duration::from_secs(5))?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n")?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply)?;
    // The header ends at the first empty line: \r\n\r\n.
    let end = reply
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::other("no end of header"))?;
    let status_line = String::from_utf8_lossy(&reply[..end]).lines().next().unwrap_or("").to_string();
    let status = status_line.split(' ').nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
    Ok((status, reply[end + 4..].to_vec()))
}
