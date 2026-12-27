#!/bin/sh
# Two machines, in the container of README.md: which one a window is on can be
# seen in every head and in the status line, beside a branch and where it is
# narrow; and what is asked for on one that is away is done when it is back,
# wherever one is by then. Photographs in linux/target/machines; `machines.sh dark`
# in the dark theme, `machines.sh ja` in Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/machines${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now "${1:-light}"

line() { # what is typed after the colon
    key colon
    sleep 0.4
    say "$1"
    key Return
    sleep 0.8
}
at() { # what is meant, a pattern the status line has
    got=$(python3 test/drive.py place)
    # shellcheck disable=SC2254 # a pattern it is
    case $got in
    $2) told 0 "$1" ;;
    *) told 1 "$1" "“$got”" ;;
    esac
}
hub() {
    MPHANT_HOME=/tmp/studio/.mphant MPHANT_LISTEN=127.0.0.1:4848 PATH="/tmp/studio/bin:$PATH" \
        setsid "$bin/mphd" >>/tmp/studio/hub.log 2>&1 </dev/null &
    echo $! >/tmp/studio/pid
}
away() {
    kill "$(cat /tmp/studio/pid)"
    sleep 3
}
appears() { # what is meant, a text that comes up within a minute
    for _ in $(seq 60); do
        ! python3 test/drive.py has "$2" || break
        sleep 1
    done
    shows "$1" "$2"
}
# The machines the heads begin with, from the left.
named() {
    python3 test/drive.py tree | grep -A3 "tool bar" | grep -oE "label '(studio|$(hostname -s))'" |
        cut -d"'" -f2 | tr '\n' ' '
}
waits=$(either "waits for studio" "studioに接続したら")
leads=$(either "leads there" "で移動できます")

run_app
sleep 2
key Return
shows "the agents have answered" "Claude Max"
key space a n
sleep 0.7
say "mini"
key Return
sleep 5
key Escape
at "with one machine none is named" "NORMAL claude 1 miniphant*"

MPHANT_HOME=/tmp/studio/.mphant "$bin/mphd" pair >/tmp/pair.log 2>&1 &
until grep -q 'mphant://pair/' /tmp/pair.log; do sleep 0.2; done
grep -o 'mphant://pair/[A-Za-z0-9_-]*' /tmp/pair.log | head -1 | tr -d '\n' | xclip -selection clipboard
key space m a
sleep 0.7
key ctrl+p
sleep 0.4
key Return
sleep 2
key Return
sleep 1
key Escape
at "with two this computer is" "NORMAL claude $(hostname -s) 1 miniphant*"
shot this-computer
line "tabnew"
key space a n
sleep 0.7
key ctrl+r
sleep 0.4
say "studio"
key Return
sleep 0.8
say "mini"
sleep 0.4
key Return
sleep 6
key Escape
at "and studio, before the session and its branch" "NORMAL claude studio 2 miniphant*fix-clean*"
line "vs 1"
key ctrl+h
sleep 0.5
is "both heads name theirs beside the branch" "$(named)" "studio $(hostname -s) "
shot heads
key ctrl+w 1 8 bar
sleep 1
is "also where it is narrow" "$(named)" "studio $(hostname -s) "
shot narrow
key ctrl+w equal

away
at "it is named while it is away, too" "NORMAL claude studio 2 miniphant*"
shot away
key space t n
sleep 0.6
shows "a terminal waits" "$waits"
line "b 1"
line "tabnew"
line "b 1"
key i
say "Hello"
shows "and goes on waiting elsewhere" "$waits"
shot waits
hub
appears "it is there once studio is" "$leads"
shot came
at "while one writes on" "INSERT*"
key Escape
key 1 g t
sleep 2
at "where it was asked for" "* in 3"
shot where

# An undo, asked for in a window of the other machine.
key ctrl+backslash ctrl+n
sleep 0.5
line "bd! 3"
sleep 1
key 2 g t
line "tabonly"
away
key space b u
sleep 0.6
shows "an undo waits" "$waits"
shot undo-waits
line "tabnew"
hub
appears "and is done from another tab" "$leads"
hides "nothing waits any more" "$waits"
shot undone
finish
