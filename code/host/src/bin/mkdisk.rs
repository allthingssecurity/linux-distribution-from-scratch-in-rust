//! mkdisk: write a disk image holding an ext2 file system, with the files
//! of a folder in it.
//!   mkdisk DIR OUT.img SIZE_MIB [--label NAME] [--owner PATH:UID:GID]...
//! The image has one block group: 4 KiB blocks, at most 128 MiB. Every file
//! belongs to root (user 0, group 0) unless --owner says otherwise, and
//! every time in it is 0, so the same folder always gives the same bytes.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::exit;

/// The size of a block, the unit the disk is shared out in.
const BLOCK: usize = 4096;
/// The size of an inode, the record that describes one file.
const INODE_SIZE: usize = 128;
/// Inode 2 is the root folder; 1 to 10 are kept for the file system's own
/// use, and 11 is the first one for files: we give it to lost+found.
const ROOT: u32 = 2;
const LOST_FOUND: u32 = 11;
/// Where things are, in blocks: the superblock is in block 0 (at byte
/// 1024), the group descriptor in block 1, then the two bitmaps, then the
/// inode table.
const BLOCK_BITMAP: usize = 2;
const INODE_BITMAP: usize = 3;
const INODE_TABLE: usize = 4;

/// What a file holds: a folder's entries (name and inode), a file's bytes,
/// or the path a symbolic link points to.
enum Kind {
    Folder(Vec<(String, u32)>),
    File(Vec<u8>),
    Link(String),
}

/// One file of the tree, as its inode will describe it.
struct Node {
    kind: Kind,
    mode: u16,
    uid: u32,
    gid: u32,
    links: u16,
}

/// The image being written, and the next block that is free.
struct Disk {
    bytes: Vec<u8>,
    next_block: usize,
    blocks: usize,
}

