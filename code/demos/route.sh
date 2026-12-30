# route: the kernel's routing table, read from /proc/net/route, before and
# after net adds the default route.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ net up eth0
$ net addr eth0 10.0.2.15/24
$ net routes
$ net -v route 10.0.2.2 eth0
$ net routes
$ poweroff
END
