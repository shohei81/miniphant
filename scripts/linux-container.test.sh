#!/usr/bin/env bash
# Checks when linux/test/container.sh starts and stops Docker Desktop, with a
# stand-in for docker: it is the user's, with containers of theirs in it.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script=$here/../linux/test/container.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Docker's state is the file `up`; what is asked of it goes to `log`.
# RUNNING is the restart policy of a container that runs, FAILS makes the
# command in ours fail, HANGS makes it wait. EMULATOR is a running Android
# emulator's process.
cat >"$tmp/docker" <<'EOF'
#!/bin/sh
cd "$(dirname "$0")"
case "$1 $2" in
"version "*) [ -e up ] ;;
"desktop version") ;;
"desktop status") echo '{"Status": "stopped"}' ;;
"desktop start") echo start >>log; touch up ;;
"desktop stop") echo stop >>log; rm -f up ;;
"image inspect") echo 1000000 ;;
"ps -q") [ $# -gt 2 ] || [ -z "$RUNNING" ] || echo theirs ;;
"inspect --format") echo "$RUNNING" ;;
"rm -f") echo "$3" | sed 's/[0-9]*$//' | sed 's/^/remove /' >>log ;;
"run --rm")
    case "$*" in
    *"du -sm"*) echo "1 /target" ;;
    *" work") [ -z "$FAILS" ] || exit 9; [ -z "$HANGS" ] || { touch hangs; exec sleep 30; } ;;
    esac ;;
esac
EOF
cat >"$tmp/pgrep" <<'EOF'
#!/bin/sh
[ -n "$EMULATOR" ] && echo "$EMULATOR"
EOF
chmod +x "$tmp/docker" "$tmp/pgrep"
export PATH="$tmp:$PATH" RUNNING="" FAILS="" HANGS="" EMULATOR=""

fail=0
expect() { # <what> <expected exit code> <expected log, in one line>
    local seen
    seen="$status $(tr '\n' ',' <"$tmp/log")"
    if [[ $seen == "$2 $3" ]]; then
        echo "ok $1"
    else
        echo "FAIL $1: expected '$2 $3', seen '$seen'" >&2
        fail=1
    fi
    rm -f "$tmp/up" "$tmp/log" "$tmp/hangs"
}
try() {
    touch "$tmp/log"
    status=0
    "$script" work >/dev/null 2>&1 || status=$?
}
ours="remove miniphant-linux-run-,"

try
expect "started here, stopped here" 0 "start,${ours}stop,"
touch "$tmp/up"
try
expect "running before, left alone" 0 "$ours"
FAILS=1 try
expect "stopped after a failure" 9 "start,${ours}stop,"
RUNNING=no try
expect "left to a container started meanwhile" 0 "start,$ours"
RUNNING=unless-stopped try
expect "a container Docker starts by itself does not count" 0 "start,${ours}stop,"
EMULATOR=77 try
expect "not started beside an emulator, which it would end" 1 ""
touch "$tmp/up"
EMULATOR=77 try
expect "used beside an emulator when it runs" 0 "$ours"

touch "$tmp/log"
HANGS=1 "$script" work >/dev/null 2>&1 &
pid=$!
for _ in $(seq 100); do
    [[ ! -e $tmp/hangs ]] || break
    sleep 0.1
done
kill -TERM "$pid"
status=0
wait "$pid" || status=$?
expect "stopped when interrupted" 143 "start,${ours}stop,"

exit "$fail"
