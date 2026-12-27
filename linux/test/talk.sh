#!/bin/sh
# What a conversation tells beside what was said, in the container of
# README.md: messages that wait for a machine that is away, and the subagents
# at work. Photographs in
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

# A command longer than the window is read to its end before it is answered.
say "ask long"
key Return
shows "it asks" "$(either "May the agent do this?" 実行してよいですか)"
shot asks-long 1
xdotool windowsize "$window" 1100 1300
sleep 2
shows "the card says how much is below" "$(either " more lines" あと)"
shot asks-long-narrow
: >/tmp/typed
key Return
shows "Enter reads on" "$(either "read on" 続きを読む)"
is "and allows nothing that was not on show" "$(read_so_far)" "b''"
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do key ctrl+d; done
shows "the keys lead to its end" "$(either "The end" ここまで)"
shot asks-long-end
is "and answer nothing" "$(read_so_far)" "b''"
key Return
expect "then Enter gives the marked answer" "1"
xdotool windowsize "$window" 2560 1640
sleep 1

# Its agent rests, and those it started go on.
say "agents"
key Return
shows "the foot says how many work" "$(either "2 subagents at work" "サブエージェント 2 件が作業中")"
shot crew 5
key Escape space a t
shot crew-list 3
hides "their list stands in the place of the conversation" "$(either "at work" "が作業中")"
xdotool windowsize "$window" 1100 1300
shot crew-list-narrow 1
xdotool windowsize "$window" 2560 1640
sleep 0.5
key g g Return
shot subagent 3
key g d
sleep 1
key q q q
sleep 0.5
key ctrl+w k z R bracketleft bracketleft bracketleft bracketleft j ctrl+v
shot beside 3
key q
key i
say "end"
key Return
sleep 6
hides "nobody works any more" "$(either "subagents at work" "が作業中")"
key Escape space a t
shot crew-done 3
finish