impl Disk {
    /// Write a 16-bit or 32-bit number at byte `at`, the low byte first
    /// (ext2 is little-endian).
    fn put16(&mut self, at: usize, value: u16) {
        self.bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn put32(&mut self, at: usize, value: u32) {
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Take the next free block.
    fn new_block(&mut self) -> u32 {
        if self.next_block >= self.blocks {
            fail("the files do not fit: give a bigger size");
        }
        self.next_block += 1;
        (self.next_block - 1) as u32
    }

    /// Put `data` in new blocks. Gives the inode's 15 block numbers and how
    /// many blocks were used. The first 12 numbers point at data; the 13th
    /// at a block full of more numbers ("indirect"); the 14th at a block of
    /// numbers of such blocks ("double indirect").
    fn store(&mut self, data: &[u8]) -> ([u32; 15], u32) {
        let mut data_blocks = Vec::new();
        for chunk in data.chunks(BLOCK) {
            let block = self.new_block();
            let at = block as usize * BLOCK;
            self.bytes[at..at + chunk.len()].copy_from_slice(chunk);
            data_blocks.push(block);
        }
        let mut used = data_blocks.len() as u32;
        let mut numbers = [0u32; 15];
        for (i, block) in data_blocks.iter().take(12).enumerate() {
            numbers[i] = *block;
        }
        const PER_BLOCK: usize = BLOCK / 4; // block numbers that fit in one block
        let rest: Vec<u32> = data_blocks.iter().skip(12).copied().collect();
        if let Some(first) = rest.chunks(PER_BLOCK).next() {
            numbers[12] = self.number_block(first);
            used += 1;
        }
        let later: Vec<u32> = rest.iter().skip(PER_BLOCK).copied().collect();
        if !later.is_empty() {
            let indirect: Vec<u32> = later.chunks(PER_BLOCK).map(|chunk| self.number_block(chunk)).collect();
            used += indirect.len() as u32 + 1;
            if indirect.len() > PER_BLOCK {
                fail("a file is too big for this writer");
            }
            numbers[13] = self.number_block(&indirect);
        }
        (numbers, used)
    }

    /// A new block holding the block numbers `numbers`.
    fn number_block(&mut self, numbers: &[u32]) -> u32 {
        let block = self.new_block();
        for (i, number) in numbers.iter().enumerate() {
            self.put32(block as usize * BLOCK + i * 4, *number);
        }
        block
    }
}

/// A folder's entries as ext2 keeps them: each one is the inode (4 bytes),
/// the entry's length (2), the name's length (1), the kind of file (1),
/// then the name, padded to a multiple of 4. An entry may not cross into
/// the next block: the last entry in a block is stretched to its end.
fn folder_bytes(entries: &[(String, u32, u8)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut block_start = 0;
    let mut last = 0; // where the last entry starts
    for (name, inode, kind) in entries {
        let length = (8 + name.len()).div_ceil(4) * 4;
        if out.len() + length > block_start + BLOCK {
            stretch(&mut out, last, block_start + BLOCK);
            block_start += BLOCK;
        }
        last = out.len();
        out.extend_from_slice(&inode.to_le_bytes());
        out.extend_from_slice(&(length as u16).to_le_bytes());
        out.push(name.len() as u8);
        out.push(*kind);
        out.extend_from_slice(name.as_bytes());
        out.resize(last + length, 0);
    }
    stretch(&mut out, last, block_start + BLOCK);
    out
}

/// Make the entry at `entry` reach to `end`, and fill the gap with zeros.
fn stretch(out: &mut Vec<u8>, entry: usize, end: usize) {
    let length = (end - entry) as u16;
    out[entry + 4..entry + 6].copy_from_slice(&length.to_le_bytes());
    out.resize(end, 0);
}

/// Read the folder `path` into `nodes`, as the folder with inode `me`.
/// `name` is its path inside the image, for --owner. Names are sorted, so
/// every run gives the same inode numbers.
fn read_folder(
    path: &Path,
    name: &str,
    me: u32,
    nodes: &mut Vec<Option<Node>>,
    owners: &[(String, u32, u32)],
) {
    let mut names: Vec<String> = match fs::read_dir(path) {
        Ok(folder) => {
            folder.map_while(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
        }
        Err(e) => fail(&format!("{}: {e}", path.display())),
    };
    names.sort();
    let mut entries = Vec::new();
    let mut subfolders = 0;
    for child_name in names {
        let child_path = path.join(&child_name);
        let inside = if name.is_empty() { child_name.clone() } else { format!("{name}/{child_name}") };
        let (uid, gid) = owner_of(owners, &inside);
        let node = read_node(&child_path, uid, gid);
        let child = nodes.len() as u32;
        entries.push((child_name, child));
        let is_folder = matches!(node.kind, Kind::Folder(_));
        nodes.push(Some(node));
        if is_folder {
            subfolders += 1;
            read_folder(&child_path, &inside, child, nodes, owners);
        }
    }
    // A folder has a link from its parent, its own ".", and the ".." of each folder in it.
    let folder = nodes[me as usize].as_mut().unwrap();
    folder.links = 2 + subfolders;
    folder.kind = Kind::Folder(entries);
}

/// One file, folder or link of the tree, as a node. (A folder's entries
/// are filled in by read_folder.) The mode is the kind of file in the top
/// bits, then the permissions.
fn read_node(path: &Path, uid: u32, gid: u32) -> Node {
    let meta = fs::symlink_metadata(path).unwrap_or_else(|e| fail(&e.to_string()));
    let permissions = (meta.permissions().mode() & 0o7777) as u16;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path).unwrap_or_default().to_string_lossy().into_owned();
        Node { kind: Kind::Link(target), mode: 0o120777, uid, gid, links: 1 }
    } else if meta.is_dir() {
        Node { kind: Kind::Folder(Vec::new()), mode: 0o040000 | permissions, uid, gid, links: 2 }
    } else {
        let data = fs::read(path).unwrap_or_else(|e| fail(&e.to_string()));
        Node { kind: Kind::File(data), mode: 0o100000 | permissions, uid, gid, links: 1 }
    }
}

/// The owner of a path inside the image: from --owner, else root.
fn owner_of(owners: &[(String, u32, u32)], inside: &str) -> (u32, u32) {
    owners.iter().find(|o| o.0 == inside).map(|o| (o.1, o.2)).unwrap_or((0, 0))
}

/// The kind of file as a folder entry names it: 1 file, 2 folder, 7 link.
fn entry_kind(node: &Node) -> u8 {
    match node.kind {
        Kind::File(_) => 1,
        Kind::Folder(_) => 2,
        Kind::Link(_) => 7,
    }
}

/// Write a node's data: a file's bytes, a folder's entries, or a link's
/// target. Gives the inode's 15 block numbers, the blocks used, and the size.
fn write_data(
    disk: &mut Disk,
    nodes: &[Option<Node>],
    parents: &[u32],
    inode: usize,
) -> ([u32; 15], u32, usize) {
    let node = nodes[inode].as_ref().unwrap();
    let bytes = match &node.kind {
        Kind::File(data) => data.clone(),
        // A short link is kept in the inode itself, where the block numbers go.
        Kind::Link(target) if target.len() < 60 => {
            let mut bytes = target.as_bytes().to_vec();
            bytes.resize(60, 0);
            let numbers =
                std::array::from_fn(|i| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap()));
            return (numbers, 0, target.len());
        }
        Kind::Link(target) => target.as_bytes().to_vec(),
        Kind::Folder(children) => {
            let mut entries = vec![(".".to_string(), inode as u32, 2), ("..".to_string(), parents[inode], 2)];
            for (name, child) in children {
                entries.push((name.clone(), *child, entry_kind(nodes[*child as usize].as_ref().unwrap())));
            }
            folder_bytes(&entries)
        }
    };
    let (numbers, used) = disk.store(&bytes);
    (numbers, used, bytes.len())
}

/// Write the inode `inode`: the (N-1)th record of the inode table, since
/// inode numbers start at 1. Offsets are from the ext2 documentation.
fn write_inode(disk: &mut Disk, inode: usize, node: &Node, numbers: [u32; 15], used: u32, size: usize) {
    let at = INODE_TABLE * BLOCK + (inode - 1) * INODE_SIZE;
    disk.put16(at, node.mode);
    disk.put16(at + 2, node.uid as u16);
    disk.put32(at + 4, size as u32);
    disk.put16(at + 24, node.gid as u16);
    disk.put16(at + 26, node.links);
    disk.put32(at + 28, used * (BLOCK / 512) as u32); // counted in 512-byte sectors
    for (i, number) in numbers.iter().enumerate() {
        disk.put32(at + 40 + i * 4, *number);
    }
    disk.put16(at + 120, (node.uid >> 16) as u16); // the high halves of owner and group
    disk.put16(at + 122, (node.gid >> 16) as u16);
}

/// Write each file's data and its inode. Gives the number of folders.
fn write_files(disk: &mut Disk, nodes: &[Option<Node>], parents: &[u32]) -> u16 {
    let mut folders = 0;
    for inode in 1..nodes.len() {
        let Some(node) = &nodes[inode] else { continue };
        let (numbers, used, size) = write_data(disk, nodes, parents, inode);
        write_inode(disk, inode, node, numbers, used, size);
        folders += matches!(node.kind, Kind::Folder(_)) as u16;
    }
    folders
}

/// Set one bit for each block or inode in use. Bits past the end of the
/// disk (or of the inode table) are set too: those do not exist.
fn write_bitmap(disk: &mut Disk, block: usize, used: usize, total: usize) {
    for bit in 0..BLOCK * 8 {
        if bit < used || bit >= total {
            disk.bytes[block * BLOCK + bit / 8] |= 1 << (bit % 8);
        }
    }
}

/// The superblock, at byte 1024: the numbers that describe the whole file
/// system. Offsets are from the ext2 documentation.
fn write_superblock(disk: &mut Disk, inodes: u32, used_inodes: u32, label: &str) {
    let s = 1024;
    let (blocks, free_blocks) = (disk.blocks as u32, (disk.blocks - disk.next_block) as u32);
    disk.put32(s, inodes);
    disk.put32(s + 4, blocks);
    disk.put32(s + 12, free_blocks);
    disk.put32(s + 16, inodes - used_inodes);
    disk.put32(s + 24, 2); // the block size, as a shift: 1024 << 2 = 4096
    disk.put32(s + 28, 2); // the same for fragments, which nobody uses
    disk.put32(s + 32, (BLOCK * 8) as u32); // blocks per group
    disk.put32(s + 36, (BLOCK * 8) as u32); // fragments per group
    disk.put32(s + 40, inodes); // inodes per group
    disk.put16(s + 54, 0xffff); // mounts before a check is due: never
    disk.put16(s + 56, 0xef53); // the magic number that says "ext2"
    disk.put16(s + 58, 1); // state: clean
    disk.put16(s + 60, 1); // on errors: go on
    disk.put32(s + 76, 1); // revision 1, which has the next two fields
    disk.put32(s + 84, LOST_FOUND); // the first inode for files; those before it are kept back
    disk.put16(s + 88, INODE_SIZE as u16);
    disk.put32(s + 96, 2); // a feature: folder entries carry the kind of file
    // The UUID, the disk's own number, made from the label so that it is
    // the same on every run.
    for i in 0..16 {
        disk.bytes[s + 104 + i] = 0x5a ^ label.as_bytes().get(i).copied().unwrap_or(i as u8);
    }
    let name = &label.as_bytes()[..label.len().min(16)];
    disk.bytes[s + 120..s + 120 + name.len()].copy_from_slice(name);
}

/// The group descriptor, in block 1: where the bitmaps and inode table
/// are, and how many blocks, inodes and folders the group has.
fn write_group(disk: &mut Disk, inodes: u32, used_inodes: u32, folders: u16) {
    let g = BLOCK;
    disk.put32(g, BLOCK_BITMAP as u32);
    disk.put32(g + 4, INODE_BITMAP as u32);
    disk.put32(g + 8, INODE_TABLE as u32);
    disk.put16(g + 12, (disk.blocks - disk.next_block) as u16);
    disk.put16(g + 14, (inodes - used_inodes) as u16);
    disk.put16(g + 16, folders);
}

/// Read the folder into nodes, numbered by inode: 0 (unused) to 10 are
/// empty places, 2 is the root folder, 11 is lost+found, and the files
/// follow. Gives the nodes, and each one's parent folder.
fn read_tree(folder: &Path, owners: &[(String, u32, u32)]) -> (Vec<Option<Node>>, Vec<u32>) {
    let mut nodes: Vec<Option<Node>> = (0..=LOST_FOUND).map(|_| None).collect();
    let (uid, gid) = owner_of(owners, "");
    nodes[ROOT as usize] = Some(Node { kind: Kind::Folder(Vec::new()), mode: 0o040755, uid, gid, links: 2 });
    nodes[LOST_FOUND as usize] =
        Some(Node { kind: Kind::Folder(Vec::new()), mode: 0o040700, uid: 0, gid: 0, links: 2 });
    read_folder(folder, "", ROOT, &mut nodes, owners);
    if let Some(Node { kind: Kind::Folder(entries), links, .. }) = nodes[ROOT as usize].as_mut() {
        entries.insert(0, ("lost+found".to_string(), LOST_FOUND)); // e2fsck wants it there
        *links += 1;
    }
    let mut parents = vec![ROOT; nodes.len()];
    for (inode, node) in nodes.iter().enumerate() {
        if let Some(Node { kind: Kind::Folder(entries), .. }) = node {
            for (_, child) in entries {
                parents[*child as usize] = inode as u32;
            }
        }
    }
    (nodes, parents)
}

/// Print a message and stop.
fn fail(message: &str) -> ! {
    eprintln!("mkdisk: {message}");
    exit(1);
}

/// Read the words after OUT.img SIZE: --label NAME and --owner PATH:UID:GID.
fn read_options(args: &[String]) -> (String, Vec<(String, u32, u32)>) {
    let (mut label, mut owners) = (String::new(), Vec::new());
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let value = words.next().unwrap_or_else(|| fail(&format!("{word} needs a value")));
        match word.as_str() {
            "--label" => label = value.clone(),
            "--owner" => {
                let fields: Vec<&str> = value.split(':').collect();
                let number =
                    |i: usize| fields.get(i).and_then(|f| f.parse().ok()).unwrap_or_else(|| fail(value));
                owners.push((fields[0].trim_matches('/').to_string(), number(1), number(2)));
            }
            _ => fail(&format!("what is {word}?")),
        }
    }
    (label, owners)
}

