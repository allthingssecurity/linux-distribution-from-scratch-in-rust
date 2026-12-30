# fetch: an HTTP/1.0 GET from serve, the web server on this computer,
# which serves the folder demos/www.
make_root
start_list "respawn sh"
start_server
machine <<'END'
expect / # 
$ net dhcp eth0
$ net fetch http://10.0.2.2:8070/hello.txt
$ net fetch http://10.0.2.2:8070/nosuch.txt
$ poweroff
END
show cat build/serve.log
