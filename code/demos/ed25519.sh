# ed25519: our Ed25519 (os/src/ed25519.rs), run on this computer by
# pkgtool: RFC 8032's test values; then a new OpenSSL key, its secret
# taken out (the last 32 bytes of its DER form), and one message signed
# by both. Ed25519 signatures are the same for the same key and message.
show pkgtool check
find_openssl
quietly rm -f build/openssl.*
printf 'a message to sign\n' > build/message
show openssl genpkey -algorithm ed25519 -out build/openssl.pem
show "openssl pkey -in build/openssl.pem -outform DER | tail -c 32 | xxd -p -c 32 > build/openssl.sec"
show openssl pkeyutl -sign -rawin -inkey build/openssl.pem -in build/message -out build/openssl.sig
show pkgtool sign build/message build/openssl.sec build/ours.sig
show "cmp build/openssl.sig build/ours.sig && echo the same 64 bytes"
