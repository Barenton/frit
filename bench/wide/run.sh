#!/bin/sh
# Builds the wide-message benchmark and runs it under Lune. Takes the number of steps a
# case, 300 by default. Needs lune and a Rust toolchain.
set -eu
cd "$(dirname "$0")/../.."

root=$(pwd)
# The pinned tools only run from inside the repository.
work=$(pwd)/target/bench-wide
rm -rf "$work"
mkdir -p "$work"
cp -r bench/wide/. "$work"
cd "$work"
CARGO_TARGET_DIR="$root/target" cargo run --quiet --release \
	--manifest-path "$root/Cargo.toml" -- build >/dev/null
lune run run.luau "${1:-300}"
