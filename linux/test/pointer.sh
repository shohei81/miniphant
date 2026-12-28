#!/bin/sh
# A day with the pointer alone, in the container of README.md: without Vim, and
# with clicks where things
# are. What a press or a release does to the widget under it a run with the
# keyboard does not see. Only texts are typed.
# Photographs in linux/target/pointer.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/pointer
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now light
printf 'keyboard = "standard"\n' >"$config"

lives() { # what is meant
    grep -q "^State:.[RSD]" "/proc/$app/status" && told 0 "$1" || told 1 "$1" "the app has ended"
}
# How many windows have a head.
windows() { python3 test/drive.py place | sed 's/.*in //'; }
# Clicks at a place of the screen: across, down, how often.
at() {
    xdotool mousemove "$1" "$2"
    sleep 0.2
    xdotool click --repeat "${3:-1}" --delay 80 1
    sleep 1
}
# steps: clicks the line of the steps, right of its words, and scrolls up to it
# where a long answer has pushed it out of the window.
steps() {
    for _ in $(seq 20); do
        # shellcheck disable=SC2046 # two numbers
        set -- $(python3 test/drive.py spot "Searched once" button)
        [ "${2:-0}" -gt 120 ] && break
        xdotool mousemove 1500 700 click 4
        sleep 0.3
    done
    at 2000 "${2:-0}"
}
state() { # of a switch: its name
    python3 test/drive.py read "check box" | grep "^check box.$1" | grep -q checked && echo on || echo off
}

run_app
sleep 2
press "Run agents on this computer"
shows "a click on a setting's row turns its switch" "Claude Max"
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

press "Message Claude Code"
say "Why does it fail?"
press Send
shows "a message is sent" "Searched once"
sleep 3
steps
python3 test/drive.py read button | grep "^button.Searched once" | grep -q expanded &&
    told 0 "the steps open wherever their line is clicked" ||
    told 1 "the steps open wherever their line is clicked" "they are shut"
shot steps
steps
press "Message Claude Code"
say "ask"
press Send
sleep 3
press "own screen" button
sleep 0.5
shows "the foot of the card leads to the agent's screen" "Leave the agent"
press "Leave the agent"
sleep 0.5
: >/tmp/typed
press "1: Yes" "option pane"
expect "an answer can be clicked" "1"
sleep 2

press "Show the changes"
sleep 1
shot changes
shows "the branch leads to the changes" "Back to 1 miniphant"
at 860 222 2
shows "two clicks on a file open it" "Back to changes"
press "Back to changes"
at 960 330 2
shot word
press "Back to 1 miniphant"
hides "the head leads back" "Back to"

press "Split to the right"
sleep 0.7
is "one window can be split" "$(windows)" 2
press "New session here" "option pane"
sleep 0.7
press dotfiles "option pane"
sleep 5
lives "another session starts there"
is "in two windows" "$(windows)" 2
shot split

press Menu button
press "All commands"
sleep 0.5
say "overview"
sleep 0.5
press "Overview of all sessions" "option pane"
sleep 0.7
lives "a command can be clicked"
shot overview
press "1 miniphant" button
sleep 0.5

# The button that ends one is there under the pointer.
# shellcheck disable=SC2046 # two numbers
xdotool mousemove $(python3 test/drive.py spot "2 dotfiles" button)
sleep 0.4
press "End session"
sleep 1.5
shot ended
hides "a session can be ended" "2 dotfiles"
# In the status line; the empty window says it, too.
at 1270 1604
sleep 4
shows "and a click on what is said undoes it" "2 dotfiles"

press Settings button
sleep 0.7
press Notifications button
sleep 0.5
before=$(state "Sessions waiting")
press "Sessions waiting for you" grouping
sleep 0.5
[ "$(state "Sessions waiting")" != "$before" ] && told 0 "a row turns its switch in the settings" ||
    told 1 "a row turns its switch in the settings" "it is $before still"
now=$(state "Sessions waiting")
press "Sessions waiting" "check box"
sleep 0.5
[ "$(state "Sessions waiting")" != "$now" ] && told 0 "and the switch does so once" ||
    told 1 "and the switch does so once" "it is $now still"
shot settings
press "Close settings"
lives "the day is over"
finish
