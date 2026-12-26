#!/usr/bin/env bash
# `just check`: runs the recipes named after the path of just itself, stops
# at the first that fails, and says at the end how long each took.
set -euo pipefail

just=$1
shift
parts=("$@")
lines=()
part=
began=0

report() {
    local status=$?
    if [[ -n $part ]]; then
        lines+=("$(printf '%-15s %5ds  %s' "$part" $((SECONDS - began)) "$([[ $status -ge 128 ]] && echo interrupted || echo FAILED)")")
    fi
    local left
    for left in "${parts[@]:${#lines[@]}}"; do
        lines+=("$(printf '%-15s %6s  not run' "$left" -)")
    done
    printf '\n'
    printf '%s\n' "${lines[@]}"
    printf '%-15s %5ds\n' total "$SECONDS"
    exit "$status"
}
trap report EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

for part in "${parts[@]}"; do
    printf '\n== %s\n' "$part"
    began=$SECONDS
    "$just" "$part"
    lines+=("$(printf '%-15s %5ds  ok' "$part" $((SECONDS - began)))")
    part=
done
