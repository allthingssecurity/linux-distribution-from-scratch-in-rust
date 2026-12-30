//! The tools: small programs such as ls, cat and ps. Each is a function
//! that takes its words and gives back an exit status, so that one
//! program, ghar, can hold them all and pick one by the name it was
//! started by.
use crate::sys::*;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::thread::sleep;
use std::time::Duration;

/// The names of the tools, in the order `ghar` lists them.
pub const NAMES: &[&str] = &[
    "cat",
    "dmesg",
    "echo",
    "grep",
    "hostname",
    "kill",
    "ls",
    "mkdir",
    "mount",
    "poweroff",
    "ps",
    "reboot",
    "rm",
    "sleep",
    "umount",
    "id",
    "sha512sum",
];

/// Run the tool called `name` with the words `args`. None if there is no
/// such tool.
pub fn run(name: &str, args: &[String]) -> Option<i32> {
    let status = match name {
        "cat" => cat(args),
        "dmesg" => dmesg(),
        "echo" => echo(args),
        "grep" => grep(args),
        "hostname" => hostname(args),
        "kill" => kill_tool(args),
        "ls" => ls(args),
        "mkdir" => mkdir(args),
        "mount" => mount_tool(args),
        "poweroff" => ask_init(SIGTERM),
        "ps" => ps(args),
        "reboot" => ask_init(SIGINT),
        "rm" => rm(args),
        "sleep" => sleep_tool(args),
        "umount" => umount_tool(args),
        "id" => id(),
        "sha512sum" => sha512sum(args),
        _ => return None,
    };
    Some(status)
}

/// Print `tool: what: the error` on the error output; gives exit status 1.
fn complain(tool: &str, what: &str, error: &io::Error) -> i32 {
    eprintln!("{tool}: {what}: {}", error_text(error));
    1
}

/// The words that are not options (options start with -).
fn operands(args: &[String]) -> Vec<&String> {
    args.iter().filter(|a| !a.starts_with('-')).collect()
}

/// True if the option letter `letter` is among the words, as in -l or -la.
fn has_option(args: &[String], letter: char) -> bool {
    args.iter().any(|a| a.starts_with('-') && a.contains(letter))
}

/// echo: print the words, separated by spaces; -n: no newline at the end.
pub fn echo(args: &[String]) -> i32 {
    let (newline, words) = match args.first().map(String::as_str) {
        Some("-n") => (false, &args[1..]),
        _ => (true, args),
    };
    let mut text = words.join(" ");
    if newline {
        text.push('\n');
    }
    if io::stdout().write_all(text.as_bytes()).is_err() { 1 } else { 0 }
}

/// cat: copy each file, or the input if there are none, to the output.
pub fn cat(args: &[String]) -> i32 {
    let mut out = io::stdout().lock();
    let mut status = 0;
    if args.is_empty() {
        let _ = io::copy(&mut io::stdin().lock(), &mut out);
    }
    for name in args {
        if let Err(e) = fs::File::open(name).and_then(|mut file| io::copy(&mut file, &mut out)) {
            status = complain("cat", name, &e);
        }
    }
    status
}

/// grep WORD [FILE...]: print the lines that contain WORD. Exit status 1
/// if none did.
pub fn grep(args: &[String]) -> i32 {
    let Some(word) = args.first() else {
        eprintln!("grep: which word?");
        return 2;
    };
    let mut found = false;
    let mut check = |input: &mut dyn BufRead| {
        for line in input.lines().map_while(Result::ok) {
            if line.contains(word.as_str()) {
                println!("{line}");
                found = true;
            }
        }
    };
    if args.len() == 1 {
        check(&mut io::stdin().lock());
    }
    for name in &args[1..] {
        match fs::File::open(name) {
            Ok(file) => check(&mut io::BufReader::new(file)),
            Err(e) => return complain("grep", name, &e),
        }
    }
    if found { 0 } else { 1 }
}

/// The names in a file like /etc/passwd or /etc/group (name:x:id:...):
/// pairs of number and name.
fn names_in(file: &str) -> Vec<(u32, String)> {
    let text = fs::read_to_string(file).unwrap_or_default();
    let mut names = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if let Some(Ok(id)) = fields.get(2).map(|f| f.parse()) {
            names.push((id, fields[0].to_string()));
        }
    }
    names
}

/// The name for the number `id` in a list from names_in, or the number.
fn name_of(names: &[(u32, String)], id: u32) -> String {
    names.iter().find(|(n, _)| *n == id).map(|(_, name)| name.clone()).unwrap_or(id.to_string())
}

