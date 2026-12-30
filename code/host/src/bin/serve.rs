//! serve: a small web server for this computer, so that the machine can
//! fetch files from it. QEMU's user network shows this computer to the
//! machine as 10.0.2.2: a connection to 10.0.2.2:PORT arrives here at
//! 127.0.0.1:PORT.
//!   serve DIR PORT
//! It listens on 127.0.0.1 only, so nothing outside this computer can
//! reach it, and answers HTTP/1.0 GET requests with the files in DIR.
use std::io::{BufRead, BufReader, Write};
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

/// Start here: answer web requests on PORT, for ever.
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
    for stream in listener.incoming().map_while(Result::ok) {
        answer(stream, folder);
    }
}
