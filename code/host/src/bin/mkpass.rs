//! mkpass: make a "$6$" password hash for /etc/shadow, on this computer,
//! with the same code the machine uses to check it (os/src/shacrypt.rs).
//!   mkpass PASSWORD SALT [ROUNDS]
//!   mkpass --check      compare SHA-512 and SHA-512-crypt with the
//!                       published test values
#[allow(dead_code)]
#[path = "../../../os/src/sha512.rs"]
mod sha512;
#[allow(dead_code)]
#[path = "../../../os/src/shacrypt.rs"]
mod shacrypt;

/// FIPS 180-4's examples: a message, and its SHA-512 in hex.
const SHA512_TESTS: [(&str, &str); 3] = [
    (
        "abc",
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
    ),
    (
        "",
        "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
    ),
    (
        "abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
        "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909",
    ),
];

/// The examples at the end of Drepper's specification: password, salt,
/// rounds, and the hash that should come out.
const CRYPT_TESTS: [(&str, &str, Option<u32>, &str); 7] = [
    (
        "Hello world!",
        "saltstring",
        None,
        "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1",
    ),
    (
        "Hello world!",
        "saltstringsaltstring",
        Some(10000),
        "$6$rounds=10000$saltstringsaltst$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v.",
    ),
    (
        "This is just a test",
        "toolongsaltstring",
        Some(5000),
        "$6$rounds=5000$toolongsaltstrin$lQ8jolhgVRVhY4b5pZKaysCLi0QBxGoNeKQzQ3glMhwllF7oGDZxUhx1yxdYcz/e1JSbq3y6JMxxl8audkUEm0",
    ),
    (
        "a very much longer text to encrypt.  This one even stretches over morethan one line.",
        "anotherlongsaltstring",
        Some(1400),
        "$6$rounds=1400$anotherlongsalts$POfYwTEok97VWcjxIiSOjiykti.o/pQs.wPvMxQ6Fm7I6IoYN3CmLs66x9t0oSwbtEW7o7UmJEiDwGqd8p4ur1",
    ),
    (
        "we have a short salt string but not a short password",
        "short",
        Some(77777),
        "$6$rounds=77777$short$WuQyW2YR.hBNpjjRhpYD/ifIw05xdfeEyQoMxIXbkvr0gge1a1x3yRULJ5CCaUeOxFmtlcGZelFl5CxtgfiAc0",
    ),
    (
        "a short string",
        "asaltof16chars..",
        Some(123456),
        "$6$rounds=123456$asaltof16chars..$BtCwjqMJGx5hrJhZywWvt0RLE8uZ4oPwcelCjmw2kSYu.Ec6ycULevoBK25fs2xXgMNrCzIMVcgEJAstJeonj1",
    ),
    (
        "the minimum number is still observed",
        "roundstoolow",
        Some(10),
        "$6$rounds=1000$roundstoolow$kUMsbe306n21p9R.FRkW3IGn.S9NPN0x50YhH1xhLsPuWGsUSklZt58jaTfF4ZEQpyUNGc0dqbpBYYBaHHrsX.",
    ),
];

/// Run every test; print one line each. Gives true if all passed.
fn check_all() -> bool {
    let mut all = true;
    for (message, want) in SHA512_TESTS {
        let ok = sha512::hex(&sha512::sha512(message.as_bytes())) == want;
        println!("{} SHA-512 of {} bytes", if ok { "ok  " } else { "FAIL" }, message.len());
        all &= ok;
    }
    for (password, salt, rounds, want) in CRYPT_TESTS {
        let ok = shacrypt::sha512_crypt(password, salt, rounds) == want;
        let rounds = rounds.map(|r| r.to_string()).unwrap_or("default".to_string());
        println!("{} SHA-512-crypt, salt {salt}, rounds {rounds}", if ok { "ok  " } else { "FAIL" });
        all &= ok;
    }
    all
}

/// Start here: `mkpass PASSWORD SALT` prints the shadow file's line for it;
/// `mkpass --check` checks our code against published test values.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--check" => {
            if !check_all() {
                std::process::exit(1);
            }
        }
        [password, salt] => println!("{}", shacrypt::sha512_crypt(password, salt, None)),
        [password, salt, rounds] => {
            let rounds = rounds.parse().unwrap_or_else(|_| panic!("ROUNDS is a number"));
            println!("{}", shacrypt::sha512_crypt(password, salt, Some(rounds)));
        }
        _ => {
            eprintln!("usage: mkpass PASSWORD SALT [ROUNDS] | mkpass --check");
            std::process::exit(2);
        }
    }
}
