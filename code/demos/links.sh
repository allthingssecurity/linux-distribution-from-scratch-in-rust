# links: every tool's name in /bin is a symbolic link to the one program ghar.
make_root
start_list "ls -l /bin" poweroff
machine <<'END'
end
END
