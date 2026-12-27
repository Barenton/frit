#!/bin/sh
# Type checks the fixtures' generated output, the Studio test project, the examples of the
# guide and the recipes, the headless project's test build, the benchmark harness and the
# wide-message benchmark under both of Luau's solvers, and checks that both refuse a decoder
# whose values have the wrong types. Needs rojo, luau-lsp, the three compilers the harness
# compares Frit with and a Rust toolchain. Set ROBLOX_DEFINITIONS to a Roblox definitions
# file to skip the download.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

definitions=${ROBLOX_DEFINITIONS:-}
if [ -z "$definitions" ]; then
	# The tag is the luau-lsp version in rokit.toml.
	definitions="$work/globalTypes.d.luau"
	curl -fsSL -o "$definitions" \
		https://raw.githubusercontent.com/JohnnyMorganz/luau-lsp/1.70.1/scripts/globalTypes.d.luau
fi

# Not another checkout's compiler, which a shared target directory can hold.
CARGO_TARGET_DIR=$(pwd)/target
export CARGO_TARGET_DIR
cargo build --quiet
frit=$(pwd)/target/debug/frit

# The output of these two is not committed, and the Studio project maps it.
(cd tests/fixtures/scale && "$frit" build)
(cd tests/fixtures/domains && "$frit" build)

check() {
	directory=$1
	shift
	(
		cd "$directory"
		rojo sourcemap default.project.json -o "$work/sourcemap.json"
		for solver in false true; do
			echo "$directory, new solver: $solver"
			luau-lsp analyze "--flag:LuauSolverV2=$solver" --sourcemap "$work/sourcemap.json" \
				--definitions "$definitions" --no-strict-dm-types "$@"
		done
	)
}

check tests/fixtures/edge src
check tests/fixtures/game src
check tests/studio src ../fixtures/scale/src ../fixtures/domains/src

# The harness, with every subject generated. The other compilers' output is theirs, and
# Blink's has an error under the new solver, so only what it reports on Frit's output and
# the harness's own scripts counts.
FRIT="$frit" sh bench/generate.sh
check bench --ignore '**/generated/zap/**' --ignore '**/generated/blink/**' \
	--ignore '**/generated/blinkblox/**' src

# The guide's project, built the way the guide says. Its Luau examples are numbered in the
# order they appear: the server script, two fragments of one, the client script and two
# more server fragments.
example() {
	awk -v want="$2" '
		/^```luau$/ { count++; inside = (count == want); next }
		/^```$/ { inside = 0 }
		inside
	' "$1"
}
# Stops when a page gains or loses an example, so that a new one cannot go unchecked.
examples() {
	found=$(grep -c '^```luau$' "$1")
	if [ "$found" -ne "$2" ]; then
		echo "$1 has $found Luau examples, and this script places $2" >&2
		exit 1
	fi
}
examples docs/guide.md 6
examples docs/recipes.md 6

# The pinned tools only run from inside the repository.
quickstart="$(pwd)/target/quickstart"
rm -rf "$quickstart"
mkdir -p "$quickstart/src/server" "$quickstart/src/client"
awk '/^```json$/ { inside = 1; next } /^```$/ { inside = 0 } inside' docs/guide.md \
	>"$quickstart/default.project.json"
{
	example docs/guide.md 1
	echo "local function fragments(player: Player, playerA: Player, playerB: Player, sentAt: number)"
	example docs/guide.md 2
	example docs/guide.md 3
	example docs/guide.md 5
	example docs/guide.md 6
	echo "end"
	echo "fragments(...)"
} >"$quickstart/src/server/Main.server.luau"
example docs/guide.md 4 >"$quickstart/src/client/Main.client.luau"
(cd "$quickstart" && "$frit" init && "$frit" build)
check "$quickstart" src

# The recipes, in the guide's project layout with the recipes' schema. The second and the
# fifth of their Luau examples are the client's. The others are the server's, and call a few
# functions a game would have.
recipes="$(pwd)/target/recipes"
rm -rf "$recipes"
mkdir -p "$recipes/network" "$recipes/src/server" "$recipes/src/client"
cp "$quickstart/default.project.json" "$quickstart/frit.toml" "$recipes"
awk '/^```text$/ { inside = 1; next } /^```$/ { inside = 0 } inside' docs/recipes.md \
	>"$recipes/network/main.frit"
{
	echo 'local ServerScriptService = game:GetService("ServerScriptService")'
	echo 'local Network = require(ServerScriptService.Server.network)'
	echo 'local team: Team = Instance.new("Team")'
	echo 'local function purchase(_player: Player, _itemId: number): boolean'
	echo '	return true'
	echo 'end'
	echo 'local function itemsInStock(): { number }'
	echo '	return {}'
	echo 'end'
	example docs/recipes.md 1
	example docs/recipes.md 3
	example docs/recipes.md 4
	example docs/recipes.md 6
} >"$recipes/src/server/Main.server.luau"
{
	echo 'local Players = game:GetService("Players")'
	echo 'local Network = require(Players.LocalPlayer.PlayerScripts.Client.network)'
	example docs/recipes.md 2
	example docs/recipes.md 5
	echo 'print(buyAsync(1), saveLayoutAsync({}))'
} >"$recipes/src/client/Main.client.luau"
(cd "$recipes" && "$frit" build)
check "$recipes" src

