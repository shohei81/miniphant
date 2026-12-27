#!/bin/sh
# What a conversation tells beside what was said, in the container of
# README.md: messages that wait for a machine that is away. Photographs in
# linux/target/talk; `talk.sh dark` in the dark theme, `talk.sh ja` in
# Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/talk${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now "${1:-light}"
run_app
sleep 2
key Return
shows "the agents have answered" "Claude Max"
key space a n
sleep 0.7
say "mini"
key Return
sleep 4
say "Why does it fail?"
key Return
sleep 5

# The hub is restarted: its sessions go on, and what is sent meanwhile waits.
kill "$(cat /tmp/hub.pid)"
sleep 1.5
say "Then write the test"
key Return
say "And commit it"
key Return
waits=$(either "Sends once connected" "接続したら送信")
shows "what is sent without a connection waits" "$waits"
shot waits 1
key Escape space a e
sleep 0.5
shot taken-back
shows "a key takes the last one back" "INSERT"
key Return
xdotool windowsize "$window" 1100 1300
shot waits-narrow 1
xdotool windowsize "$window" 2560 1640
: >/tmp/typed
MPHANT_HOME="$HOME/.mphant" MPHANT_LISTEN=127.0.0.1:4747 SHELL=/bin/bash \
    setsid "$bin/mphd" >>/tmp/hub.log 2>&1 </dev/null &
sleep 9
expect "both go out in order once it is back" 'And commit it\x1b[201~\r'
hides "nothing waits any more" "$waits"
shot sent 6
finish
