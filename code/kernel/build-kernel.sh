#!/bin/sh
# build-kernel.sh ARCH: build the book's Linux kernel on a Linux machine.
#   ARCH is arm64 (the default) or x86_64.
# The source comes from kernel.org. We start from `make allnoconfig` (every
# option off) and turn on only the lines in common.config and ARCH.config.
# Everything is done in ~/ghar-build; the kernel file ends up in
# ~/ghar-build/ARCH/ (Image for arm64, bzImage for x86_64).
set -e
VERSION=6.18.71
ARCH=${1:-arm64}
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=$HOME/ghar-build
SRC=$WORK/linux-$VERSION
OUT=$WORK/$ARCH
case $ARCH in
    arm64) IMAGE=arch/arm64/boot/Image; MACHINE=aarch64 ;;
    x86_64) IMAGE=arch/x86/boot/bzImage; MACHINE=x86_64 ;;
    *) echo "build-kernel.sh: ARCH is arm64 or x86_64"; exit 2 ;;
esac

# A kernel for another kind of processor needs that processor's gcc.
CROSS=""
[ "$(uname -m)" = "$MACHINE" ] || CROSS=$MACHINE-linux-gnu-
missing=""
for tool in make ${CROSS}gcc flex bison bc; do
    command -v "$tool" >/dev/null || missing="$missing $tool"
done
[ -f /usr/include/libelf.h ] || missing="$missing libelf-dev"
[ -f /usr/include/openssl/ssl.h ] || missing="$missing libssl-dev"
if [ -n "$missing" ]; then
    echo "kernel: these build tools are missing:$missing. Install them with:"
    echo "  sudo apt install build-essential flex bison bc libelf-dev libssl-dev${CROSS:+ gcc-$MACHINE-linux-gnu}"
    exit 1
fi

# The source, once: about 150 MB to download, 1.7 GB unpacked.
mkdir -p "$WORK"
if [ ! -f "$SRC/Makefile" ]; then
    echo "kernel: downloading linux-$VERSION from kernel.org"
    curl -fsSL -o "$WORK/linux-$VERSION.tar.xz" \
        "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$VERSION.tar.xz"
    echo "kernel: unpacking it into ~/ghar-build/linux-$VERSION"
    tar -xf "$WORK/linux-$VERSION.tar.xz" -C "$WORK"
    rm "$WORK/linux-$VERSION.tar.xz"
fi

# The name, machine and time the kernel prints in its "Linux version" line:
# fixed, so that no person's or computer's name gets into a boot log.
export KBUILD_BUILD_USER=ghar KBUILD_BUILD_HOST=book KBUILD_BUILD_VERSION=1
export KBUILD_BUILD_TIMESTAMP="Thu Jan  1 00:00:00 UTC 2026"
make="make -C $SRC O=$OUT ARCH=$ARCH CROSS_COMPILE=$CROSS"

echo "kernel: configuring for $ARCH: allnoconfig, then common.config and $ARCH.config"
mkdir -p "$OUT"
$make allnoconfig >/dev/null
# (merge_config.sh writes a scratch file in the folder it runs in: run it in OUT)
(cd "$OUT" && "$SRC/scripts/kconfig/merge_config.sh" -m -O "$OUT" "$OUT/.config" \
    "$HERE/common.config" "$HERE/$ARCH.config" >/dev/null)
$make olddefconfig >/dev/null
# An option whose own needs are not met is dropped without a word: check.
for line in $(grep -h '^CONFIG_' "$HERE/common.config" "$HERE/$ARCH.config"); do
    grep -qx "$line" "$OUT/.config" || echo "kernel: WARNING: $line did not stay on"
done

echo "kernel: building with $(nproc) processors (a minute or two)"
if ! nice -n 19 $make -j"$(nproc)" "$(basename $IMAGE)" >"$OUT/build.log" 2>&1; then
    tail -20 "$OUT/build.log"
    exit 1
fi
echo "kernel: done, $(stat -c %s "$OUT/$IMAGE") bytes in ~/ghar-build/$ARCH/$IMAGE"
