# dns: a question to the name server in serve, on this computer, which
# knows the one name server.test; and a name it does not know.
make_root
start_list "respawn sh"
start_server
machine <<'END'
expect / # 
$ net dhcp eth0
$ net -v lookup server.test 10.0.2.2:8070
$ net lookup nosuch.test 10.0.2.2:8070
$ poweroff
END
show cat build/serve.log
