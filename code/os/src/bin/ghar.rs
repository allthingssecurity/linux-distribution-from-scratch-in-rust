//! ghar: one program that holds many tools. The name it was started by
//! (argv[0]) picks the tool: /bin/ls is a symbolic link to ghar, so
//! starting /bin/ls starts ghar with the name "ls". `ghar ls` works too.
//! It holds the system's programs too: each one's file is compiled in
//! here as a module, and its main is called by name.
use ghar::tools;
use std::process::exit;
#[path = "devd.rs"]
mod devd;
#[path = "getty.rs"]
mod getty;
#[path = "init.rs"]
mod init;
#[path = "net.rs"]
mod net;
#[path = "pkg.rs"]
mod pkg;
#[path = "sh.rs"]
mod sh;

/// Run the program called `name` if it is one of the system's programs.
/// (They do not come back: each one ends the process itself, or runs for
/// ever.) A login shell is called "-sh".
fn run_program(name: &str) {
    match name {
        "devd" => devd::main(),
        "getty" => getty::main(),
        "init" => init::main(),
        "net" => net::main(),
        "pkg" => pkg::main(),
        "sh" | "-sh" => sh::main(),
        _ => return,
    }
    exit(0);
}

/// Start here: pick the tool (or program) by the name we were started by.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let called = args[0].rsplit('/').next().unwrap_or("").to_string();
    run_program(&called);
    let (name, rest) = match args.get(1) {
        Some(tool) if called == "ghar" => (tool.clone(), &args[2..]),
        _ => (called, &args[1..]),
    };
    match tools::run(&name, rest) {
        Some(status) => exit(status),
        None => {
            eprintln!("ghar: there is no tool called {name}; the tools are: {}", tools::NAMES.join(" "));
            exit(127);
        }
    }
}
