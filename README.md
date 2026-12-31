# A Linux Distribution from Scratch in Rust

The code of the book by Shashank Mohan Jain. The distribution is called `ghar`, the Hindi word for *home*. It runs on the Linux kernel as kernel.org releases it, and every program after the kernel is written in Rust, one more part per chapter: the first program the kernel starts (init, process 1), which mounts the system's folders, collects ended programs and powers the machine off; the core tools in one program (`ls`, `cat`, `ps`, `mount` and more); a shell with pipes and redirection; terminals, Ctrl-C and background jobs; a device manager that hears the kernel announce new hardware; network setup through rtnetlink; a DHCP client, a DNS query and an HTTP fetch; accounts, SHA-512-crypt passwords and a login; a package manager that checks Ed25519 signatures; and a disk image in our own ext2 writer, with the boot time measured and cut.

The book is at https://leanpub.com/linuxdistributionfromscratchinrust.

Everything uses Rust's standard library only (no crates). The few C library functions the standard library lacks are declared by hand in one file, `os/src/sys.rs`. The programs are built as static Linux programs (the musl targets, linked with the `rust-lld` that comes with Rust), packed by our own tools on your computer, and booted in QEMU.

## Start

On an Apple Silicon Mac:

    brew install qemu lima
    rustup target add aarch64-unknown-linux-musl
    limactl start --name ghar --cpus 4 --memory 4 --tty=false template:ubuntu-26.04
    git clone https://github.com/allthingssecurity/linux-distribution-from-scratch-in-rust.git
    cd linux-distribution-from-scratch-in-rust/code
    ./run kernel       # builds Linux 6.18 in the Lima VM, once (about a minute and a half)
    ./run              # the demos so far
    ./run first-boot   # our first /init prints one line and ends

The kernel is built in the Lima VM; everything else, the builds and the machine itself, runs on the Mac (QEMU with Apple's hypervisor). Chapters 9 and 10 compare our results with OpenSSL's: `brew install openssl`.

On your own Linux machine (arm64 or x86-64), install QEMU, the kernel build tools (`build-essential flex bison bc libelf-dev libssl-dev`), Rust with the musl target for your processor, and run the same `./run` commands; `./run kernel` builds natively, and QEMU uses KVM when `/dev/kvm` is yours. `ARCH=x86_64 ./run NAME` runs the x86-64 build of the same system (emulated on a Mac).

Every demo was run twice, with the same output both times, on an Apple Silicon Mac, and for x86-64 under emulation on the Mac and with KVM on an x86-64 machine running Ubuntu 26.04. A demo prints the same text on every run: the machine's clock starts at a fixed date, its network card has a fixed address, the demos fetch only from a small server that `./run` starts on your computer, and our programs print counts, not times. Process numbers may differ by one or two from boot to boot.

The code of each chapter has a tag, from `ch01` to `ch11`. For chapter 4, type `git checkout ch04`.

The password and signature code is written to show how the methods work, and it passes the published test values; to guard passwords and keys that matter, use a library that many people have checked.

The code is under the MIT licence.
