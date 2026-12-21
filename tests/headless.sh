#!/bin/sh
# Builds the headless project's test build and runs it under Lune, without Roblox. Needs
# lune and a Rust toolchain.
set -eu
cd "$(dirname "$0")/.."

# Not another checkout's compiler, which a shared target directory can hold.
CARGO_TARGET_DIR=$(pwd)/target
export CARGO_TARGET_DIR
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

# Last, because it needs a server with other allowances: a few messages, for a frame to run
# out of often.
transport=net/server-modules/Transport.luau
sed -e 's/^local FRAME_BYTES_PER_RECIPIENT = .*/local FRAME_BYTES_PER_RECIPIENT = 212/' \
	-e 's/^local FRAME_BYTES_TOTAL = .*/local FRAME_BYTES_TOTAL = 848/' "$transport" >small.luau
mv small.luau "$transport"
lune run fairness.luau 1 2 3 4 5 6 7 8
