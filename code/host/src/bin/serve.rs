//! serve: a small web server for this computer, so that the machine can
//! fetch files from it. QEMU's user network shows this computer to the
//! machine as 10.0.2.2: a connection to 10.0.2.2:PORT arrives here at
//! 127.0.0.1:PORT.
//!   serve DIR PORT
//! It listens on 127.0.0.1 only, so nothing outside this computer can
//! reach it, and answers HTTP/1.0 GET requests with the files in DIR.
//! On the same port, by UDP, it is also a tiny name server: it knows one
//! name, server.test, which is 10.0.2.2. The demos ask it rather than a
//! real name server so that they give the same answers every time.
use std::io::{BufRead, BufReader, Write};
use std::net::UdpSocket;
use std::net::{TcpListener, TcpStream};
use std::path::Path;

/// Answer one request: read its first line ("GET /path HTTP/1.0") and
/// skip the header lines up to the empty one; send the file, or 404.
fn answer(stream: TcpStream, folder: &Path) {
    let mut reader = BufReader::new(&stream);
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        println!("serve: a connection that asked for nothing");
        return;
    }
    let mut header = String::new();
    while reader.read_line(&mut header).unwrap_or(0) > 2 {
        header.clear();
    }
    let path = first.split(' ').nth(1).unwrap_or("/").trim_start_matches('/');
    // No "..": only files inside the folder may be read.
    let file =
        if path.split('/').any(|part| part == "..") { None } else { std::fs::read(folder.join(path)).ok() };
    let mut out = &stream;
    match file {
        Some(body) => {
            let _ = write!(out, "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = out.write_all(&body);
            println!("serve: GET /{path}: 200, {} bytes", body.len());
        }
        None => {
            let _ = write!(out, "HTTP/1.0 404 Not Found\r\nContent-Length: 10\r\n\r\nnot found\n");
            println!("serve: GET /{path}: 404");
        }
    }
}

/// The one name the name server knows, and its address.
const NAME: &str = "server.test";
const ADDRESS: [u8; 4] = [10, 0, 2, 2];

/// The name asked for in a DNS question: labels with their length in front.
fn question_name(m: &[u8]) -> Option<String> {
    let mut labels = Vec::new();
    let mut at = 12; // after the header
    while *m.get(at)? != 0 {
        let length = m[at] as usize;
        labels.push(String::from_utf8_lossy(m.get(at + 1..at + 1 + length)?).into_owned());
        at += 1 + length;
    }
    Some(labels.join("."))
}

/// The answer to a question: the question back, with the header's flags
/// set to "an answer"; and either one answer record, or answer code 3, "no
/// such name". The record's name is a pointer (0xc00c) to the name in the
/// question, at byte 12.
fn dns_answer(m: &[u8], name: &str) -> Vec<u8> {
    let question_end = 12 + name.len() + 2 + 4; // labels, the final 0, type and class
    let mut a = m[..question_end.min(m.len())].to_vec();
    let known = name.eq_ignore_ascii_case(NAME);
    a[2] = 0x81; // an answer; recursion was asked for
    a[3] = if known { 0x80 } else { 0x83 }; // recursion is offered; code 0 or 3
    a[6..12].copy_from_slice(&[0, known as u8, 0, 0, 0, 0]); // the number of answers
    if known {
        a.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1]); // the name, type A, class IN
        a.extend_from_slice(&60u32.to_be_bytes()); // keep it for 60 seconds
        a.extend_from_slice(&[0, 4]);
        a.extend_from_slice(&ADDRESS);
    }
    a
}

/// Answer DNS questions on the UDP socket, for ever.
fn name_server(socket: UdpSocket) {
    let mut m = [0u8; 512];
    while let Ok((n, from)) = socket.recv_from(&mut m) {
        let Some(name) = question_name(&m[..n]) else { continue };
        let answer = dns_answer(&m[..n], &name);
        let _ = socket.send_to(&answer, from);
        let said = if answer[3] & 0x0f == 0 { "10.0.2.2" } else { "no such name" };
        println!("serve: DNS question for {name}: {said}");
    }
}

/// Start here: answer web requests on PORT, and name questions on the
/// same port number (UDP), for ever.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: serve DIR PORT");
        std::process::exit(2);
    }
    let folder = Path::new(&args[1]);
    let listener = match TcpListener::bind(format!("127.0.0.1:{}", args[2])) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("serve: port {}: {e}", args[2]);
            std::process::exit(1);
        }
    };
    match UdpSocket::bind(format!("127.0.0.1:{}", args[2])) {
        Ok(socket) => {
            std::thread::spawn(move || name_server(socket));
        }
        Err(e) => eprintln!("serve: no name server, UDP port {}: {e}", args[2]),
    }
    for stream in listener.incoming().map_while(Result::ok) {
        answer(stream, folder);
    }
}
