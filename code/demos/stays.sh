# stays: an /init that prints its line and then sleeps, so it never ends.
# Nothing else can happen on this machine: the demo stops QEMU after 2 s.
rm -rf build/stays && mkdir -p build/stays
cp $GUEST/init build/stays/init
quietly pack build/stays build/stays.cpio
boot build/stays.cpio "quiet printk.time=0 panic=-1" <<'END'
expect HELLO
sleep 2000
stop
END
say "QEMU stopped by the demo; the machine itself would run for ever"
