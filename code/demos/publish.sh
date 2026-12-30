# publish: what the publisher does on this computer: make a key, pack the
# package greet, and write the index with its signature.
quietly rm -rf build/keys build/repo
rm -rf build/greet && mkdir -p build/greet/usr/bin build/greet/usr/share/doc/greet
cp $GUEST/greet build/greet/usr/bin/greet
cp demos/greet/README build/greet/usr/share/doc/greet/README
show pkgtool keygen build/keys
show pkgtool build greet 1.0 build/greet build/repo
show tar -tf build/repo/greet-1.0.tar
show pkgtool index build/repo build/keys/key.sec
show "cut -d' ' -f1,2,4 build/repo/index"
show ls build/repo
