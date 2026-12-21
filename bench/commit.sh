#!/bin/sh
# Prints the commit of this checkout and whether its files are other than that commit's, as in
# `0123... false`. Outside a checkout, such as in a source archive, that is `unknown true`.
set -eu
unset CDPATH
cd "$(dirname "$0")/.."
# A hook and some tools set these, which have Git look at another repository.
unset $(git rev-parse --local-env-vars 2>/dev/null)
export GIT_NO_REPLACE_OBJECTS=1
if ! inside=$(git rev-parse --show-prefix 2>/dev/null) || [ -n "$inside" ]; then
	echo unknown true
	exit
fi
commit=$(git rev-parse HEAD)
changes=$(git status --porcelain --untracked-files=normal)
# Files Git was told not to compare, which it says nothing about above.
files=$(git ls-files -v)
if [ -n "$changes" ] || printf '%s\n' "$files" | grep -q '^[a-zS]'; then
	echo "$commit true"
else
	echo "$commit false"
fi
