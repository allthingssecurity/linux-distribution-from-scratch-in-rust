# install: the machine fetches the index from serve on this computer,
# checks its signature, then installs greet, runs it, and removes it.
make_repo
make_root
start_list "net dhcp eth0" "respawn sh"
start_server build/repo
machine <<'END'
expect / # 
$ cat /etc/pkg/repo
$ pkg update
$ pkg list
$ pkg install greet
$ greet asha
$ cat /var/lib/pkg/installed/greet
$ pkg remove greet
$ greet
$ poweroff
END
show cat build/serve.log