/// The kind and permissions of a file as ls -l shows them: drwxr-xr-x.
fn mode_text(meta: &fs::Metadata) -> String {
    let kind = meta.file_type();
    let mut text = String::from(if kind.is_dir() {
        'd'
    } else if kind.is_symlink() {
        'l'
    } else if kind.is_char_device() {
        'c'
    } else if kind.is_block_device() {
        'b'
    } else if kind.is_fifo() {
        'p'
    } else if kind.is_socket() {
        's'
    } else {
        '-'
    });
    let mode = meta.permissions().mode();
    // Three groups of three bits: owner, group, everyone else.
    for shift in [6, 3, 0] {
        text.push(if mode >> shift & 4 != 0 { 'r' } else { '-' });
        text.push(if mode >> shift & 2 != 0 { 'w' } else { '-' });
        text.push(if mode >> shift & 1 != 0 { 'x' } else { '-' });
    }
    if mode & 0o1000 != 0 {
        text.pop();
        text.push('t'); // the sticky bit: in /tmp, only a file's owner may delete it
    }
    text
}

/// Seconds since 1970-01-01 as "YYYY-MM-DD HH:MM", in UTC.
/// Days become a date with Howard Hinnant's method for the calendar.
pub fn date_text(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let day_of_era = z - era * 146097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rest / 3600, rest / 60 % 60)
}

/// One line of ls -l: kind and permissions, links, owner, group, size
/// (or the device's two numbers), time of the last change, name.
fn long_line(
    path: &str,
    name: &str,
    users: &[(u32, String)],
    groups: &[(u32, String)],
) -> io::Result<String> {
    let meta = fs::symlink_metadata(path)?;
    let kind = meta.file_type();
    let size = if kind.is_char_device() || kind.is_block_device() {
        let device = meta.rdev();
        let (major, minor) = ((device >> 8) & 0xfff, (device & 0xff) | ((device >> 12) & 0xfff00));
        format!("{major}, {minor}")
    } else {
        meta.len().to_string()
    };
    let mut line = format!(
        "{} {:>2} {:<5} {:<5} {:>8} {} {name}",
        mode_text(&meta),
        meta.nlink(),
        name_of(users, meta.uid()),
        name_of(groups, meta.gid()),
        size,
        date_text(meta.mtime())
    );
    if kind.is_symlink() {
        line += &format!(" -> {}", fs::read_link(path)?.display());
    }
    Ok(line)
}

/// The names to list for one path, sorted, each with its full path: a
/// folder's entries (those starting with a dot only with `all`), or the
/// path itself if it is not a folder.
fn names_to_list(path: &str, all: bool) -> io::Result<Vec<(String, String)>> {
    let folder = match fs::read_dir(path) {
        Ok(folder) => folder,
        Err(e) if e.raw_os_error() == Some(20) => return Ok(vec![(path.to_string(), path.to_string())]), // ENOTDIR
        Err(e) => return Err(e),
    };
    let mut names: Vec<(String, String)> = folder
        .map_while(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| all || !name.starts_with('.'))
        .map(|name| (format!("{}/{name}", path.trim_end_matches('/')), name))
        .collect();
    names.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(names)
}

/// ls [-l] [-a] [PATH...]: the names in each folder, sorted; -a also
/// shows names that start with a dot; -l shows one long line for each.
pub fn ls(args: &[String]) -> i32 {
    let (long, all) = (has_option(args, 'l'), has_option(args, 'a'));
    let mut paths: Vec<String> = operands(args).into_iter().cloned().collect();
    if paths.is_empty() {
        paths.push(".".to_string());
    }
    let (users, groups) = (names_in("/etc/passwd"), names_in("/etc/group"));
    let mut status = 0;
    for path in &paths {
        let names = match names_to_list(path, all) {
            Ok(names) => names,
            Err(e) => {
                status = complain("ls", path, &e);
                continue;
            }
        };
        if paths.len() > 1 {
            println!("{path}:");
        }
        for (full, name) in names {
            if !long {
                println!("{name}");
                continue;
            }
            match long_line(&full, &name, &users, &groups) {
                Ok(line) => println!("{line}"),
                // Gone since we read the folder: in /proc/self/fd, the
                // handle ls itself had on the folder while reading it.
                Err(e) if e.raw_os_error() == Some(2) => {}
                Err(e) => status = complain("ls", &full, &e),
            }
        }
    }
    status
}

