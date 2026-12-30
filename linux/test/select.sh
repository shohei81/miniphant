#!/bin/sh
# Selecting in a conversation with the pointer, in the container of README.md:
# from one text to another, and what the keys then copy. Photographs in
# linux/target/select; `select.sh dark` in the dark theme.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/select${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now "${1:-light}"

spot() { python3 test/drive.py spot "$1"; }
# From the middle of one text to that of another.
drag() {
    # shellcheck disable=SC2046 # two numbers each
    set -- $(spot "$1") $(spot "$2")
    xdotool mousemove "$1" "$2"
    sleep 0.2
    xdotool mousedown 1
    for step in 1 2 3 4 5 6 7 8; do
        xdotool mousemove $(($1 + ($3 - $1) * step / 8)) $(($2 + ($4 - $2) * step / 8))
        sleep 0.03
    done
    sleep 0.2
    xdotool mouseup 1
    sleep 0.4
}
clipboard() { xclip -o -selection "${1:-clipboard}" 2>/dev/null | tr '\n' '|'; }
empty() { printf none | xclip -i -selection clipboard; }
copied() { # what is meant, a pattern
    sleep 0.3
    clipboard | grep -qE "$2" && told 0 "$1" || told 1 "$1" "the clipboard has “$(clipboard)”"
    empty
}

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
sleep 6
key Escape
empty

drag "The build fails because" "The time is"
shot dragged
key y
copied "a drag goes from one text to another, and y copies it" '\|\|.*\|'
drag "The build fails because" "The time is"
clipboard primary | grep -q '||' && told 0 "the middle button pastes it" ||
    told 1 "the middle button pastes it" "it has “$(clipboard primary)”"
key Escape y y
copied "Escape drops it" 'target/`'
drag "The build fails because" "The time is"
key ctrl+shift+c
copied "so does what every terminal copies with" '\|\|'
drag "The build fails because" "The time is"
key c
sleep 0.4
say "why"
key Return
sleep 0.6
shot quoted
shows "c takes it along to the agent" "Added to your message"

# shellcheck disable=SC2046 # two numbers
xdotool mousemove $(spot "The build fails because") click --repeat 2 --delay 80 1
sleep 0.6
shot word
key y
copied "two clicks take a word" '^[a-z]+\.?$'

printf 'keyboard = "standard"\n' >"$config"
sleep 1.5
drag "The build fails because" "The time is"
key ctrl+c
copied "with the standard keyboard Ctrl+C copies it" '\|\|'
shot standard
finish
