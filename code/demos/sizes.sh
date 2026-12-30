# sizes: ghar holds all the tools; here six of them are built again as
# programs of their own, each with its own copy of Rust's standard library.
mkdir -p build/alone/src/bin build/sizes
cat > build/alone/Cargo.toml <<END
[package]
name = "alone"
version = "0.1.0"
edition = "2024"

[dependencies]
ghar = { path = "../../os" }

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
strip = true
END
for tool in cat echo ls mkdir ps sleep; do
    cat > build/alone/src/bin/$tool.rs <<END
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ghar::tools::run("$tool", &args).unwrap_or(127));
}
END
done
(cd build/alone && nice cargo build --release --quiet --target $TARGET --config "target.$TARGET.linker='rust-lld'")
rm -f build/sizes/*
cp $GUEST/ghar build/sizes/ghar
for tool in cat echo ls mkdir ps sleep; do
    cp build/alone/target/$TARGET/release/$tool build/sizes/$tool
done
show cat build/alone/src/bin/ls.rs
show "wc -c build/sizes/*"
