#!/bin/sh
# Builds the headless project's test build and runs it under Lune, without Roblox. Needs
# lune and a Rust toolchain.
set -eu
cd "$(dirname "$0")/.."

cargo build --quiet
frit=$(pwd)/target/debug/frit

# The pinned tools only run from inside the repository.
work=$(pwd)/target/headless
rm -rf "$work"
mkdir -p "$work"
cp -r tests/headless/. "$work"
cd "$work"
"$frit" build
lune run run.luau
lune run allowance.luau
lune run wide.luau
lune run dead.luau
lune run reentry.luau
lune run link.luau
lune run frames.luau 60 destroy
lune run frames.luau 144 leave
lune run frames.luau 240 server
