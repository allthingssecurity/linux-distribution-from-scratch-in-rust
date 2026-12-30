# boxes: the cpio archive pack makes: every entry, with where it starts in
# the file, and then the 110-byte header of /init, field by field.
rm -rf build/first && mkdir -p build/first
cp $GUEST/first build/first/init
show pack build/first build/first.cpio
show pack --list build/first.cpio
show pack --header build/first.cpio init
