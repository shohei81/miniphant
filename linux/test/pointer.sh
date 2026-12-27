#!/bin/sh
# Clicks through the app in the container of README.md, where things
# are. What a press or a release does to the widget under it a run with the
# keyboard does not see.
# Photographs in linux/target/pointer.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/pointer
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now light
printf '[agents]\nvim = false\n' >>"$config"

lives() { # what is meant
    grep -q "^State:.[RSD]" "/proc/$app/status" && told 0 "$1" || told 1 "$1" "the app has ended"
}

run_app
sleep 2
press "Run agents on this computer" "check box"
shows "the agents have answered" "Claude Max"
press Start button

# Every kind of list.
sleep 0.7
press miniphant "option pane"
sleep 5
lives "a folder of the new session can be clicked"
shows "and the session starts there" "Message Claude Code"
say "/comp"
sleep 1
press "/compact" "option pane"
sleep 2
lives "so can an offer of the composer"
key ctrl+c
press "Change effort"
sleep 0.5
press Medium "option pane"
sleep 1
lives "so can what the agent runs with"

finish
