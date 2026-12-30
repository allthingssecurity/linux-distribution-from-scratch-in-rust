# cable: the kernel has found the network card and named it eth0, but it
# is down, and nothing has given it an address.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ ls /sys/class/net
$ cat /sys/class/net/eth0/address
$ cat /sys/class/net/eth0/operstate
$ poweroff
END
