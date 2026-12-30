# first-boot: our first /init prints one line and ends. The kernel cannot
# go on without process 1, and stops everything: a kernel panic.
rm -rf build/first && mkdir -p build/first
cp $GUEST/first build/first/init
show pack build/first build/first.cpio
show_qemu build/first.cpio "$FIRST_WORDS"
boot build/first.cpio "$FIRST_WORDS" <<'END'
end
END
