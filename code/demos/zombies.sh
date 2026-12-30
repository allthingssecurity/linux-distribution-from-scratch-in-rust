# zombies: parent starts hello three times and never collects them. They
# wait in state Z until parent ends; then init collects them.
make_root
start_list parent poweroff
machine <<'END'
end
END
