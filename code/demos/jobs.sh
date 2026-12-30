# jobs: sleep runs in the background; cat | cat runs in front, and Ctrl-C
# ends both cats but not sleep and not the shell.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ sleep 100 &
send cat | cat\n
sleep 500
send \x03
expect # 
$ ps
$ jobs
$ poweroff
END
