#!/bin/sh
# Goes through the app with the keyboard, in the container of README.md:
# starts a session, splits, reads, searches; checks what reached the agent
# and what did not, and what a screen reader is told; and leaves a photograph
# of each step in linux/target/scene. `scene.sh dark` does it in the dark
# theme, `scene.sh tokyo` in the colours of a Ghostty configuration.
set -eu
cd "$(dirname "$0")/.."
bin=${CARGO_TARGET_DIR:-/target}/debug
out=$PWD/target/scene${1:+-$1}
rm -rf "$out" && mkdir -p "$out"
cargo build --manifest-path ../Cargo.toml -q -p mphantd
cargo build -q --bins --examples
# shellcheck source=linux/test/session.sh
. test/session.sh
test/hub.sh

mkdir -p "$XDG_CONFIG_HOME/miniphant"
theme=${1:-light}
rm -rf "$XDG_CONFIG_HOME/ghostty"
if [ "$theme" = tokyo ]; then
    theme=dark
    mkdir -p "$XDG_CONFIG_HOME/ghostty/themes"
    printf 'theme = Tokyo Night\nfont-family = DejaVu Sans Mono\n' >"$XDG_CONFIG_HOME/ghostty/config"
    {
        printf 'background = 1a1b26\nforeground = c0caf5\ncursor-color = c0caf5\n'
        n=0
        for colour in 15161e f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff a9b1d6 \
            414868 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff c0caf5; do
            printf 'palette = %d=#%s\n' "$n" "$colour"
            n=$((n + 1))
        done
    } >"$XDG_CONFIG_HOME/ghostty/themes/Tokyo Night"
fi
printf '{"theme": "%s"}' "$theme" >"$XDG_CONFIG_HOME/miniphant/app.json"
rm -f "$XDG_CONFIG_HOME/miniphant/config.toml" /tmp/typed
touch /tmp/typed

number=0
shot() {
    sleep "${2:-0.6}"
    number=$((number + 1))
    import -window root "$out/$(printf %02d $number)-$1.png"
}
key() { xdotool key --delay 60 "$@"; }
say() { xdotool type --delay 40 "$1"; }
# What the agent read since the last look, as Python writes bytes.
read_so_far() { python3 -c 'print(open("/tmp/typed", "rb").read())'; }
expect() { # what is meant, the bytes expected at the end
    sleep 0.5
    if python3 -c 'import sys; sys.exit(not open("/tmp/typed","rb").read().endswith(eval("b\"" + sys.argv[1] + "\"")))' "$2"; then
        echo "ok    $1"
    else
        echo "FAIL  $1: the agent read $(read_so_far)"
        failed=1
    fi
}
shows() { # what is meant, a text in the name of something on show
    if python3 test/drive.py has "$2"; then
        echo "ok    $1"
    else
        echo "FAIL  $1: nothing says “$2”"
        failed=1
    fi
}
hides() { # what is meant, a text that is not there
    if python3 test/drive.py has "$2"; then
        echo "FAIL  $1: something says “$2”"
        failed=1
    else
        echo "ok    $1"
    fi
}
holds() { # what is meant, a file, a pattern a line of it matches
    if grep -q "$3" "$2"; then
        echo "ok    $1"
    else
        echo "FAIL  $1: $(cat "$2")"
        failed=1
    fi
}
lacks() { # the same, for one that must not be there
    if grep -q "$3" "$2"; then
        echo "FAIL  $1: $(cat "$2")"
        failed=1
    else
        echo "ok    $1"
    fi
}
failed=0

PATH="$HOME/bin:$PATH" "$bin/miniphant" >/tmp/app.log 2>&1 &
app=$!
trap 'kill $app 2>/dev/null || true' EXIT
window=$(timeout 30 xdotool search --sync --onlyvisible --name Miniphant | head -1)
xdotool windowsize "$window" 2560 1640
xdotool windowfocus "$window"
shot welcome 2
key Return
shot empty 3

# A new session: the folder is found by a few letters.
key space a n
shot picker 1
say "cl mini"
shot picker-query
key Return
shot session 4

