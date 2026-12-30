# tools: with no shell yet, init's start list is where the tools run from.
make_root
start_list "ls /" "ps" "nosuch" poweroff
machine <<'END'
end
END
