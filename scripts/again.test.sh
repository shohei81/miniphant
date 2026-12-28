#!/usr/bin/env bash
# Checks scripts/again.sh with a stand-in for gh: only a run whose jobs had no
# machine is started again.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# `jobs` has the jobs that did not go well, `note-<id>` what GitHub says of one.
cat >"$tmp/gh" <<'EOF'
#!/bin/sh
cd "$(dirname "$0")"
case "$1 $2" in
"api "*/jobs*) cat jobs ;;
"api "*/annotations) id=${2%/annotations}; cat "note-${id##*/}" ;;
"run rerun") echo "$3 $4" >again ;;
esac
EOF
chmod +x "$tmp/gh"
export PATH="$tmp:$PATH"
echo "The job was not acquired by Runner of type hosted even after multiple attempts" >"$tmp/note-1"
cp "$tmp/note-1" "$tmp/note-2"
echo "Canceling since a higher priority waiting request for ci-CI-refs/heads/main exists" >"$tmp/note-3"
echo "Process completed with exit code 101." >"$tmp/note-4"

fail=0
expect() { # <what> <what is started again> <the jobs...>
    local what=$1 wanted=$2
    shift 2
    rm -f "$tmp/again"
    printf '%s\n' "$@" >"$tmp/jobs"
    "$here/again.sh" 99 >/dev/null
    local seen
    seen=$(cat "$tmp/again" 2>/dev/null || true)
    if [[ $seen == "$wanted" ]]; then
        echo "ok $what"
    else
        printf 'FAIL %s\nexpected: %s\nseen:     %s\n' "$what" "$wanted" "$seen" >&2
        fail=1
    fi
}
expect "no machine for one" "99 --failed" "1 0 cancelled Everything on a Mac"
expect "no machine for two" "99 --failed" "1 0 cancelled a" "2 0 cancelled b"
expect "ended by a newer push" "" "3 0 cancelled a"
expect "a failure beside it" "" "1 0 cancelled a" "4 12 failure b"
expect "a failure alone" "" "4 12 failure b"
expect "nothing" "" ""

printf '%s\n' "1 0 cancelled a" >"$tmp/jobs"
rm -f "$tmp/again"
"$here/again.sh" --dry-run 99 >/dev/null
if [[ -e $tmp/again ]]; then
    echo "FAIL a dry run starts nothing" >&2
    fail=1
else
    echo "ok a dry run starts nothing"
fi
exit "$fail"
