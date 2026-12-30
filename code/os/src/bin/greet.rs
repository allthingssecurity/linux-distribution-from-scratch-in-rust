//! greet: a small program to put in a package. It greets you in a box.
fn main() {
    let name = std::env::args().nth(1).unwrap_or("world".to_string());
    let line = format!("| hello, {name}! |");
    let edge = format!("+{}+", "-".repeat(line.len() - 2));
    println!("{edge}\n{line}\n{edge}");
}
