# cd: a second shell changes its own folder, and the first one's stays
# where it was. Then exit ends the first shell, and init starts a new one.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ sh
$ cd /proc
$ pwd
$ exit
$ pwd
$ exit
$ poweroff
END
