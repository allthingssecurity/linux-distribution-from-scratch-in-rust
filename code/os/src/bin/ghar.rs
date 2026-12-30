//! ghar: one program that holds many tools. The name it was started by
//! (argv[0]) picks the tool: /bin/ls is a symbolic link to ghar, so
//! starting /bin/ls starts ghar with the name "ls". `ghar ls` works too.
use ghar::tools;
use std::process::exit;

/// Start here: pick the tool (or program) by the name we were started by.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let called = args[0].rsplit('/').next().unwrap_or("").to_string();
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
