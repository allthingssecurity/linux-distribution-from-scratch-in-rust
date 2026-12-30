# address: with no address, the Mac (10.0.2.2) cannot be reached. With
# one, it can: serve, the web server on the Mac, sees the connection.
# Asking for the same address again gives the kernel's error: EEXIST.
make_root
start_list "respawn sh"
start_server
machine <<'END'
expect / # 
$ net up eth0
$ net connect 10.0.2.2:8070
$ net -v addr eth0 10.0.2.15/24
$ net connect 10.0.2.2:8070
$ net addr eth0 10.0.2.15/24
$ poweroff
END
show cat build/serve.log
