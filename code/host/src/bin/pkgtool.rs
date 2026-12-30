//! pkgtool: the publisher's side of pkg, run on this computer.
//!   pkgtool keygen DIR                    a new key: DIR/key.sec (secret) and DIR/key.pub
//!   pkgtool build NAME VERSION ROOT REPO  REPO/NAME-VERSION.tar from the folder ROOT
//!   pkgtool index REPO KEY.sec            REPO/index, and REPO/index.sig signed with the key
//!   pkgtool sign FILE KEY.sec OUT         a signature of FILE, as 64 bytes, in OUT
//!   pkgtool check                         compare Ed25519 with RFC 8032's test values
//! It uses the machine's own code: os/src/sha512.rs, ed25519.rs and tar.rs.
#[allow(dead_code)]
#[path = "../../../os/src/ed25519.rs"]
mod ed25519;
#[allow(dead_code)]
#[path = "../../../os/src/sha512.rs"]
mod sha512;
#[allow(dead_code)]
#[path = "../../../os/src/tar.rs"]
mod tar;
use sha512::{from_hex, hex};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// RFC 8032, section 7.1, tests 1 to 3: secret seed, public key, message,
/// signature, all in hex.
const TESTS: [(&str, &str, &str, &str); 3] = [
    (
        "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        "",
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    ),
    (
        "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
        "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
        "72",
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
    ),
    (
        "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
        "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
        "af82",
        "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
    ),
];

/// Print a message and stop.
fn fail(text: &str) -> ! {
    eprintln!("pkgtool: {text}");
    std::process::exit(1);
}

/// Read a file, or stop with a message.
fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())))
}

/// Write a file, or stop with a message.
fn write(path: &Path, data: &[u8]) {
    fs::write(path, data).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));
}

/// The secret seed from a key.sec file (64 hex digits).
fn read_secret(path: &Path) -> [u8; 32] {
    let text = String::from_utf8_lossy(&read(path)).trim().to_string();
    from_hex(&text).and_then(|bytes| bytes.try_into().ok()).unwrap_or_else(|| fail("not a secret key"))
}

/// keygen: 32 random bytes from the kernel are the secret; the public key
/// is made from them.
fn keygen(folder: &Path) {
    let mut seed = [0u8; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut seed))
        .unwrap_or_else(|e| fail(&e.to_string()));
    let _ = fs::create_dir_all(folder);
    let secret = folder.join("key.sec");
    write(&secret, (hex(&seed) + "\n").as_bytes());
    let _ = fs::set_permissions(&secret, fs::Permissions::from_mode(0o600));
    write(&folder.join("key.pub"), (hex(&ed25519::public_key(&seed)) + "\n").as_bytes());
    println!("pkgtool: a new key: {} (keep it secret) and key.pub", secret.display());
}

/// The entries for every file under ROOT, sorted, so that the same folder
/// gives the same archive.
fn collect(root: &Path, inside: &str, entries: &mut Vec<tar::Entry>) {
    let folder = root.join(inside);
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", folder.display())))
        .map_while(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let name = if inside.is_empty() { name } else { format!("{inside}/{name}") };
        let path = root.join(&name);
        let meta = fs::symlink_metadata(&path).unwrap_or_else(|e| fail(&e.to_string()));
        let mode = meta.permissions().mode() & 0o7777;
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path).unwrap_or_default().to_string_lossy().into_owned();
            entries.push(tar::Entry { name, mode: 0o777, kind: tar::Kind::Link(target), data: Vec::new() });
        } else if meta.is_dir() {
            entries.push(tar::Entry {
                name: format!("{name}/"),
                mode,
                kind: tar::Kind::Folder,
                data: Vec::new(),
            });
            collect(root, &name, entries);
        } else {
            entries.push(tar::Entry { data: read(&path), name, mode, kind: tar::Kind::File });
        }
    }
}

/// build: one package, a tar of the folder ROOT.
fn build(name: &str, version: &str, root: &Path, repo: &Path) {
    let mut entries = Vec::new();
    collect(root, "", &mut entries);
    let archive = tar::write(&entries);
    let file = format!("{name}-{version}.tar");
    let _ = fs::create_dir_all(repo);
    write(&repo.join(&file), &archive);
    println!("pkgtool: {file}: {} entries, {} bytes", entries.len(), archive.len());
}

/// index: a line for each package in REPO, and the index's signature.
fn index(repo: &Path, secret: &Path) {
    let seed = read_secret(secret);
    let mut files: Vec<String> = fs::read_dir(repo)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", repo.display())))
        .map_while(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tar"))
        .collect();
    files.sort();
    let mut text = String::new();
    for file in &files {
        let (name, version) = file.trim_end_matches(".tar").rsplit_once('-').unwrap_or_else(|| fail(file));
        let hash = hex(&sha512::sha512(&read(&repo.join(file))));
        text += &format!("{name} {version} {hash} {file}\n");
    }
    write(&repo.join("index"), text.as_bytes());
    write(&repo.join("index.sig"), (hex(&ed25519::sign(&seed, text.as_bytes())) + "\n").as_bytes());
    let packages =
        if files.len() == 1 { "1 package".to_string() } else { format!("{} packages", files.len()) };
    println!("pkgtool: index of {packages}, signed: index.sig");
}

/// check: each RFC 8032 test: the public key, the signature, and that
/// verify says yes, and no once one bit of the signature is changed.
fn check() -> bool {
    let mut all = true;
    for (number, (secret, public, message, signature)) in TESTS.iter().enumerate() {
        let seed: [u8; 32] = from_hex(secret).unwrap().try_into().unwrap();
        let message = from_hex(message).unwrap();
        let mut ours = ed25519::sign(&seed, &message);
        let key = ed25519::public_key(&seed);
        let results = [
            ("public key", hex(&key) == *public),
            ("signature", hex(&ours) == *signature),
            ("verify says yes", ed25519::verify(&key, &message, &ours)),
            ("verify says no to a changed signature", {
                ours[10] ^= 1;
                !ed25519::verify(&key, &message, &ours)
            }),
        ];
        for (what, ok) in results {
            println!("{} test {}: {what}", if ok { "ok  " } else { "FAIL" }, number + 1);
            all &= ok;
        }
    }
    all
}

/// Start here: run the command given (keygen, build, index, check).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["keygen", folder] => keygen(Path::new(folder)),
        ["build", name, version, root, repo] => build(name, version, Path::new(root), Path::new(repo)),
        ["index", repo, secret] => index(Path::new(repo), Path::new(secret)),
        ["sign", file, secret, out] => {
            let signature = ed25519::sign(&read_secret(Path::new(secret)), &read(Path::new(file)));
            write(Path::new(out), &signature);
        }
        ["check"] => {
            if !check() {
                std::process::exit(1);
            }
        }
        _ => fail(
            "usage: pkgtool keygen DIR | build NAME VERSION ROOT REPO | index REPO KEY.sec | sign FILE KEY.sec OUT | check",
        ),
    }
}
