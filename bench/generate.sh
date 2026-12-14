#!/bin/sh
# Compiles the benchmark schemas with each tool into bench/generated.
set -eu

cd "$(dirname "$0")/schemas"
mkdir -p ../generated/zap ../generated/blink ../generated/blinkblox

zap zap.zap
blink blink --yes --quiet
blinkblox blinkblox --yes --quiet

cd ..
frit="cargo run --quiet --release --manifest-path ../Cargo.toml --"
if [ "${FRIT_LIMITS:-raised}" = default ]; then
	# Frit as it ships: the same schema without its rates, and a configuration that
	# leaves every limit alone.
	mkdir -p generated/frit-defaults
	grep -v -e 'rate:' -e '^// The rates are' schemas/frit.frit \
		> generated/frit-defaults/frit.frit
	cp schemas/frit.lock generated/frit-defaults/frit.lock
	$frit build --config frit-defaults.toml
else
	$frit build
fi

# The same schema with its unreliable events batched, as a subject of its own.
mkdir -p generated/frit-batched
sed 's/^\( *\)delivery: unreliable,$/&\n\1batch: true,/' schemas/frit.frit \
	> generated/frit-batched/frit.frit
cp schemas/frit.lock generated/frit-batched/frit.lock
$frit build --config frit-batched.toml

# The harness times a subject's remote handler by connecting to the remote before the
# subject does. Frit creates its own remotes, so its server transport is given the
# harness's Handover module in the place of Instance, which hands it remotes that are
# already connected. This line is the only change made to what Frit generated.
handover='local Instance = require(game:GetService("ReplicatedStorage").Bench.Handover) :: typeof(Instance)'
for transport in generated/frit/server/Transport.luau generated/frit-batched/server/Transport.luau; do
	awk -v line="$handover" 'NR == 3 { print line } { print }' "$transport" \
		> "$transport.tmp"
	mv "$transport.tmp" "$transport"
done