/// mkdir [-p] DIR...: make folders; -p: with any missing folders above
/// them, and no complaint if they are already there.
pub fn mkdir(args: &[String]) -> i32 {
    let parents = has_option(args, 'p');
    let mut status = 0;
    for dir in operands(args) {
        let result = if parents { fs::create_dir_all(dir) } else { fs::create_dir(dir) };
        if let Err(e) = result {
            status = complain("mkdir", dir, &e);
        }
    }
    status
}

/// rm [-r] PATH...: delete files; -r: folders too, with everything in them.
pub fn rm(args: &[String]) -> i32 {
    let recursive = has_option(args, 'r');
    let mut status = 0;
    for path in operands(args) {
        let is_folder = fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
        let result = if is_folder && recursive { fs::remove_dir_all(path) } else { fs::remove_file(path) };
        if let Err(e) = result {
            status = complain("rm", path, &e);
        }
    }
    status
}

/// mount: with no words, list what is mounted (from /proc/mounts).
/// mount [-r] -t TYPE SOURCE DIR: mount it (-r: read-only).
pub fn mount_tool(args: &[String]) -> i32 {
    if args.is_empty() {
        return cat(&["/proc/mounts".to_string()]);
    }
    let mut kind = String::new();
    let mut flags = 0;
    let mut rest = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-t" => kind = words.next().cloned().unwrap_or_default(),
            "-r" => flags |= MS_RDONLY,
            _ => rest.push(word.clone()),
        }
    }
    if rest.len() != 2 || kind.is_empty() {
        eprintln!("mount: usage: mount [-r] -t TYPE SOURCE DIR");
        return 2;
    }
    match mount(&rest[0], &rest[1], &kind, flags) {
        Ok(()) => 0,
        Err(e) => complain("mount", &rest[1], &e),
    }
}

/// umount DIR...: take away what is mounted there.
pub fn umount_tool(args: &[String]) -> i32 {
    let mut status = 0;
    for dir in args {
        if let Err(e) = umount(dir) {
            status = complain("umount", dir, &e);
        }
    }
    status
}

/// The fields of /proc/PID/stat after the name, which is in brackets and
/// may itself hold spaces: state, ppid, pgrp, session, tty_nr, ...
/// Gives the name and those fields.
fn stat_fields(pid: u32) -> Option<(String, Vec<String>)> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let fields = stat[close + 1..].split_whitespace().map(String::from).collect();
    Some((stat[open + 1..close].to_string(), fields))
}

/// The name of a terminal from its device number (tty_nr in
/// /proc/PID/stat), found in /sys/dev/char; "?" for none.
fn terminal_name(number: u32) -> String {
    if number == 0 {
        return "?".to_string();
    }
    let (major, minor) = ((number >> 8) & 0xfff, (number & 0xff) | ((number >> 12) & 0xfff00));
    let uevent = fs::read_to_string(format!("/sys/dev/char/{major}:{minor}/uevent")).unwrap_or_default();
    let name = uevent.lines().find_map(|l| l.strip_prefix("DEVNAME="));
    name.unwrap_or("?").to_string()
}

/// ps [-e]: one line for each process, from /proc: its pid, its parent's
/// pid, its user, its state (R running, S sleeping, Z ended but not
/// collected) and its command line. Kernel threads (children of process 2)
/// are left out, unless -e.
pub fn ps(args: &[String]) -> i32 {
    let everything = has_option(args, 'e');
    let users = names_in("/etc/passwd");
    let mut pids: Vec<u32> = fs::read_dir("/proc")
        .map(|d| d.map_while(Result::ok).filter_map(|e| e.file_name().to_str()?.parse().ok()).collect())
        .unwrap_or_default();
    pids.sort();
    println!("  PID  PPID  PGID TTY      USER  S COMMAND");
    for pid in pids {
        let Some((name, fields)) = stat_fields(pid) else { continue };
        let (state, ppid) = (&fields[0], &fields[1]);
        if !everything && (pid == 2 || ppid == "2") {
            continue;
        }
        let uid = fs::metadata(format!("/proc/{pid}")).map(|m| m.uid()).unwrap_or(0);
        let mut command = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        // The words of the command line are separated by zero bytes.
        while command.last() == Some(&0) {
            command.pop();
        }
        let mut command = String::from_utf8_lossy(&command).replace('\0', " ");
        if command.is_empty() {
            command = format!("[{name}]"); // a kernel thread, or a zombie
        }
        let user = name_of(&users, uid);
        let (group, terminal) = (&fields[2], terminal_name(fields[4].parse().unwrap_or(0)));
        println!("{pid:>5} {ppid:>5} {group:>5} {terminal:<8} {user:<5} {state} {command}");
    }
    0
}

