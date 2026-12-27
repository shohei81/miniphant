#!/bin/sh
# Types what one types by habit, in the container of README.md, and checks
# where it leads: a line after `:`, the ways back from every screen, a split
# filled with one key, a session that ended and is at its place again.
# Photographs of each state in linux/target/flow, and the ways back as a table
# in ways.txt beside them; `flow.sh dark`, `flow.sh tokyo` and `flow.sh ja` do it
# in the dark theme, in the colours of a Ghostty configuration and in Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/flow${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now "${1:-light}"

line() { # what is typed after the colon
    key colon
    sleep 0.3
    say "$1"
    key Return
    sleep 0.6
}
place() { python3 test/drive.py place; }
at() { # what is meant, a pattern the status line has
    got=$(place)
    # shellcheck disable=SC2254 # a pattern it is
    case $got in
    $2) told 0 "$1" ;;
    *) told 1 "$1" "“$got”" ;;
    esac
}
written() { # what is meant, a text in the field
    python3 test/drive.py written | grep -qF "$2" && told 0 "$1" || told 1 "$1" "the field has not “$2”"
}
not_read() { # what is meant: the agents read nothing since `forget`
    sleep 0.4
    is "$1" "$(read_so_far)" "b''"
}
forget() { : >/tmp/typed; }
sessions() { pgrep -fc "$HOME/bin/claude" || true; }
# How many windows have a head.
windows() { place | sed 's/.* in //'; }
changes=$(either changes 変更)
back=$(either back 戻る)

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
sleep 7
shot writing
at "the keys of the moment are on show" "INSERT*1 miniphant*esc*@*"
key Escape
shot composer-normal
at "in Normal mode others are" "NORMAL*1 miniphant*^k*"
key ctrl+k
shot messages
at "the messages have theirs" "NORMAL*yy*"
key ctrl+j

# 1. A line after the colon takes everything up to Return.
forget
key i
say "ask"
key Return
sleep 2.5
shows "the agent asks" "rm -rf target/"
forget
say ":q"
shot line-on-card
key Return
not_read ":q and Return answer no card"
shows "it asks still" "rm -rf target/"
shot last-window-stays
say "word"
key Return
not_read "nor does a word that ends in Return"
sleep 1
key 3
expect "its own number does" "3"
sleep 1.5
key i
say "a draft"
key Escape
forget
line wq
not_read ":wq sends no draft"
written "the draft is there" "a draft"
line "bnonsense"
shot no-such-command
not_read "what is no command goes nowhere"
key Escape
key ctrl+l ctrl+j
not_read "a control key goes to no agent"
key c c Escape
forget
line "vs"
sleep 0.5
at ":vs asks what comes there" "PICK*"
not_read ":split writes nothing into the field"
shot split
key Escape
sleep 0.5
is "Escape takes the split back" "$(windows)" 0

# 6. A reflex stops nothing and loses nothing.
key i
say "work"
key Return
sleep 1
forget
key Escape Escape Escape
sleep 0.5
not_read "Escape does not stop the agent"
shot escape-twice
key ctrl+c
expect "Ctrl+C in Normal does" '\x03'
sleep 1.5
key i
say "kept for later"
key ctrl+c
is "Ctrl+C in Insert empties the field" "$(python3 test/drive.py written)" ""
key Escape u
sleep 0.4
written "and u brings it back" "kept for later"
key d d Escape

# 2. One way back from everywhere, to the line one left.
key space g d
sleep 1
key 6 j
shot changes
at "the changes are on show, and how to leave them" "NORMAL*miniphant*$changes*$back*"
key 4 j Return
sleep 1
shot file
at "a file is" "NORMAL*lib.rs*$back*"
shows "its head leads back to the changes" "$(either "Back to $changes" "${changes}に戻る")"
key ctrl+o
sleep 0.8
at "Ctrl+O leads back to the changes" "NORMAL*$changes*"
key ctrl+i
sleep 0.8
at "Ctrl+I, which is not Tab, forward again" "NORMAL*lib.rs*"
xdotool mousemove 1600 900 click 8
sleep 0.8
at "the back button of a mouse leads back" "NORMAL*$changes*"
xdotool click 9
sleep 0.8
at "and the one beside it forward" "NORMAL*lib.rs*"
press "$(either "Back to $changes" "${changes}に戻る")" button
sleep 0.4
at "a click on the way back, the first after those, goes it" "NORMAL*$changes* 11,*"
key Return
sleep 0.8
key q
sleep 0.8
at "q too, one step" "NORMAL*$changes* 11,*"
key q
sleep 0.5
at "then to the conversation" "NORMAL*fix-clean*"

