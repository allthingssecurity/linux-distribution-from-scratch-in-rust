# fd: the shell opens out and hands it to ls as its output (file
# descriptor 1); ls itself never opens it.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ ls -l /proc/self/fd > out
$ cat out
$ poweroff
END
