# dhcp: net dhcp eth0 does what chapter 7 did by hand, with the settings
# that QEMU's DHCP server gives.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ net -v dhcp eth0
$ net routes
$ cat /etc/resolv.conf
$ poweroff
END
