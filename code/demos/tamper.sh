# tamper: one byte of the package is changed on this computer (the first
# byte of the program greet, after three 512-byte headers): pkg refuses
# to install it. Then, with the package put right, one byte of
# the index: pkg refuses the index.
make_repo
make_root
start_list "net dhcp eth0" "respawn sh"
start_server build/repo
show "printf X | dd of=build/repo/greet-1.0.tar bs=1 seek=1536 conv=notrunc 2>/dev/null"
machine <<'END'
expect / # 
$ pkg update
$ pkg install greet
$ poweroff
END
make_repo
show "printf 1 | dd of=build/repo/index bs=1 seek=8 conv=notrunc 2>/dev/null"
show "cut -d' ' -f1,2 build/repo/index"
machine <<'END'
expect / # 
$ pkg update
$ poweroff
END
