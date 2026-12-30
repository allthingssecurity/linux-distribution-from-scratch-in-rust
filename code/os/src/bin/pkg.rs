//! pkg: install and remove packages, fetched by HTTP from a repository.
//!   pkg update          fetch the index and its signature; keep the index
//!                       only if the signature is good
//!   pkg list            what the index offers, and what is installed
//!   pkg install NAME    fetch the package, check its SHA-512 against the
//!                       index, unpack it into /, and note its files
//!   pkg remove NAME     delete the files noted
//! The repository's address is in /etc/pkg/repo; the public key we trust,
//! in hex, in /etc/pkg/key.pub. The index has one line per package:
//! NAME VERSION SHA512 FILE.
use ghar::sha512::{from_hex, hex, sha512};
use ghar::{ed25519, http, tar};
use std::fs;
use std::os::unix::fs::PermissionsExt;

/// Where pkg keeps the index, and a list of files for each package.
const STORE: &str = "/var/lib/pkg";

/// The repository's address, without a / at the end.
fn repository() -> Result<String, String> {
    let text = fs::read_to_string("/etc/pkg/repo").map_err(|e| format!("/etc/pkg/repo: {e}"))?;
    Ok(text.trim().trim_end_matches('/').to_string())
}

/// Fetch one file of the repository.
fn fetch(file: &str) -> Result<Vec<u8>, String> {
    let url = format!("{}/{file}", repository()?);
    match http::get(&url) {
        Ok((200, body)) => Ok(body),
        Ok((status, _)) => Err(format!("{url}: status {status}")),
        Err(e) => Err(format!("{url}: {e}")),
    }
}

/// The public key we trust, from /etc/pkg/key.pub.
fn trusted_key() -> Result<[u8; 32], String> {
    let text = fs::read_to_string("/etc/pkg/key.pub").map_err(|e| format!("/etc/pkg/key.pub: {e}"))?;
    from_hex(text.trim())
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or("/etc/pkg/key.pub is not a key".to_string())
}

/// pkg update: fetch the index and its signature, and check one with the
/// other and the trusted key.
fn update() -> Result<(), String> {
    let index = fetch("index")?;
    let signature = fetch("index.sig")?;
    let signature: [u8; 64] = from_hex(String::from_utf8_lossy(&signature).trim())
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or("index.sig is not a signature")?;
    if !ed25519::verify(&trusted_key()?, &index, &signature) {
        return Err("the index's signature does not match the key we trust: not using it".to_string());
    }
    fs::create_dir_all(STORE).map_err(|e| e.to_string())?;
    fs::write(format!("{STORE}/index"), &index).map_err(|e| e.to_string())?;
    let count = String::from_utf8_lossy(&index).lines().count();
    let packages = if count == 1 { "1 package".to_string() } else { format!("{count} packages") };
    println!("pkg: the index's signature is good; it lists {packages}");
    Ok(())
}

/// A package's line in the index we kept: version, SHA-512, file name.
fn find(name: &str) -> Result<(String, String, String), String> {
    let index = fs::read_to_string(format!("{STORE}/index")).map_err(|_| "no index yet: pkg update")?;
    for line in index.lines() {
        if let [found, version, hash, file] = line.split_whitespace().collect::<Vec<_>>()[..]
            && found == name
        {
            return Ok((version.to_string(), hash.to_string(), file.to_string()));
        }
    }
    Err(format!("{name}: no such package"))
}

/// Put one entry of a package in its place. A file is written under a
/// new name and then renamed, so that a program never runs half-written.
fn unpack(entry: &tar::Entry, path: &str) -> std::io::Result<()> {
    match &entry.kind {
        tar::Kind::Folder => fs::create_dir_all(path),
        tar::Kind::File => {
            let new = format!("{path}.new");
            fs::write(&new, &entry.data)?;
            fs::set_permissions(&new, fs::Permissions::from_mode(entry.mode))?;
            fs::rename(&new, path)
        }
        tar::Kind::Link(target) => {
            let _ = fs::remove_file(path);
            std::os::unix::fs::symlink(target, path)
        }
    }
}

/// pkg install NAME.
fn install(name: &str) -> Result<(), String> {
    let (version, hash, file) = find(name)?;
    let data = fetch(&file)?;
    if hex(&sha512(&data)) != hash {
        return Err(format!("{file}: its SHA-512 is not the one in the signed index: not installing"));
    }
    let mut files = Vec::new();
    for entry in tar::read(&data)? {
        let path = format!("/{}", entry.name.trim_end_matches('/'));
        if path.split('/').any(|part| part == "..") {
            return Err(format!("{path}: a package may not write outside its folders"));
        }
        unpack(&entry, &path).map_err(|e| format!("{path}: {e}"))?;
        if !matches!(entry.kind, tar::Kind::Folder) {
            files.push(path);
        }
    }
    fs::create_dir_all(format!("{STORE}/installed")).map_err(|e| e.to_string())?;
    let note = format!("{version}\n{}\n", files.join("\n"));
    fs::write(format!("{STORE}/installed/{name}"), note).map_err(|e| e.to_string())?;
    println!("pkg: installed {name} {version}: {} files; its SHA-512 matches the index", files.len());
    Ok(())
}

/// pkg remove NAME: delete the files noted at install.
fn remove(name: &str) -> Result<(), String> {
    let note = format!("{STORE}/installed/{name}");
    let list = fs::read_to_string(&note).map_err(|_| format!("{name} is not installed"))?;
    let removed = list.lines().skip(1).filter(|file| fs::remove_file(file).is_ok()).count();
    fs::remove_file(&note).map_err(|e| e.to_string())?;
    println!("pkg: removed {name}: {removed} files");
    Ok(())
}

/// pkg list.
fn list() -> Result<(), String> {
    let index = fs::read_to_string(format!("{STORE}/index")).map_err(|_| "no index yet: pkg update")?;
    for line in index.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let installed = fs::metadata(format!("{STORE}/installed/{}", fields[0])).is_ok();
        let state = if installed { "installed" } else { "not installed" };
        println!("{:<10} {:<6} {state}", fields[0], fields[1]);
    }
    Ok(())
}

/// Start here: run the command given, and print its error if it fails.
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words[..] {
        ["update"] => update(),
        ["list"] => list(),
        ["install", name] => install(name),
        ["remove", name] => remove(name),
        _ => Err("usage: pkg update | list | install NAME | remove NAME".to_string()),
    };
    if let Err(text) = result {
        eprintln!("pkg: {text}");
        std::process::exit(1);
    }
}