/// Start here: read the folder, lay out the disk, write it to the file.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        fail("usage: mkdisk DIR OUT.img SIZE_MIB [--label NAME] [--owner PATH:UID:GID]...");
    }
    let size: usize = args[3].parse().unwrap_or_else(|_| fail("SIZE_MIB is a number"));
    let (label, owners) = read_options(&args[4..]);
    let blocks = size * 1024 * 1024 / BLOCK;
    if blocks > BLOCK * 8 {
        fail("one block group holds at most 128 MiB"); // one bitmap block: 32768 blocks
    }
    let (nodes, parents) = read_tree(Path::new(&args[1]), &owners);
    // Room for twice the inodes we use, in whole blocks of the inode table.
    let used_inodes = nodes.len() as u32 - 1;
    let per_block = (BLOCK / INODE_SIZE) as u32;
    let inodes = (used_inodes * 2).max(256).div_ceil(per_block) * per_block;
    let table_blocks = (inodes as usize * INODE_SIZE).div_ceil(BLOCK);
    let mut disk = Disk { bytes: vec![0; blocks * BLOCK], next_block: INODE_TABLE + table_blocks, blocks };
    let folders = write_files(&mut disk, &nodes, &parents);
    let used_blocks = disk.next_block;
    write_bitmap(&mut disk, BLOCK_BITMAP, used_blocks, blocks);
    write_bitmap(&mut disk, INODE_BITMAP, used_inodes as usize, inodes as usize);
    write_group(&mut disk, inodes, used_inodes, folders);
    write_superblock(&mut disk, inodes, used_inodes, &label);
    if let Err(e) = fs::write(&args[2], &disk.bytes) {
        fail(&format!("{}: {e}", args[2]));
    }
    println!(
        "mkdisk: {}: {blocks} blocks of 4 KiB, {used_blocks} used; {inodes} inodes, {used_inodes} used",
        args[2]
    );
}
