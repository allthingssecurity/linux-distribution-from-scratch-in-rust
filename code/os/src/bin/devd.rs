//! devd: the device manager. The kernel makes each device's file in /dev
//! itself (devtmpfs), and tells us about every device that comes or goes,
//! by a message on a netlink socket. devd listens and does the rest: the
//! owner and mode from /etc/devd.rules, and a link /dev/disk/by-label/NAME
//! for each disk that carries a label.
//!   devd             listen, and handle each message
//!   devd --coldplug  ask every device to announce itself again, handle
//!                    what comes, and end
//!   devd --raw [SUBSYSTEM]   only print the messages as they come
use ghar::sys::*;
use ghar::uevent::{self, Event};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The kernel's own messages go to netlink group 1.
const KERNEL_GROUP: u32 = 1;

/// One line of /etc/devd.rules: devices whose name starts with `prefix`
/// get this mode, owner and group.
struct Rule {
    prefix: String,
    mode: u32,
    user: String,
    uid: u32,
    group: String,
    gid: u32,
}

/// The number for a user or group name, from /etc/passwd or /etc/group.
fn id_of(file: &str, name: &str) -> Option<u32> {
    let text = fs::read_to_string(file).ok()?;
    let line = text.lines().find(|line| line.split(':').next() == Some(name))?;
    line.split(':').nth(2)?.parse().ok()
}

/// Read /etc/devd.rules: lines such as "vd* 0660 root disk".
fn read_rules() -> Vec<Rule> {
    let text = fs::read_to_string("/etc/devd.rules").unwrap_or_default();
    let mut rules = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [pattern, mode, user, group] = words[..] else { continue };
        let (Ok(mode), Some(uid), Some(gid)) =
            (u32::from_str_radix(mode, 8), id_of("/etc/passwd", user), id_of("/etc/group", group))
        else {
            eprintln!("devd: cannot use the rule: {line}");
            continue;
        };
        let prefix = pattern.trim_end_matches('*').to_string();
        rules.push(Rule { prefix, mode, user: user.to_string(), uid, group: group.to_string(), gid });
    }
    rules
}

/// Give the device file the owner and mode of the first rule for its name.
fn apply_rules(rules: &[Rule], name: &str) {
    let Some(rule) = rules.iter().find(|rule| name.starts_with(&rule.prefix)) else { return };
    let path = format!("/dev/{name}");
    let done = std::os::unix::fs::chown(&path, Some(rule.uid), Some(rule.gid))
        .and_then(|_| fs::set_permissions(&path, fs::Permissions::from_mode(rule.mode)));
    match done {
        Ok(()) => println!("devd: {path}: mode {:04o}, owner {}, group {}", rule.mode, rule.user, rule.group),
        Err(e) => eprintln!("devd: {path}: {}", error_text(&e)),
    }
}

/// The label of an ext2 (or ext3, ext4) disk, read from its superblock: at
/// byte 1024 of the disk; the number 0xEF53 at 56 in it says ext2, and the
/// label is the 16 bytes at 120.
fn disk_label(device: &str) -> Option<String> {
    let mut start = [0u8; 2048];
    fs::File::open(device).ok()?.read_exact(&mut start).ok()?;
    let superblock = &start[1024..];
    if u16::from_le_bytes([superblock[56], superblock[57]]) != 0xEF53 {
        return None;
    }
    let label = &superblock[120..136];
    let end = label.iter().position(|&b| b == 0).unwrap_or(16);
    (end > 0).then(|| String::from_utf8_lossy(&label[..end]).into_owned())
}

/// A disk came: make /dev/disk/by-label/LABEL point at it.
fn add_label_link(name: &str) {
    let Some(label) = disk_label(&format!("/dev/{name}")) else { return };
    let link = format!("/dev/disk/by-label/{label}");
    let _ = fs::create_dir_all("/dev/disk/by-label");
    let _ = fs::remove_file(&link);
    match std::os::unix::fs::symlink(format!("../../{name}"), &link) {
        Ok(()) => println!("devd: {link} -> ../../{name}"),
        Err(e) => eprintln!("devd: {link}: {}", error_text(&e)),
    }
}

