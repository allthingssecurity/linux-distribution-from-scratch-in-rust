# stop: Ctrl-Z (the byte 26) stops sleep; jobs lists it; fg wakes it and
# brings it back to the front, where Ctrl-C ends it.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
send sleep 30\n
sleep 500
send \x1a
expect # 
$ jobs
send fg\n
sleep 500
send \x03
expect # 
$ echo $?
$ poweroff
END