# 12. What waits names its key.
key space a n
sleep 0.7
say "dotfiles"
key Return
sleep 4
say "ask"
key Return
sleep 2.5
line "b 1"
at ":b 1 goes to a session" "NORMAL*1 miniphant*"
at "the dot has its key" "* aa*"
shot waiting
line "cn"
sleep 0.5
at ":cn to the one that waits" "NORMAL*2 dotfiles*"
key 3
sleep 1.5
key Escape
sleep 0.3
key ctrl+asciicircum
sleep 0.5
at "Ctrl+^ to the one before" "NORMAL*1 miniphant*"
key ctrl+6
sleep 0.5
at "and Ctrl+6 back" "*2 dotfiles*"
key ctrl+asciicircum
sleep 0.5
key space g d
sleep 0.7
key 7 j
key space b b
sleep 0.5
at "the one before, from the changes too" "NORMAL*2 dotfiles*"
key ctrl+o
sleep 0.8
at "and back to them, at the line one left" "NORMAL*$changes* 8,*"
key q
sleep 0.4

# 4. A split is filled with one key.
key ctrl+w v
sleep 0.8
shot split-to-fill
key Return
sleep 0.8
is "a split is filled" "$(windows)" 2
at "with the session that was there before" "NORMAL*2 dotfiles*"
shot side-by-side
line "tabnew"
sleep 0.5
key Escape
line "b 2"
at ":b goes to where it is" "NORMAL*2 dotfiles*"
line "tabn"
sleep 0.5
key space f b
sleep 0.7
say "dot"
sleep 0.5
key Return
sleep 0.8
is "Return fills an empty window, from another tab too" "$(windows)" 0
at "with what was chosen" "NORMAL*2 dotfiles*"
shot moved-here
line "tabo"
line "b 1"
line "vs 2"
at "two sessions are beside each other" "NORMAL*2 dotfiles*"
is "in two windows" "$(windows)" 2
key ctrl+h
at "Ctrl+H goes to the left" "NORMAL*1 miniphant*"
key ctrl+l
at "Ctrl+L to the right" "NORMAL*2 dotfiles*"

# 11c. What nobody sees of an agent has nothing to do with its window.
small() { # how many agents have less room than their screen needs
    for agent in $(pgrep -f "$HOME/bin/claude"); do
        stty -F "/proc/$agent/fd/0" size
    done 2>/dev/null | awk '$1 < 24 || $2 < 80' | wc -l
}
key ctrl+w 2 0 bar
sleep 3
is "agents keep their size behind narrow conversations" "$(small)" 0
at "which stay conversations" "NORMAL*2 dotfiles*"
shot narrow-agent
key ctrl+w equal
key i
say "/config"
key Escape Return
sleep 3.5
own=$(either "a screen of its own" "独自の画面を表示")
at "what one asked the agent for comes up" "PROGRAM*"
key ctrl+backslash ctrl+n
sleep 0.8
shows "that an agent shows something of its own is said" "$own"
shot notice
press "$own" button
sleep 0.5
at "a click opens it" "PROGRAM*"
key ctrl+backslash ctrl+n
sleep 0.8
shows "and it stays in reach" "$own"
key Tab
sleep 0.8
at "of its key, too" "PROGRAM*"
key Escape
sleep 2
hides "until the agent has done with it" "$own"
at "and the conversation is back" "NORMAL*2 dotfiles*"

# 3. and 5. A session ends, and comes back where it was.
key colon
sleep 0.3
say "kill"
shows "who looks for kill finds the end of a session" "$(either "End session" "セッションを終了")"
shot kill
key Escape Escape
sleep 0.4
key space b d
sleep 1.5
is "an ended session leaves its window" "$(windows)" 2
shows "and it is said how to undo that" "$(either "has ended" "は終了しました")"
shot ended
key space b u
sleep 4
is "it is back in its window" "$(windows)" 2
at "at its place, with its number" "*2 dotfiles*"
shot reopened

# 7. Out of whatever runs in a terminal.
key Escape
sleep 0.3
line "on"
line "te"
sleep 2.5
say "python3 -c 'print(\"\\x1b[?1049h full screen\"); input()'"
key Return
sleep 2
at "a program has the keys, and the way out stands beside it" "PROGRAM*\\\\ ^n*"
shot program
key ctrl+backslash ctrl+n
sleep 0.8
at "Ctrl+\\ Ctrl+N leads out" "NORMAL*"
shot program-left
line "clo"

# 8. and 10. The sidebar with the keyboard, and who is who in it.
line "b 1"
key space s
sleep 0.5
shot sidebar
at "the sidebar has its keys" "NORMAL*$back*dd*"
key shift+v j
sleep 0.4
shot sidebar-selected
key Escape Escape
key q
sleep 0.4
line "ls"
sleep 0.6
shot overview
before=$(sessions)
line "x"
is ":x in the overview ends none" "$(sessions)" "$before"
line "b 1"

# 11. Hesitation does nothing.
key ctrl+k g g j j
sleep 0.3
key y
sleep 1
key c
sleep 0.5
is "y, a pause and c copy the code" "$(xclip -selection clipboard -o)" "cargo clean -p mphantd && cargo test -p mphantd"
key space
sleep 0.6
shot hints
key BackSpace
sleep 0.3
key g question
sleep 0.8
shot keys-here
at "g? lists the keys of this place" "NORMAL*$back*"
key q
sleep 0.5
key space question
sleep 0.8
shot keys-all
key q
sleep 0.4

