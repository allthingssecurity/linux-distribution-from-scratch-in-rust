# login: init starts getty. A wrong password first; then asha, who may
# not read /etc/shadow or power the machine off; then root, who may.
make_root
machine <<'END'
expect login: 
send asha\n
expect Password: 
send wrong-guess\n
expect login: 
send asha\n
expect Password: 
send example-pass\n
expect $ 
$ id
$ pwd
$ ls -l /etc/shadow
$ cat /etc/shadow
$ poweroff
send exit\n
expect login: 
send root\n
expect Password: 
send example-root\n
expect # 
$ id
$ poweroff
END
