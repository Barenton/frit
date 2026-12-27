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
lune run deep.luau
lune run reentry.luau
lune run link.luau
lune run counters.luau
lune run client.luau
lune run frames.luau 60 destroy
lune run frames.luau 144 leave
lune run frames.luau 240 server

# One run for each set of budgets, among them ones that run out all the time.
pacing() {
	name=$1
	settings=$2
	shift 2
	cp pacing/frit.toml pacing/defaults.toml
	printf '\n%b' "$settings" >>pacing/frit.toml
	(cd pacing && "$frit" build && lune run pacing.luau "$name" "$@")
	mv pacing/defaults.toml pacing/frit.toml
}
pacing defaults '' 1 2 3 4 5 6 7 8
pacing 'one message in a packet' '[limits]\nframes_to_server = 1\n' 1 2 3 4
pacing 'one packet a second' '[budgets]\npackets_per_second = 1\n' 1 2 3 4
pacing 'few packets' '[budgets]\npackets_per_second = 3\n' 1 2 3 4
pacing 'few bytes' '[budgets]\nbytes_per_second = 4000\n' 1 2 3 4
pacing 'few messages' '[budgets]\nmessages_per_second = 40\n' 1 2 3 4
pacing 'little decoding' \
	'[limits]\ndecode_cost_to_server = 2000\n[budgets]\ndecode_cost_per_second = 1000\n' 1 2 3 4
sed -i.bak '/^import /d' pacing/network/main.frit
rm pacing/network/streams.frit
pacing 'nothing unreliable' '' 1 2 3 4
pacing 'nothing unreliable, few packets' '[budgets]\npackets_per_second = 1\n' 1 2 3 4

# Last, because it needs a server with other allowances: a few messages, for a frame to run
# out of often.
transport=net/server-modules/Transport.luau
sed -e 's/^local FRAME_BYTES_PER_RECIPIENT = .*/local FRAME_BYTES_PER_RECIPIENT = 212/' \
	-e 's/^local FRAME_BYTES_TOTAL = .*/local FRAME_BYTES_TOTAL = 848/' "$transport" >small.luau
mv small.luau "$transport"
lune run fairness.luau 1 2 3 4 5 6 7 8
