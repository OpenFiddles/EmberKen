#!/bin/sh
# Build the no_std Rust EmberKen macOS-personality test program.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
rustc=${RUSTC:-rustc}
"$rustc" --edition=2021 --crate-type bin -O -C panic=abort \
	-C relocation-model=static \
	-C linker=cc -C link-arg=-nostdlib -C link-arg=-static \
	-C link-arg=-no-pie -C link-arg=-Wl,--build-id=none \
	-o "$here/macos_test" "$here/macos_test.rs"
