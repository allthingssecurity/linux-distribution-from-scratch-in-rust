# mounts: init mounts the file systems the kernel fills itself, names the
# machine, runs the two programs of its start list, and powers off.
make_root
start_list hello poweroff
show cat build/root/etc/start
machine <<'END'
end
END
