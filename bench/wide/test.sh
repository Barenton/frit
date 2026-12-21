#!/bin/sh
# Runs the wide-message benchmark for a few steps and checks what each row says it measured:
# one packet a step, or two for the messages that do not fit one.
set -eu
cd "$(dirname "$0")/../.."
rows=$(sh bench/wide/run.sh 5)
printf '%s\n' "$rows" | awk '
	$1 == "direction" { headed = $5 == "packets" && $7 == "bytes/step"; next }
	$1 == "Up" || $1 == "Down" {
		if (seen[$1, $2, $3, $4]++) { print "twice: " $0; wrong = 1 }
		rows += 1
		expected = ($2 == "Batched" && $3 == 32 && $4 == 16) ? 2 : 1
		if (NF != 7 || $5 != expected) { print "wrong: " $0; wrong = 1 }
	}
	END {
		if (!headed) { print "the columns are not named"; wrong = 1 }
		if (rows != 48) { print rows " rows, not 48"; wrong = 1 }
		if (!wrong) print "pass: each of " rows " rows says how many packets a step took"
		exit wrong
	}'
