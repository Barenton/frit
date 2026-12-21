#!/bin/sh
# Builds a Studio place that times two builds of the wide-message schema against each other:
# Base, compiled by Frit at a revision (main unless one is given), and Head, compiled by this
# working tree. Takes the revision and the place to write, frit-wide.rbxl by default. Needs a
# Rust toolchain and rojo.
set -eu
start=$(pwd)
cd "$(dirname "$0")/../.."
base=${1:-main}
place=${2:-frit-wide.rbxl}
case $place in
/*) ;;
*) place="$start/$place" ;;
esac

work=$(pwd)/target/wide-studio
studio=bench/wide/studio
generated=$studio/generated

# Frit at the baseline revision, built from a copy of that tree.
rm -rf "$work/base-src"
mkdir -p "$work/base-src"
git archive "$base" | tar -x -C "$work/base-src"
CARGO_TARGET_DIR="$work/base-target" cargo build --quiet --release \
	--manifest-path "$work/base-src/Cargo.toml"
cargo build --quiet --release

rm -rf "$generated"
for build in base head; do
	mkdir -p "$generated/$build"
	cp bench/wide/network/wide.frit "$generated/$build/wide.frit"
done
(cd "$studio" && "$work/base-target/release/frit" build --config base.toml)
head=$(pwd)/target/release/frit
(cd "$studio" && "$head" build --config head.toml)

# As in bench/generate.sh: the server's link is given the harness's Handover module in the
# place of Instance, so that the benchmark can connect to a build's remotes before it does.
handover='local Instance = require(game:GetService("ReplicatedStorage").Bench.Handover) :: typeof(Instance)'
for build in base head; do
	link="$generated/$build/server/Link.luau"
	awk -v line="$handover" 'NR == 3 { print line } { print }' "$link" >"$link.tmp"
	mv "$link.tmp" "$link"
done

changes=""
if [ -n "$(git status --porcelain)" ]; then
	changes=" with uncommitted changes"
fi
cat >"$generated/Builds.luau" <<LUAU
-- Written by studio.sh.
return table.freeze({
	Base = "$base $(git rev-parse --short "$base")",
	Head = "$(git rev-parse --abbrev-ref HEAD) $(git rev-parse --short HEAD)$changes",
})
LUAU

rojo build "$studio/default.project.json" -o "$place"