# Its conversation: what is written stays in the app until it is sent.
say "Why does it fail?"
key Escape b
key c i w
say "break"
shot written
expect "what is written stays here" ""
key Return
expect "Return in Insert sends it" 'Why does it break?\x1b[201~\r'
shot answer-live 1.5
shows "it says what the agent does" "Working"
shot answer 5
shows "steps fold into words" "Searched once, read 1 file, changed 1 file"
key Escape
sleep 0.3
# From the answer to the steps above it, into them, and into one of them.
key ctrl+w k bracketleft bracketleft Return
shot steps 1
shows "a step says what it is" "Bash, cargo test -p mphantd"
shows "a failed step says so" "cargo test --workspace, failed"
key 3 j Return
shot step-change 1
shows "an edit shows its patch" 'cargo clean -p "$1"'
key Return 3 j Return
shot step-output 1
shows "the end of an output is shown" "more lines above"
key Return
shot step-whole 1
shows "all of it is one key away" "Compiling mphantd"
key Return
key space a x
shot execution 1.5
shows "the steps stand alone" "Why does it break?"
key q
sleep 0.5
key i
say "Once more"
key Return
sleep 1.2
key ctrl+c
expect "Ctrl+C stops the agent" '\x03'
shot stopped 1
key slash
shot offers 1.5
say "mod"
key Return
shot popup 1.5
key Down
expect "a menu of the agent's has the keys" '\x1b[B'
# What is typed while the menu closes is for the field.
key Escape
say "ask"
key Return
expect "typing goes on in the field" 'ask\x1b[201~\r'
shot question 2
key 2
expect "a digit answers" "2"
sleep 1
say "choose"
key Return
shot question-explained 2
shows "an answer is explained" "Runs on the server already"
shows "what an agent asks stands in the sidebar" "Where should the invoices be kept?"
key 3
say "Two files"
shot question-words 0.8
key Return
expect "own words reach the agent" 'Two files\r'
sleep 1
import -window root -crop 40x40+0+0 +repage /tmp/dot.png
xclip -selection clipboard -t image/png -i /tmp/dot.png
key ctrl+v
shot attached 1.5
key ctrl+u
key Escape
sleep 0.3
key ctrl+w k
key k k
shot reading

# Its terminal instead, with the agent's own field.
key space a c
sleep 1
say "hello there"
expect "typing reaches the agent" "hello there"
shot terminal
key Escape
sleep 0.7
key x x
expect "in Normal mode other keys are the agent's" "xx"
key space
shot hints 1
key Escape
expect "the leader is the app's" "xx"
key ctrl+w v
shot split 1
key ctrl+w h
key ctrl+w l
key space f b
shot find-session
key Escape

# The conversation again, beside what follows.
key ctrl+w h
key space a c
sleep 0.7

# Files and changes beside it.
key ctrl+w l
key space f b
sleep 0.5
key Return
sleep 1
key space g d
shot diff 1.5
key bracketright c bracketright c j j shift+v j j
shot diff-selected
key Escape
key space f f
sleep 0.5
say "lib"
shot find-file 1
key Return
shot file 1
key slash
say "二十"
key Return
shot file-search 1
key space question
shot help 1

# A shell beside it, left with Escape.
key space t n
sleep 2
say "git log --oneline; echo 日本語"
key Return
sleep 0.7
key Escape
shot shell-frozen 1
key k k v 0
shot shell-selected
key Escape
key space Tab Tab
shot tab 1
key space a n
sleep 0.7
say "cl mini"
key Return
shot twins 4
key Escape
key space comma
shot settings 1
python3 test/drive.py click Machines
shot settings-machines 1
python3 test/drive.py click "More for $(hostname)" "toggle button"
shot settings-menu 1
key Escape
sleep 0.3
python3 test/drive.py click About
shot settings-about 1
key Escape
sleep 0.5
hides "Escape closes the settings" "Close settings"

# A phone reads the code of the sheet, whose link the sheet copies.
device=$bin/examples/device
key space m d
shot invite 1.5
key w
shot invite-watch 1.5
key w
sleep 1.5
key c
sleep 0.5
"$device" enroll "$(xclip -selection clipboard -o)" "Ann's phone" >/tmp/phone.log 2>&1 &
shows "the sheet says who has come" "Ann's phone is connected"
shot invite-done 1
key Return

# A machine nearby, which allows it.
"$device" allow "$(cat /tmp/studio/login)" >/tmp/studio/allow.log 2>&1 &
key space m a
shows "a machine nearby is found" "studio"
shot nearby 1
say "studio"
sleep 0.5
key Return
shot digits 2.5
shows "the other side has to allow it first" "studio shows the same number"
shows "then the user says that the digits are the same" "studio allowed it"
shows "that it wants in here too is said" "studio also wants to type"
shot digits-allowed 1
key Return
shows "a machine that allowed it is there" "studio is added"
shot studio 2
"$bin/mphd" devices >/tmp/devices.log
lacks "one way is one way" /tmp/devices.log studio

