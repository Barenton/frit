#!/bin/sh
# Builds a Studio place that times two builds of the wide-message schema against each other:
# Base, compiled by Frit at a revision (main unless one is given), and Head, compiled by this
# working tree. Takes the revision and the place to write, frit-wide.rbxl by default. Needs a
# Rust toolchain and rojo.
set -eu
unset CDPATH
start=$(pwd)
cd "$(dirname "$0")/../.."
work=$(pwd)/target/wide-studio
studio=bench/wide/studio
generated=$studio/generated
place=${2:-frit-wide.rbxl}
case $place in
/*) ;;
*) place="$start/$place" ;;
esac
# First, so that a build that fails leaves none that could be taken for it.
rm -rf "$generated"
rm -f "$place"

# As in bench/commit.sh.
unset $(git rev-parse --local-env-vars)
export GIT_NO_REPLACE_OBJECTS=1
base=${1:-main}
# In full: a branch can have the name of a short one.
revision=$(git rev-parse --verify "$base^{commit}")

# Frit at the baseline revision, built from a copy of that tree.
rm -rf "$work/base-src"
mkdir -p "$work/base-src"
git archive -o "$work/base.tar" "$revision"
tar -x -f "$work/base.tar" -C "$work/base-src"

for build in base head; do
	mkdir -p "$generated/$build"
	cp bench/wide/network/wide.frit "$generated/$build/wide.frit"
done
base_frit=$(sh bench/compiler.sh "$work/base-src" "$work/base-target")
head_frit=$(sh bench/compiler.sh . "$work/head-target")
(cd "$studio" && "$base_frit" build --config base.toml && "$head_frit" build --config head.toml)

# As in bench/generate.sh: the server's link is given the harness's Handover module in the
# place of Instance, so that the benchmark can connect to a build's remotes before it does.
handover='local Instance = require(game:GetService("ReplicatedStorage").Bench.Handover) :: typeof(Instance)'
for build in base head; do
	link="$generated/$build/server/Link.luau"
	awk -v line="$handover" 'NR == 3 { print line } { print }' "$link" >"$link.tmp"
	mv "$link.tmp" "$link"
done

changes=""
state=$(sh bench/commit.sh)
if [ "${state#* }" = true ]; then
	changes=" with uncommitted changes"
fi
cat >"$generated/Builds.luau" <<LUAU
-- Written by studio.sh.
return table.freeze({
	Base = "$base $(git rev-parse --short "$revision")",
	Head = "$(git rev-parse --abbrev-ref HEAD) $(git rev-parse --short HEAD)$changes",
})
LUAU

rojo build "$studio/default.project.json" -o "$place"