# The table: what each key does on each screen, in the right one of two
# windows. B back, b back by one of several steps, W the window closes,
# - nothing, A the agent got it.
key ctrl+j
open_screen() { # its name
    case $1 in
    composer) ;;
    messages) key ctrl+k ;;
    changes) key space g d ;;
    file) key space g d && sleep 0.7 && key 1 0 j Return ;;
    folder) key space e ;;
    steps) key space a x ;;
    subagents) key space a t ;;
    overview) key space b l ;;
    keys) key space question ;;
    diagnostics) key space m i ;;
    sidebar) key space s ;;
    sessions) key space f b ;;
    esac
    sleep 0.8
}
reset() {
    key Escape
    # Mostly it is one step.
    [ -z "$base" ] || ! key q || [ "$(state)" != "$base" ] || return 0
    line "tabo"
    line "on"
    line "b 2"
    line "vs 1"
    key ctrl+w l
    sleep 0.2
}
# Without the keys of the moment, the place in a text and what goes by itself.
state() { place | sed -E 's/ ([+−][0-9]|(write|back|close|send|open|stop|入力|戻る|閉じる|送信|開く|止める), ).* in / in /'; }
base=
wrong=0
: >"$out/ways.txt"
row() { # a screen, then what each of the seven keys is to do
    screen=$1
    shift
    printf '%-12s' "$screen" >>"$out/ways.txt"
    for typed in q Escape ctrl+o ctrl+w\ c :q ctrl+c; do
        wanted=$1
        shift
        reset
        base=$(state)
        forget
        open_screen "$screen"
        there=$(state)
        case $typed in
        :q) line q ;;
        # shellcheck disable=SC2086 # keys, one after the other
        *) key $typed ;;
        esac
        sleep 0.6
        now=$(state)
        count=${now##* in }
        if [ "$(read_so_far)" != "b''" ]; then
            did=A
        elif [ "$count" -lt 2 ]; then
            did=W
        elif [ "$now" = "$there" ]; then
            did=-
        elif [ "$now" = "$base" ]; then
            did=B
        else
            did=b
        fi
        printf '%-6s' "$did" >>"$out/ways.txt"
        [ "$did" = "$wanted" ] || {
            echo "FAIL  $typed in $screen: $did, not $wanted: “$there” to “$now”"
            wrong=1
        }
    done
    echo >>"$out/ways.txt"
}
printf '%-12s%-6s%-6s%-6s%-6s%-6s%-6s\n' "" q Esc C-o "C-w c" :q C-c >"$out/ways.txt"
#   screen, then q Esc C-o C-w c :q C-c
# In a conversation Ctrl+O leads to the window one came from. The keys and the
# diagnostics have a window of their own: q closes it, Ctrl+O only leaves it.
row composer - - b W W -
row messages - - b W W -
row changes B - B W B -
row file b - b W b -
row folder B - B W B -
row steps B - B W B -
row subagents B - B W B -
row overview B - B W B -
row keys B - b B B -
row diagnostics B - b B B -
row sidebar B B b B B B
cat "$out/ways.txt"
told "$wrong" "every screen has its way back" "see above"

# Long names in narrow windows.
reset
line "Rename a session with a name that is far too long for its place"
sleep 0.5
xdotool windowsize "$window" 1900 1300
sleep 1
key space g d
shot narrow 1
key q
key space s
shot narrow-sidebar 0.6
key Escape q
sleep 0.3
line "on"
key ctrl+w v
shot narrow-split 1
key Escape
xdotool windowsize "$window" 1300 1300
sleep 1
key space g d
shot narrower 1
key q colon
shot narrower-line 0.8
key Escape
line "h jump"
shot narrower-keys 1
key q
line "se wrap"
line "e lib.rs"
key 3 0 j
shot narrower-wrapped 0.8
line "se nowrap"
key q
xdotool windowsize "$window" 2560 1640
sleep 0.5
key space comma
sleep 0.6
python3 test/drive.py click "$(either Keys キー)"
shot settings-keys 1
key Escape
sleep 0.4

# 13. A shell is in the mode in which one left it, and in Normal while its
# machine is away.
line "on"
line "te"
sleep 2.5
key Escape
sleep 0.4
line "ls"
key q
sleep 0.5
at "q leads from the overview to a shell in Normal" "NORMAL*shell*"
key k k
sleep 0.4
at "whose text is there for a cursor" "NORMAL*shell*"
shot shell-come-back
key i
sleep 0.4
at "i types into it" "INSERT*shell*"
kill "$(cat /tmp/hub.pid)"
sleep 2
at "without its machine it is in Normal" "NORMAL*shell*"
shot shell-away
line "b 1"
at "where a line runs" "NORMAL*claude 1 *"
finish
