# fold: the six programs of the system, each a file of its own as in
# chapter 10; then ghar, which now holds all six and the tools.
rm -rf build/fold && mkdir -p build/fold
for name in init sh getty devd net pkg ghar; do
    cp $GUEST/$name build/fold/$name
done
show "wc -c build/fold/{init,sh,getty,devd,net,pkg}"
show wc -c build/fold/ghar
make_root
show pack build/root build/root.cpio
separate_programs
show pack build/root build/separate.cpio