# A schema past the 512 messages one part of the index holds, whose messages all go one
# way: the routes of the side that sends have no parts to join.
for sender in client server; do
	oneway="$(pwd)/target/oneway-$sender"
	rm -rf "$oneway"
	mkdir -p "$oneway/network"
	cp "$quickstart/default.project.json" "$quickstart/frit.toml" "$oneway"
	awk -v sender="$sender" 'BEGIN {
		print "namespace Game"
		for (i = 1; i <= 513; i++) print "event E" i " { from: " sender " }"
	}' >"$oneway/network/main.frit"
	(cd "$oneway" && "$frit" build)
	check "$oneway" src
done

# The test build has no instance tree: its modules require each other by path.
headless="$(pwd)/target/headless"
rm -rf "$headless"
mkdir -p "$headless"
cp -r tests/headless/. "$headless"
(
	cd "$headless"
	"$frit" build
	for solver in false true; do
		echo "$headless, new solver: $solver"
		luau-lsp analyze "--flag:LuauSolverV2=$solver" --definitions "$definitions" \
			--no-strict-dm-types net run.luau wide.luau dead.luau deep.luau reentry.luau \
			counters.luau client.luau
	done
	(
		cd pacing
		"$frit" build
		for solver in false true; do
			echo "$headless/pacing, new solver: $solver"
			luau-lsp analyze "--flag:LuauSolverV2=$solver" --definitions "$definitions" \
				--no-strict-dm-types net pacing.luau
		done
	)

	# A decoder of more than three arguments has its values checked by passing them to its
	# encoder in a branch that never runs. Each damaged copy makes the decoder produce one
	# value of the wrong type, two lines changed, and both solvers must refuse it in that
	# branch. Nothing else in the decoder reads the value, so nothing else can refuse it.
	refuse() {
		what=$1
		damaged=net/shared/Messages/Damaged.luau
		awk -v from1="$2" -v to1="$3" -v from2="$4" -v to2="$5" '
			/^function Messages.DecodeLoadout\(/ { inside = 1 }
			inside && $0 == from1 { $0 = to1; changed++ }
			inside && $0 == from2 { $0 = to2; changed++ }
			inside && /^end$/ { inside = 0 }
			{ print }
			END { if (changed != 2) exit 1 }
		' net/shared/Messages/Wide.luau >"$damaged" || {
			echo "$what: the decoder no longer has the lines to damage" >&2
			exit 1
		}
		# The lines of the branch that calls the encoder.
		lines=$(awk '
			/^function Messages.DecodeLoadout\(/ { inside = 1 }
			inside && /^\tif false then$/ { first = NR }
			inside && first && !last && /^\tend$/ { last = NR }
			inside && /^end$/ { inside = 0 }
			END { print first, last }
		' "$damaged")
		for solver in false true; do
			status=0
			output=$(luau-lsp analyze "--flag:LuauSolverV2=$solver" --definitions "$definitions" \
				--no-strict-dm-types "$damaged" 2>&1) || status=$?
			if [ "$status" -eq 0 ] || ! echo "$output" | awk -v lines="$lines" '
				BEGIN { split(lines, range, " ") }
				match($0, /Damaged\.luau\([0-9]+,/) {
					line = substr($0, RSTART + 13, RLENGTH - 14) + 0
					if (line >= range[1] && line <= range[2] && /TypeError/) found = 1
				}
				END { exit !found }
			'; then
				echo "$what was not refused on the encoder call, new solver: $solver" >&2
				echo "$output" >&2
				exit 1
			fi
		done
		rm "$damaged"
		echo "refused: $what"
	}
	kind='\tlocal kind: WideTypes.Kind'
	readKind='\tkind, offset = WideCodec.ReadKind(b, offset, limit)'
	gear='\tlocal gear: WideTypes.Gear'
	readGear='\tgear, offset = WideCodec.ReadGear(b, offset, limit)'
	refuse "a number where an enum goes" \
		"$kind" '\tlocal kind' \
		"$readKind" '\tkind, offset = buffer.readu8(b, offset), offset + 1'
	refuse "a struct that may be nil" \
		"$gear" '\tlocal gear: WideTypes.Gear?' \
		"$readGear" "\\tif limit > 0 then\\n\\t$readGear\\n\\tend"
	refuse "a struct without one of its fields" \
		"$gear" '\tlocal gear' \
		"$readGear" '\tgear, offset = { id = buffer.readu16(b, offset) }, offset + 2'
)

# The wide-message benchmark runs on a test build too.
bench="$(pwd)/target/bench-wide"
rm -rf "$bench"
mkdir -p "$bench"
cp -r bench/wide/. "$bench"
(
	cd "$bench"
	"$frit" build
	for solver in false true; do
		echo "$bench, new solver: $solver"
		luau-lsp analyze "--flag:LuauSolverV2=$solver" --definitions "$definitions" \
			--no-strict-dm-types net run.luau
	done
)
