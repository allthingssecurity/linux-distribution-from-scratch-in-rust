//! pack: write a folder as a cpio archive in the "newc" form: the boxes the
//! kernel unpacks into memory when it starts (the initramfs).
//!   pack DIR OUT.cpio [--owner PATH:UID:GID]...   write the archive
//!   pack --list FILE.cpio                          what is in it, entry by entry
//!   pack --header FILE.cpio NAME                   one entry's header, field by field
//! Every entry is owned by root (uid 0, gid 0) unless --owner says otherwise,
//! and has the time 0, so the same folder always gives the same bytes.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::exit;

/// The names of the 13 numbers in a header, after the 6-character magic.
const FIELDS: [&str; 13] = [
    "ino",
    "mode",
    "uid",
    "gid",
    "nlink",
    "mtime",
    "filesize",
    "devmajor",
    "devminor",
    "rdevmajor",
    "rdevminor",
    "namesize",
    "check",
];

/// One entry's header: "070701", then 13 numbers, each as 8 hex digits.
/// 6 + 13 x 8 = 110 bytes.
fn header(numbers: [u32; 13]) -> String {
    let mut text = String::from("070701");
    for n in numbers {
        text += &format!("{n:08x}");
    }
    text
}

/// Add zero bytes until the archive's length is a multiple of 4.
fn pad(archive: &mut Vec<u8>) {
    while !archive.len().is_multiple_of(4) {
        archive.push(0);
    }
}

/// Add one entry: header, name, a zero byte, padding, the data, padding.
fn add_entry(archive: &mut Vec<u8>, ino: u32, name: &str, mode: u32, owner: (u32, u32), data: &[u8]) {
    let nlink = if mode & 0o170000 == 0o040000 { 2 } else { 1 }; // a folder has 2 names: its own and "."
    let namesize = name.len() as u32 + 1; // with the zero byte
    let numbers = [ino, mode, owner.0, owner.1, nlink, 0, data.len() as u32, 0, 0, 0, 0, namesize, 0];
    archive.extend_from_slice(header(numbers).as_bytes());
    archive.extend_from_slice(name.as_bytes());
    archive.push(0);
    pad(archive);
    archive.extend_from_slice(data);
    pad(archive);
}

/// Add everything in the folder `root/rel`, sorted by name, folders first
/// and then what is inside them (the kernel needs a folder before its files).
fn add_folder(archive: &mut Vec<u8>, count: &mut u32, root: &Path, rel: &str, owners: &[(String, u32, u32)]) {
    let mut names: Vec<String> = fs::read_dir(root.join(rel))
        .unwrap_or_else(|e| fail(&format!("{}: {e}", root.join(rel).display())))
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let full = root.join(&path);
        let meta = fs::symlink_metadata(&full).unwrap();
        let owner = owners.iter().find(|o| o.0 == path).map(|o| (o.1, o.2)).unwrap_or((0, 0));
        let permissions = meta.permissions().mode() & 0o7777;
        *count += 1;
        if meta.is_symlink() {
            let target = fs::read_link(&full).unwrap();
            add_entry(archive, *count, &path, 0o120777, owner, target.to_string_lossy().as_bytes());
        } else if meta.is_dir() {
            add_entry(archive, *count, &path, 0o040000 | permissions, owner, &[]);
            add_folder(archive, count, root, &path, owners);
        } else {
            add_entry(archive, *count, &path, 0o100000 | permissions, owner, &fs::read(&full).unwrap());
        }
    }
}

/// One entry read back from an archive: where it starts, its 13 numbers, its name.
struct Entry {
    offset: usize,
    numbers: [u32; 13],
    name: String,
}

/// Read every entry of an archive, up to and with TRAILER!!!.
fn read_entries(archive: &[u8]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 110 <= archive.len() {
        let text = String::from_utf8_lossy(&archive[at..at + 110]).to_string();
        if !text.starts_with("070701") {
            fail(&format!("no 070701 at byte {at}: not a newc archive"));
        }
        let mut numbers = [0u32; 13];
        for (i, n) in numbers.iter_mut().enumerate() {
            *n = u32::from_str_radix(&text[6 + i * 8..14 + i * 8], 16).unwrap_or(0);
        }
        let name_len = numbers[11] as usize - 1;
        let name = String::from_utf8_lossy(&archive[at + 110..at + 110 + name_len]).to_string();
        let data_start = (at + 110 + name_len + 1).div_ceil(4) * 4;
        entries.push(Entry { offset: at, numbers, name: name.clone() });
        if name == "TRAILER!!!" {
            break;
        }
        at = (data_start + numbers[6] as usize).div_ceil(4) * 4;
    }
    entries
}

/// pack --list: one line per entry.
fn list(file: &str) {
    let archive = fs::read(file).unwrap_or_else(|e| fail(&format!("{file}: {e}")));
    println!("{:>8}  {:<6}  {:>4}  {:>4}  {:>8}  name", "at byte", "mode", "uid", "gid", "size");
    for e in read_entries(&archive) {
        let (mode, uid, gid, size) = (e.numbers[1], e.numbers[2], e.numbers[3], e.numbers[6]);
        println!("{:>8}  {mode:06o}  {uid:>4}  {gid:>4}  {size:>8}  {}", e.offset, e.name);
    }
}

/// pack --header: the 110 bytes of one entry's header, field by field.
fn show_header(file: &str, name: &str) {
    let archive = fs::read(file).unwrap_or_else(|e| fail(&format!("{file}: {e}")));
    let entries = read_entries(&archive);
    let Some(e) = entries.iter().find(|e| e.name == name) else {
        fail(&format!("no entry {name} in {file}"))
    };
    println!("the header of {name}, bytes {} to {} of {file}:", e.offset, e.offset + 109);
    println!("  070701    magic     the newc form");
    for (field, n) in FIELDS.iter().zip(e.numbers) {
        let meaning = match *field {
            "mode" => format!("{n:o} in octal"),
            "namesize" => format!("{n}: {name:?} and a zero byte"),
            _ => n.to_string(),
        };
        println!("  {n:08x}  {field:<9} {meaning}");
    }
}

/// Print an error and stop.
fn fail(text: &str) -> ! {
    eprintln!("pack: {text}");
    exit(1);
}

/// Start here: pack a folder into an archive, or list an archive (--list).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--list") if args.len() == 2 => return list(&args[1]),
        Some("--header") if args.len() == 3 => return show_header(&args[1], &args[2]),
        _ if args.len() >= 2 => {}
        _ => fail("usage: pack DIR OUT.cpio [--owner PATH:UID:GID]... | --list FILE | --header FILE NAME"),
    }
    let mut owners = Vec::new();
    for pair in args[2..].chunks(2) {
        let fields: Vec<&str> = pair.get(1).map(|s| s.split(':').collect()).unwrap_or_default();
        if pair[0] != "--owner" || fields.len() != 3 {
            fail("--owner wants PATH:UID:GID");
        }
        let path = fields[0].trim_matches('/').to_string();
        owners.push((path, fields[1].parse().unwrap_or(0), fields[2].parse().unwrap_or(0)));
    }
    let mut archive = Vec::new();
    let mut count = 0;
    add_folder(&mut archive, &mut count, Path::new(&args[0]), "", &owners);
    // The last entry, TRAILER!!!, says "that's all".
    add_entry(&mut archive, 0, "TRAILER!!!", 0, (0, 0), &[]);
    fs::write(&args[1], &archive).unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
    let entries = if count == 1 { "entry" } else { "entries" };
    println!("pack: {count} {entries} and the trailer, {} bytes", archive.len());
}