/// A disk went: delete the links that pointed at it.
fn remove_label_links(name: &str) {
    let Ok(folder) = fs::read_dir("/dev/disk/by-label") else { return };
    for entry in folder.map_while(Result::ok) {
        let target = fs::read_link(entry.path()).unwrap_or_default();
        if target.file_name().is_some_and(|n| n == name) {
            let _ = fs::remove_file(entry.path());
            println!("devd: {name} went away: deleted {}", entry.path().display());
        }
    }
}

/// Do what one message asks for.
fn handle(event: &Event, rules: &[Rule]) {
    let name = event.get("DEVNAME");
    if name.is_empty() {
        return; // not a device with a file in /dev
    }
    match event.get("ACTION") {
        "add" => {
            apply_rules(rules, name);
            if event.get("SUBSYSTEM") == "block" {
                add_label_link(name);
            }
        }
        "remove" if event.get("SUBSYSTEM") == "block" => remove_label_links(name),
        _ => {}
    }
}

/// Write "add" to the uevent file of every device under `folder`: the
/// kernel then sends that device's "add" message again. Gives how many.
fn ask_again(folder: &Path) -> usize {
    let mut count = 0;
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    for entry in entries.map_while(Result::ok) {
        // Symbolic links in /sys lead back up the tree: not followed.
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            count += ask_again(&entry.path());
        } else if entry.file_name() == "uevent" && fs::write(entry.path(), "add").is_ok() {
            count += 1;
        }
    }
    count
}

/// Read one message from the socket. None when the wait runs out.
fn next_message(socket: &mut fs::File, buffer: &mut [u8]) -> Option<usize> {
    match socket.read(buffer) {
        Ok(n) => Some(n),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(e) => {
            eprintln!("devd: {}", error_text(&e));
            None
        }
    }
}

/// devd --coldplug: ask every device to announce itself again, and handle
/// the messages that come.
fn coldplug(socket: &mut fs::File, buffer: &mut [u8], rules: &[Rule]) {
    let asked = ask_again(Path::new("/sys/devices"));
    // The kernel sent each message before our write returned: they are
    // all waiting in the socket. 10 ms with none means we have them all.
    let _ = set_read_timeout(socket, 10);
    let mut handled = 0;
    while let Some(n) = next_message(socket, buffer) {
        handle(&uevent::parse(&buffer[..n]), rules);
        handled += 1;
    }
    println!("devd: asked {asked} devices to announce themselves again; {handled} messages came");
}

/// Start here: --raw shows the kernel's messages as they come, --coldplug
/// asks for the old ones again, and with no option devd listens for ever.
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut socket = match netlink_socket(NETLINK_KOBJECT_UEVENT, KERNEL_GROUP) {
        Ok(socket) => socket,
        Err(e) => {
            eprintln!("devd: netlink socket: {}", error_text(&e));
            std::process::exit(1);
        }
    };
    let mut buffer = vec![0u8; 8192];
    let rules = read_rules();
    match args.first().map(String::as_str) {
        Some("--raw") => loop {
            let Some(n) = next_message(&mut socket, &mut buffer) else { continue };
            let event = uevent::parse(&buffer[..n]);
            if args.len() == 1 || event.get("SUBSYSTEM") == args[1] {
                print!("devd: {n} bytes from the kernel:\n{}", uevent::show_raw(&buffer[..n]));
            }
        },
        Some("--coldplug") => coldplug(&mut socket, &mut buffer, &rules),
        _ => loop {
            if let Some(n) = next_message(&mut socket, &mut buffer) {
                handle(&uevent::parse(&buffer[..n]), &rules);
            }
        },
    }
}
