# signals: SIGKILL and SIGQUIT sent to process 1 do nothing, since init has
# not asked for them; then hello shows init is still there; then SIGTERM,
# which init does ask for, powers the machine off.
make_root
start_list "kill -9 1" "kill -QUIT 1" hello "kill -TERM 1"
show cat build/root/etc/start
machine <<'END'
end
END
