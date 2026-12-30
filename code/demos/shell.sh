# shell: the shell's words, quotes and variables, pipes and files, and a
# program that is not there.
make_root
start_list "respawn sh"
machine <<'END'
expect / # 
$ echo hello,   world
$ echo 'two  spaces' "and $HOME"
$ ls /etc | grep host
$ cat /etc/hostname > /tmp/name
$ echo again >> /tmp/name
$ cat < /tmp/name
$ nosuch
$ echo $?
$ poweroff
END
