# hash: our SHA-512 and SHA-512-crypt (os/src/sha512.rs, shacrypt.rs),
# run on this computer by mkpass: the published test values, then the
# first example of the specification next to OpenSSL's answer.
show mkpass --check
show mkpass "'Hello world!'" saltstring
find_openssl && show openssl passwd -6 -salt saltstring "'Hello world!'"
show mkpass example-pass ashasalt0ashasal
show grep asha root/etc/shadow
