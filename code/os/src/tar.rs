//! The tar format (POSIX "ustar"), enough for packages: files, folders and
//! symbolic links. Each entry is a 512-byte header, then the file's bytes
//! padded to a multiple of 512. Two empty blocks end the archive.

/// What an entry is.
pub enum Kind {
    File,
    Folder,
    Link(String),
}

/// One entry: its path inside the archive, its permissions, and its bytes.
pub struct Entry {
    pub name: String,
    pub mode: u32,
    pub kind: Kind,
    pub data: Vec<u8>,
}

/// Write a number into a header field as octal digits and a zero byte:
/// 8 bytes for the mode 0o644 are "0000644\0".
fn put_octal(field: &mut [u8], value: u64) {
    let digits = field.len() - 1;
    field[..digits].copy_from_slice(format!("{value:0digits$o}").as_bytes());
}

/// The header of one entry. Owner and time are left 0, so that the same
/// files always give the same archive.
fn header(entry: &Entry, size: usize) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..entry.name.len()].copy_from_slice(entry.name.as_bytes()); // the name, bytes 0 to 99
    put_octal(&mut h[100..108], entry.mode as u64);
    put_octal(&mut h[108..116], 0); // owner
    put_octal(&mut h[116..124], 0); // group
    put_octal(&mut h[124..136], size as u64);
    put_octal(&mut h[136..148], 0); // time of the last change
    h[156] = match &entry.kind {
        Kind::File => b'0',
        Kind::Folder => b'5',
        Kind::Link(target) => {
            h[157..157 + target.len()].copy_from_slice(target.as_bytes());
            b'2'
        }
    };
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    // The checksum: the sum of the header's bytes, counting its own field as spaces.
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|&b| b as u32).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

/// The archive of `entries`. Names must be shorter than 100 bytes.
pub fn write(entries: &[Entry]) -> Vec<u8> {
    let mut archive = Vec::new();
    for entry in entries {
        assert!(entry.name.len() < 100, "a name too long for this tar: {}", entry.name);
        let size = if let Kind::File = entry.kind { entry.data.len() } else { 0 };
        archive.extend_from_slice(&header(entry, size));
        archive.extend_from_slice(&entry.data[..size]);
        archive.resize(archive.len().div_ceil(512) * 512, 0);
    }
    archive.extend_from_slice(&[0u8; 1024]);
    archive
}

/// A text field: up to its first zero byte.
fn text_field(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// A number field, in octal.
fn octal_field(field: &[u8]) -> u64 {
    u64::from_str_radix(text_field(field).trim(), 8).unwrap_or(0)
}

/// Read an archive into its entries.
pub fn read(mut archive: &[u8]) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    while archive.len() >= 512 && archive[..512].iter().any(|&b| b != 0) {
        let h = &archive[..512];
        let sum: u64 =
            h.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { 32 } else { b as u64 }).sum();
        if sum != octal_field(&h[148..156]) {
            return Err("a tar header with a wrong checksum".to_string());
        }
        let name = text_field(&h[0..100]);
        let size = octal_field(&h[124..136]) as usize;
        let kind = match h[156] {
            b'0' | 0 => Kind::File,
            b'5' => Kind::Folder,
            b'2' => Kind::Link(text_field(&h[157..257])),
            other => return Err(format!("{name}: tar entries of type {} are not known here", other as char)),
        };
        let padded = size.div_ceil(512) * 512;
        let data = archive.get(512..512 + size).ok_or("the archive is cut short")?.to_vec();
        entries.push(Entry { name, mode: octal_field(&h[100..108]) as u32, kind, data });
        archive = archive.get(512 + padded..).unwrap_or(&[]);
    }
    Ok(entries)
}
