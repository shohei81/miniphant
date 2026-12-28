#!/bin/sh
# The way of somebody who has never seen Vim, with the standard keyboard: the
# first start, a session, a question in the middle of a sentence, a terminal, an
# editor, the lists and back, in the container of README.md. Photographs of each
# step in linux/target/standard; `standard.sh ja` does it in Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/standard${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start later "${1:-light}"

written() { # what is meant, all that is in the field
    got=$(python3 test/drive.py written || true)
    is "$1" "$got" "$2"
}
forget() { : >/tmp/typed; }

run_app
shot welcome 2
holds "the usual keyboard is chosen" "$config" '^keyboard = "standard"'
hides "and nothing speaks of a leader" "$(either "Leader" リーダー)"
key Return
sleep 5
shows "the agents have answered" "Claude Max"
key Tab Return
sleep 1.5
shot new-session
say "mini"
sleep 1
key Return
sleep 5
shot session
written "no letter of the folder got into the field" ""

# Letters and Esc in the field.
say "make a jk/ list"
key Escape Escape
written "Esc leaves the text alone" "make a jk/ list"
key ctrl+a ctrl+c
sleep 0.3
is "Ctrl+C copies what is selected" "$(xclip -o -selection clipboard)" "make a jk/ list"
written "and takes nothing" "make a jk/ list"
key Return
sleep 1
shot working
key Escape
sleep 0.6
shot stopped
sleep 4

# A question comes up while one writes.
say "ask"
key Return
sleep 0.4
say "and then the other thing"
sleep 3
shot asked-writing
written "the sentence is whole" "and then the other thing"
key Escape
sleep 1
shot asked-card
key Escape
sleep 0.5
shot asked-back
key Escape
sleep 1
key 1
sleep 4
shot answered

# Every place one opens, and Esc out of it.
for keys in F1 ctrl+shift+g ctrl+shift+p ctrl+shift+k ctrl+shift+n ctrl+alt+p ctrl+alt+f \
    ctrl+shift+f ctrl+comma; do
    key "$keys"
    shot "open-$(echo "$keys" | tr + -)" 1.2
    key Escape
    sleep 0.5
done
written "and the text is there still" "and then the other thing"
shot back

# The agent's own screen, and back.
key ctrl+alt+e
shot own-screen 1
key ctrl+alt+e
sleep 0.5

# A shell, an editor and a pager, which get everything but the app's keys.
key ctrl+alt+n
sleep 2
shot shell
say "more lib.rs"
key Return
sleep 1
key Return Return
sleep 0.5
shot more
say "q"
sleep 0.5
key ctrl+shift+f
sleep 0.6
say "miniphant"
key Return
shot found 0.6
key Escape Escape
sleep 0.4
say "echo live"
key Return
shot live 0.6
key alt+shift+Up
sleep 0.5
written "the window above has the keyboard" "and then the other thing"
key ctrl+shift+o
shot split 1
key Escape
sleep 0.5
key ctrl+shift+t
shot tab 1
key alt+1
sleep 0.5
shot first-tab
key ctrl+shift+b
shot no-sidebar
key ctrl+shift+b
sleep 0.5

# Everything is in the menu, too.
press "$(either Menu メニュー)" button
shot menu 0.8
press "$(either Session セッション)"
shot menu-session 0.8
key Escape Escape
sleep 0.5
say " more"
written "after the menu the field has the keyboard" "and then the other thing more"
finish
