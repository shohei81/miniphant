#!/bin/sh
# Types Japanese with an input method in the container of README.md: into the
# text field, a picker and a terminal. Return, Escape, Space and the arrows
# are the input method's while it composes. Photographs in
# linux/target/composing.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/composing
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now light
# shellcheck source=linux/test/japanese.sh
. test/japanese.sh
run_app
sleep 2
key Return
shows "the agents have answered" "Claude Max"

# In a picker.
key space a n
sleep 1
key ctrl+space
say "ronbun"
key space
shot picker 0.8
key Return
shot picker-taken 0.8
shows "Return takes the word, not the row" "PICK"
shows "the word filters" "論文"
say "a"
key Escape
sleep 0.5
shows "Escape leaves the word, not the picker" "PICK"
key ctrl+space
key BackSpace BackSpace
say "mini"
key Return
sleep 4

# In the text field.
key ctrl+space
say "nihongo"
key space
shot field 0.8
key Return
sleep 0.5
expect "Return takes the word and sends nothing" ""
say "kaku"
key Escape
sleep 0.5
shows "Escape leaves the word, not Insert" "INSERT"
shot field-taken
key Return
expect "then Return sends" '\xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e\x1b[201~\r'

# After a colon: the name is letters, what follows it is not.
sleep 5
key Escape
key colon
sleep 0.5
key ctrl+space
say "Rename"
key space
say "ronbun"
key space
shot line 0.8
key Return
sleep 0.5
say "3"
sleep 0.3
key Return
shows "a command is typed past the input method, what follows it is not" "論文3"
# The keys of v and s, then of o, n, l and y, which have other letters here.
setxkbmap ru
sleep 0.5
key colon
sleep 0.5
xdotool key --delay 60 55 39
shot line-russian 0.8
key Return
sleep 1
is "so it is on a layout that is not Latin" "$(python3 test/drive.py place | sed 's/.* in //')" "2"
key colon
sleep 0.5
xdotool key --delay 60 32 57 46 29
key Return
setxkbmap us
sleep 1
key i
sleep 0.5

# In the agent's own terminal.
key ctrl+space Escape
sleep 0.5
key space a c
sleep 1.5
key i
sleep 0.3
key ctrl+space
: >/tmp/typed
say "tesuto"
key space
shot terminal 0.8
expect "nothing of it reaches the agent before" ""
key Return
expect "then the word does, without the Return" '\xe3\x83\x86\xe3\x82\xb9\xe3\x83\x88'
finish
