#!/bin/sh
# Builds the wide-message benchmark and runs it under Lune. Takes the number of steps a
# case, 300 by default. Needs lune and a Rust toolchain.
set -eu
cd "$(dirname "$0")/../.."

frit=$(sh bench/compiler.sh . "$(pwd)/target/bench-compiler")
# The pinned tools only run from inside the repository.
work=$(pwd)/target/bench-wide
rm -rf "$work"
mkdir -p "$work"
cp -r bench/wide/. "$work"
cd "$work"
"$frit" build >/dev/null
lune run run.luau "${1:-300}"
