#!/bin/sh
# Compiles the frit of a checkout for a benchmark and prints the path of the binary. Takes the
# checkout and a directory, which it replaces.
#
# It compiles everything again each time. Cargo tells what has changed by the time of a file, so
# in a directory that is kept or shared it can hand out the compiler of another commit: the
# files of an older one, and of another checkout, look unchanged to it. The binary's path is
# what Cargo says it is, and callers run it themselves, since `cargo run` can be configured to
# run something else.
set -eu
unset CDPATH
rm -rf "$2"
mkdir -p "$2"
CARGO_TARGET_DIR=$(cd "$2" && pwd)
CARGO_BUILD_BUILD_DIR=$CARGO_TARGET_DIR
export CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
cd "$1"
# Named, or Cargo would look for one in the folders around a checkout that has none.
cargo build --quiet --release --locked --bin frit --manifest-path "$(pwd)/Cargo.toml" \
	--message-format json-render-diagnostics >"$CARGO_TARGET_DIR/messages.json"
binary=$(sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' "$CARGO_TARGET_DIR/messages.json")
[ -x "$binary" ]
printf '%s\n' "$binary"
