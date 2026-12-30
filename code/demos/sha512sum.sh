# sha512sum: the machine's sha512sum (our SHA-512) and the Mac's shasum
# give the same hash for the same bytes.
show "printf abc | shasum -a 512"
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ echo -n abc | sha512sum
$ echo -n abc > /tmp/abc
$ sha512sum /tmp/abc /etc/hostname
$ poweroff
END
