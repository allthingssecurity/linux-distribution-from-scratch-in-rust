# link: net -v up eth0 sends one RTM_NEWLINK message and prints it, and
# the kernel's answer: an ack with error 0. Then lo, the loopback.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ cat /sys/class/net/eth0/operstate
$ net -v up eth0
$ cat /sys/class/net/eth0/operstate
$ net up lo
$ poweroff
END