# A link from outside, as a browser opens it: it waits for the user, and only
# an invitation gets that far.
"$bin/miniphant" "$(cat /tmp/studio/login)"
shows "somebody's login is no link to follow" "another device's login"
MPHANT_HOME=/tmp/build-01/.mphant "$bin/mphd" pair >/tmp/build-01/pair.log 2>&1 &
until grep -q 'mphant://pair/' /tmp/build-01/pair.log; do sleep 0.2; done
"$bin/miniphant" "$(grep -o 'mphant://pair/[A-Za-z0-9_-]*' /tmp/build-01/pair.log | head -1)"
shows "a link from outside is offered" "Connect with this link"
shot link 2
lacks "it adds nothing by itself" /tmp/build-01/hub.log "was paired"
key Return
shows "Return adds its machine" "build-01 is added"
shot machines 2

# A host of ~/.ssh/config that wants a password, which a terminal asks for.
key space m a
sleep 0.5
say "gpu"
sleep 0.5
key Return
shows "ssh wants the user" "gpu-01 wants you to sign in"
shot sign-in 1
key Return
shot sign-in-terminal 3
say "secret"
key Return
shows "the machine is there once ssh is through" "gpu-01 is added"
shot ssh-added 2

# Who came gets the others only once the user says so.
key space m d
sleep 1.5
key c
sleep 0.5
"$device" enroll "$(xclip -selection clipboard -o)" "iPad" >/tmp/tablet.log 2>&1 &
shows "the user is asked about the others" "Give it your other machines too"
shot invite-asks 1
lacks "nothing is given before" /tmp/tablet.log "too:"
key Return
shot invite-others 5
holds "then it gets them" /tmp/tablet.log "gpu-01 too: true"
key Return
key space m d
sleep 1.5
key c
sleep 0.5
"$device" enroll "$(xclip -selection clipboard -o)" "Guest" >/tmp/guest.log 2>&1 &
shows "the next one is asked about too" "Guest is connected"
sleep 1
key Escape
shot invite-not-now 2
sleep 9
holds "it came" /tmp/guest.log "paired with"
lacks "it gets nothing but this machine" /tmp/guest.log "too:"
key Escape

pkill -f 'studio/allow' || true
key space comma
sleep 0.5
python3 test/drive.py click Machines
shot settings-machines-three 1
python3 test/drive.py click Devices
shows "the devices of the machines are listed" "Ann's phone"
shot settings-devices 1
python3 test/drive.py click "More for iPad" "toggle button"
shot settings-devices-menu 1
key Escape
sleep 0.3
python3 test/drive.py click Relay
shows "the relay in use is said" "Only direct ways"
shot settings-relay 1.5
python3 test/drive.py click "My own"
sleep 0.5
python3 test/drive.py click Save
shows "an address that is none is said to be one" "This is no address of a relay"
shot settings-relay-own 0.5
key Escape

# Another machine wants in here, and offers the way back.
wants_in() {
    "$device" ask "$(hostname -s)" kitchen "$(cat /tmp/kitchen/login)" >/tmp/wants-in.log 2>&1 &
    shows "who wants in is on a card" "kitchen wants to connect"
}
wants_in
shows "both ways is on offer" "Allow both ways"
shot request 1
digits=$(head -1 /tmp/wants-in.log)
shows "both show the same number" "$(echo "$digits" | sed 's/./& /g; s/ $//')"
key 1
sleep 3
holds "it is let in, one way" /tmp/wants-in.log "both ways: None"
if python3 test/drive.py named kitchen; then
    echo "FAIL  it is no machine of this app"
    failed=1
else
    echo "ok    it is no machine of this app"
fi
wants_in
sleep 1
key 2
sleep 2
if python3 test/drive.py named kitchen; then
    echo "ok    both ways, it is one"
else
    echo "FAIL  both ways, it is one"
    failed=1
fi
holds "and is let in" /tmp/wants-in.log "both ways: Some(Ok"
shot both-ways 2

# What comes along with a link is named.
"$device" share "$(cat /tmp/den/login)" attic "$(cat /tmp/attic/login)" >/tmp/share.log 2>&1 &
until grep -q 'mphant://pair/' /tmp/share.log; do sleep 0.2; done
"$bin/miniphant" "$(head -1 /tmp/share.log)"
shows "the link is offered" "Connect with this link"
sleep 1
key Return
shows "what came along is named" "attic was added too"
shot came-along 1

# What cannot be added says why.
printf 'no link' | xclip -selection clipboard
key space m a
sleep 0.5
say "paste"
key Return
shows "a wrong link is said to be one" "This is not a link of Miniphant"
shot add-failed 0.5
key Escape Escape

# A machine that does not answer.
kill "$(cat /tmp/build-01/pid)"
shows "a machine that is silent says since when" "No answer since"
key ctrl+w o
key space Tab d
shot one-window 2
[ "$failed" = 0 ] && echo "all as expected; photographs in $out"
exit "$failed"
