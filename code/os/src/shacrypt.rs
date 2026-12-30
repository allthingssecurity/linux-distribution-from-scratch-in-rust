//! SHA-512-crypt: the "$6$" password hashes of /etc/shadow, as Ulrich
//! Drepper's "Unix crypt using SHA-256 and SHA-512" describes them. The
//! password and a salt are hashed together, then hashed again 5000 times,
//! so that each guess at a password costs whoever guesses 5000 hashes.
use crate::sha512::sha512;

/// The 64 characters of crypt's own base64, in order.
const ALPHABET: &[u8] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// The rounds when none are given: the specification's default.
pub const ROUNDS: u32 = 5000;

/// `bytes` repeated until there are `length` of them.
fn repeat_to(bytes: &[u8], length: usize) -> Vec<u8> {
    bytes.iter().cycle().take(length).copied().collect()
}

/// The first hash, "A" in the specification: of password, salt, and bits
/// of "B" (the hash of password, salt, password), as its steps 1 to 12 say.
fn first_hash(password: &[u8], salt: &[u8]) -> [u8; 64] {
    let b = sha512(&[password, salt, password].concat());
    let mut input = [password, salt, &repeat_to(&b, password.len())].concat();
    // For each bit of the password's length, low bit first: B for a 1, the password for a 0.
    let mut length = password.len();
    while length > 0 {
        input.extend_from_slice(if length & 1 == 1 { &b } else { password });
        length >>= 1;
    }
    sha512(&input)
}

/// The rounds (steps 13 to 21): each one hashes the last result with the
/// password-derived "P" and the salt-derived "S", in an order that the
/// round's number decides.
fn rounds(password: &[u8], salt: &[u8], first: [u8; 64], count: u32) -> [u8; 64] {
    let p = repeat_to(&sha512(&password.repeat(password.len())), password.len());
    let s = repeat_to(&sha512(&salt.repeat(16 + first[0] as usize)), salt.len());
    let mut c = first;
    for i in 0..count {
        let mut input = Vec::with_capacity(256);
        input.extend_from_slice(if i % 2 == 1 { &p } else { &c });
        if i % 3 != 0 {
            input.extend_from_slice(&s);
        }
        if i % 7 != 0 {
            input.extend_from_slice(&p);
        }
        input.extend_from_slice(if i % 2 == 1 { &c } else { &p });
        c = sha512(&input);
    }
    c
}

/// The 64 bytes as 86 characters of crypt's base64 (step 22): three bytes
/// at a time, in the specification's shuffled order, six bits per
/// character, the lowest bits first.
fn encode(hash: &[u8; 64]) -> String {
    let mut text = String::new();
    let mut put = |high: u8, middle: u8, low: u8, characters: usize| {
        let mut bits = (high as u32) << 16 | (middle as u32) << 8 | low as u32;
        for _ in 0..characters {
            text.push(ALPHABET[(bits & 63) as usize] as char);
            bits >>= 6;
        }
    };
    let mut i = 0;
    for _ in 0..21 {
        put(hash[i], hash[(i + 21) % 63], hash[(i + 42) % 63], 4); // bytes 0 21 42, 22 43 1, ...
        i = (i + 22) % 63;
    }
    put(0, 0, hash[63], 2);
    text
}

/// The whole "$6$salt$hash" for a password. The salt is cut to 16
/// characters. Rounds, if given, are kept between 1000 and 999999999 and
/// written into the result: "$6$rounds=N$salt$hash".
pub fn sha512_crypt(password: &str, salt: &str, count: Option<u32>) -> String {
    let salt = &salt[..salt.len().min(16)];
    let first = first_hash(password.as_bytes(), salt.as_bytes());
    let rounds_part = match count {
        Some(count) => format!("rounds={}$", count.clamp(1000, 999_999_999)),
        None => String::new(),
    };
    let count = count.unwrap_or(ROUNDS).clamp(1000, 999_999_999);
    let last = rounds(password.as_bytes(), salt.as_bytes(), first, count);
    format!("$6${rounds_part}{salt}${}", encode(&last))
}

/// Check a password against a stored "$6$..." hash: hash it the same way,
/// with the same salt and rounds, and compare.
pub fn check(password: &str, stored: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() < 4 || parts[1] != "6" {
        return false;
    }
    let (count, salt) = match parts[2].strip_prefix("rounds=") {
        Some(number) => (number.parse().ok(), parts[3]),
        None => (None, parts[2]),
    };
    let ours = sha512_crypt(password, salt, count);
    // Look at every byte, however soon they differ, so that the time taken
    // does not tell a guesser how much of a guess was right.
    let differences = ours.bytes().zip(stored.bytes()).fold(0, |sum, (x, y)| sum | (x ^ y));
    ours.len() == stored.len() && differences == 0
}
