//! getty: the login prompt. It asks for a name and a password, checks the
//! password against /etc/shadow, then becomes that user and starts their
//! shell. (Two programs on most systems, getty and login; one here.) init
//! starts it on the console, and again each time it ends.
use ghar::shacrypt;
use ghar::sys::*;
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, exit};

/// Print a prompt and read one line. With `hidden`, the terminal does not
/// show what is typed. None when the input has ended.
fn ask(prompt: &str, hidden: bool) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    if hidden {
        let _ = set_echo(0, false);
    }
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line);
    if hidden {
        let _ = set_echo(0, true);
        println!(); // the Enter key was not shown either
    }
    match read {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
    }
}

/// The fields of the line for `name` in a file like /etc/passwd, where
/// fields are separated by colons and the first one is the name.
fn find_line(file: &str, name: &str) -> Option<Vec<String>> {
    let text = fs::read_to_string(file).ok()?;
    let line = text.lines().find(|line| line.split(':').next() == Some(name))?;
    Some(line.split(':').map(String::from).collect())
}

/// A user from /etc/passwd: name:x:uid:gid:full name:home:shell.
struct User {
    name: String,
    uid: u32,
    gid: u32,
    home: String,
    shell: String,
}

/// Check the name and password. Gives the user if both are right.
fn check_login(name: &str, password: &str) -> Option<User> {
    let fields = find_line("/etc/passwd", name);
    let shadow = find_line("/etc/shadow", name);
    let (Some(fields), Some(shadow)) = (fields, shadow) else {
        // No such user: hash anyway, so that this answer takes as long as a
        // wrong password, and the time does not tell which names exist.
        shacrypt::sha512_crypt(password, "nosuchuser", None);
        return None;
    };
    if fields.len() < 7 || !shacrypt::check(password, &shadow[1]) {
        return None;
    }
    Some(User {
        name: fields[0].clone(),
        uid: fields[2].parse().ok()?,
        gid: fields[3].parse().ok()?,
        home: fields[5].clone(),
        shell: fields[6].clone(),
    })
}

/// Become the user and start their shell, in place of this program.
fn start_shell(user: &User) -> ! {
    // The terminal now belongs to the user, as their files do.
    let _ = std::os::unix::fs::fchown(io::stdin(), Some(user.uid), Some(user.gid));
    if let Err(e) = become_user(user.uid, user.gid) {
        eprintln!("getty: cannot become {}: {}", user.name, error_text(&e));
        exit(1);
    }
    let error = Command::new(&user.shell)
        .arg0("-sh") // a name that starts with - tells a shell it starts a login
        .env_clear()
        .env("HOME", &user.home)
        .env("USER", &user.name)
        .env("PATH", "/bin:/sbin:/usr/bin")
        .current_dir(&user.home)
        .exec(); // this returns only if the shell could not start
    eprintln!("getty: {}: {}", user.shell, error_text(&error));
    exit(1);
}

/// Start here: ask for a name and a password until they match, then
/// start the user's shell.
pub fn main() {
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let hostname = hostname.trim();
    println!("\nWelcome to ghar.\n");
    loop {
        let Some(name) = ask(&format!("{hostname} login: "), false) else { exit(0) };
        if name.is_empty() {
            continue;
        }
        let Some(password) = ask("Password: ", true) else { exit(0) };
        match check_login(&name, &password) {
            Some(user) => start_shell(&user),
            None => {
                std::thread::sleep(std::time::Duration::from_secs(1)); // to slow down guessing
                println!("Login incorrect\n");
            }
        }
    }
}
