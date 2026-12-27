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

# In the agent's own terminal.
sleep 5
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
