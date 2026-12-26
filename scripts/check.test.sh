#!/usr/bin/env bash
# Checks scripts/check.sh: that it stops at the first failure with that
# failure's exit code, and accounts for every part at the end.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Stands in for just: a part named fail fails.
cat >"$tmp/just" <<'EOF'
#!/bin/sh
echo "ran $1"
[ "$1" != fail ] || exit 7
EOF
chmod +x "$tmp/just"

fail=0
expect() { # <what> <expected> <seen>
    if [[ $2 == "$3" ]]; then
        echo "ok $1"
    else
        printf 'FAIL %s\nexpected:\n%s\nseen:\n%s\n' "$1" "$2" "$3" >&2
        fail=1
    fi
}
# The summary, without its times.
summary() { sed -n '/^$/h;//!H;$x;$p' <<<"$1" | sed -E 's/ +[0-9]+s/ _/;s/ +/ /g;/^$/d;s/ $//'; }

status=0
out=$("$here/check.sh" "$tmp/just" one two) || status=$?
expect "all pass" "0
one _ ok
two _ ok
total _" "$status
$(summary "$out")"

status=0
out=$("$here/check.sh" "$tmp/just" one fail three) || status=$?
expect "stops at a failure" "7
one _ ok
fail _ FAILED
three - not run
total _" "$status
$(summary "$out")"
if [[ $out == *"ran three"* ]]; then
    expect "runs nothing after it" "" "ran three"
fi

exit "$fail"
