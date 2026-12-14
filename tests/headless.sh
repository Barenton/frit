#!/bin/sh
# Builds the headless project's test build and runs it under Lune, without Roblox.
# Set LUNE to the Lune binary when it is not on the path.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
frit=${FRIT:-$root/target/release/frit}
work=$root/target/tmp/headless
rm -rf "$work"
mkdir -p "$work"
cp -r "$root/tests/headless/." "$work/"
(cd "$work" && "$frit" build)
(cd "$work" && "${LUNE:-lune}" run run.luau)