/// A signal given as a number (9) or a name without SIG (KILL).
fn parse_signal(text: &str) -> Option<i32> {
    match text.parse() {
        Ok(number) => Some(number),
        Err(_) => (1..32).find(|&n| signal_name(n) == format!("SIG{text}")),
    }
}

/// kill [-SIGNAL] PID...: send a signal (SIGTERM unless given, as -9 or
/// -KILL) to each process.
pub fn kill_tool(args: &[String]) -> i32 {
    let mut signal = SIGTERM;
    let mut status = 0;
    for word in args {
        if let Some(name) = word.strip_prefix('-') {
            signal = parse_signal(name).unwrap_or(SIGTERM);
            continue;
        }
        match word.parse() {
            Ok(pid) => {
                if let Err(e) = kill(pid, signal) {
                    status = complain("kill", word, &e);
                }
            }
            Err(_) => {
                eprintln!("kill: {word}: not a process number");
                status = 1;
            }
        }
    }
    status
}

/// poweroff and reboot: ask init (process 1) by a signal, SIGTERM or
/// SIGINT, then wait: init ends every other process, this one too.
fn ask_init(signal: i32) -> i32 {
    if let Err(e) = kill(1, signal) {
        return complain("poweroff", "cannot ask init", &e);
    }
    loop {
        sleep(Duration::from_secs(3600));
    }
}

/// sleep SECONDS: wait that long (it may be a fraction, such as 0.5).
pub fn sleep_tool(args: &[String]) -> i32 {
    match args.first().map(|a| a.parse::<f64>()) {
        Some(Ok(seconds)) => {
            sleep(Duration::from_secs_f64(seconds));
            0
        }
        _ => {
            eprintln!("sleep: how many seconds?");
            2
        }
    }
}

/// hostname [NAME]: print the machine's name, or give it a new one.
pub fn hostname(args: &[String]) -> i32 {
    match args.first() {
        Some(name) => match sethostname(name) {
            Ok(()) => 0,
            Err(e) => complain("hostname", name, &e),
        },
        None => cat(&["/proc/sys/kernel/hostname".to_string()]),
    }
}

/// dmesg: print the kernel's own log, read from /dev/kmsg. Each record
/// there is "level,number,microseconds,flags;text"; we print the text.
pub fn dmesg() -> i32 {
    const O_NONBLOCK: i32 = 0o4000; // stop at the end instead of waiting for more
    let mut log = match fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open("/dev/kmsg") {
        Ok(file) => file,
        Err(e) => return complain("dmesg", "/dev/kmsg", &e),
    };
    let mut out = io::stdout().lock();
    let mut record = vec![0u8; 8192];
    // One read gives one record; at the end, the read fails with EAGAIN.
    while let Ok(n) = log.read(&mut record) {
        let text = String::from_utf8_lossy(&record[..n]);
        let first_line = text.lines().next().unwrap_or("");
        if let Some((_, message)) = first_line.split_once(';') {
            let _ = writeln!(out, "{message}");
        }
    }
    0
}

/// id: the user and group this process runs as, from /proc/self/status.
pub fn id() -> i32 {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    // "Uid:" and "Gid:" lines hold four numbers each; the first is the real one.
    let first = |key: &str| -> u32 {
        let line = status.lines().find(|l| l.starts_with(key)).unwrap_or("");
        line.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0)
    };
    let (uid, gid) = (first("Uid:"), first("Gid:"));
    let user = name_of(&names_in("/etc/passwd"), uid);
    let group = name_of(&names_in("/etc/group"), gid);
    println!("uid={uid}({user}) gid={gid}({group})");
    0
}

/// sha512sum [FILE...]: the SHA-512 of each file, or of the input, in hex.
pub fn sha512sum(args: &[String]) -> i32 {
    let mut status = 0;
    if args.is_empty() {
        let mut data = Vec::new();
        let _ = io::stdin().read_to_end(&mut data);
        println!("{}  -", crate::sha512::hex(&crate::sha512::sha512(&data)));
    }
    for name in args {
        match fs::read(name) {
            Ok(data) => println!("{}  {name}", crate::sha512::hex(&crate::sha512::sha512(&data))),
            Err(e) => status = complain("sha512sum", name, &e),
        }
    }
    status
}
