# ctrl-c: sleep 3, and Ctrl-C (the byte 3) typed while it runs. Then the
# signals the shell has blocked, from /proc/self/status.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
send sleep 3\n
sleep 500
send \x03
expect # 
$ grep SigBlk /proc/self/status
$ poweroff
END
