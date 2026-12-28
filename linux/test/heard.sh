#!/bin/sh
# What somebody hears who does not see the app, in the container of README.md:
# asks the accessibility bus, as a screen reader does, what the conversation, the
# changes, a file, the agent's terminal and a card say, and writes down what the
# app has it say by itself. All that was said is in linux/target/heard/said.txt.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/heard
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now light
said=$out/said.txt
: >"$said"
run_app
python3 test/drive.py listen "$said" &
listener=$!
trap 'kill $app $listener 2>/dev/null || true' EXIT

# reads <what is meant> <role> <pattern>: a node of that role that is on show has
# the pattern in what is known of it.
reads() {
    python3 test/drive.py read "$2" >/tmp/read
    holds "$1" /tmp/read "$3"
}
# hears <what is meant> <pattern>: it was said since `quiet`, once.
hears() {
    sleep 0.7
    times=$(tail -n +"$((heard + 1))" "$said" | grep -c "$2" || true)
    [ "$times" = 1 ] && told 0 "$1" ||
        told 1 "$1" "said $times times: $(tail -n +"$((heard + 1))" "$said" | tr '\n' '|')"
}
# unheard <what is meant> <pattern>: it was not said since `quiet`.
unheard() {
    tail -n +"$((heard + 1))" "$said" >/tmp/heard
    lacks "$1" /tmp/heard "$2"
}
# types <what is meant> <pattern>: the field with the keyboard, or what is chosen
# in its list, has the pattern in what is known of it.
types() {
    python3 test/drive.py field >/tmp/field
    holds "$1" /tmp/field "$2"
}
quiet() {
    sleep 0.5
    heard=$(wc -l <"$said")
}
heard=0

sleep 2
key Return
shows "the agents have answered" "Claude Max"
quiet
key space a n
sleep 0.7
say "mini"
hears "what is chosen in a list is said" "^miniphant"
types "the field of a list is one, with its label and its text" "New session.*mini$"
types "and leads to the row that is chosen" "option pane	miniphant.*selected"
key Return
sleep 4
say "Why does it fail?"
quiet
key Return
sleep 7
hears "that the agent has finished is said" "^1 miniphant is done\|^miniphant is done"
is "and nothing for each word and step on the way" "$(($(wc -l <"$said") - heard))" 1

# The conversation.
reads "a message is an article of who wrote it" article "You"
reads "so is an answer" article "Claude Code"
reads "its text can be read" label "removes only what this build made"
reads "a heading is one" heading "What I changed"
reads "code says that it is" grouping "Code, sh"
reads "a table has its cells" "table cell" "38 s"
reads "its buttons have names" button "Copy"
quiet
key Escape ctrl+k
hears "the messages say what the cursor is on" "^Claude Code: The build fails because target/ is stale"
is "they have the keyboard, by their name" "$(python3 test/drive.py focus)" "Conversation: miniphant"
quiet
key bracketleft bracketleft
hears "a key says where it leads" "^Searched once, read 1 file.*, folded"
quiet
key Return
hears "steps that open say so" "^Searched once, read 1 file.*, open"
quiet
key j
hears "a step is said" "^Grep, rm -rf"
reads "and marked as chosen" "list item" "Grep, rm -rf.*selected"
key j j
quiet
key Return
hears "what went into it and came out" "cargo clean -p"
key i
sleep 0.5

# A card.
quiet
say "ask long"
key Return
sleep 3
hears "a card is said with all of its command" "Bash command.*the very last one.*1: Yes.*3: No, and tell Claude"
unheard "nor is one sent to the agent's screen while it is read" "own screen"
reads "it is an alert" alert "Bash command.*the very last one"
reads "with its answers" "option pane" "Yes, and do not ask again for: rm -rf target/"
quiet
key Down
hears "another answer is said" "^2: Yes, and do not ask again"
quiet
key 1
sleep 2
unheard "nor after the answer" "own screen"

# The changes, and a file.
key Escape
quiet
key space g d
sleep 1.5
is "the changes have the keyboard, by their name" "$(python3 test/drive.py focus)" "Changes"
reads "their text says what came" text "+cargo clean -p"
reads "and what went" text "[-]rm -rf target"
key 6 j
quiet
key j
sleep 0.5
is "the caret is on the line" "$(python3 test/drive.py caret)" "$(tail -1 "$said" | sed 's/^added: /+/; s/^removed: /-/')"
hears "which is said" "."
key Return
sleep 1.5
is "a file has the keyboard, by its path" "$(python3 test/drive.py focus)" "lib.rs"
reads "all of it can be read" text "const LINE_1: .*⏎const LINE_199: .*⏎const LINE_400:"
key q q
sleep 0.5

# The agent's own terminal.
key space a c
sleep 1.5
reads "the agent's terminal has a name and its text" terminal "Terminal: miniphant.*removes only what"
key Escape
sleep 0.7
key space a c
sleep 0.7

# The line after a colon, and a search.
key Escape colon
sleep 0.5
say "vs"
sleep 0.5
types "the line is a field, too" "^text	Commands.*vs$"
types "with the command that is chosen" "^option pane	.*selected"
key Escape
sleep 0.3
key space g d
sleep 1
key slash
sleep 0.3
say "clean"
sleep 0.3
types "so is a search" "^text	Search.*clean$"
key Escape
sleep 0.3
key q
sleep 0.5

# Another session waits, and the sidebar.
key space a n
sleep 0.7
say "dotfiles"
key Return
sleep 4
say "ask"
quiet
key Return
key Escape colon
sleep 0.2
say "b 1"
key Return
sleep 3
hears "that another session waits is said" "dotfiles is waiting for you"
key space s
quiet
key j
hears "the sidebar says where the cursor is" "dotfiles.*waits for you"
finish
