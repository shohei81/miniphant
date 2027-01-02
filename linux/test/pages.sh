#!/bin/sh
# Pages beside a conversation, in the container of README.md, which has to be
# privileged for WebKit's sandbox: a site that Vite serves, with live reload and
# the message to the agent, slides that the agent writes anew, nothing that
# answers, a phone's width, Vim's keys and the standard ones, and what a page is
# refused. Photographs in linux/target/pages; `pages.sh dark` in the dark theme,
# `pages.sh ja` in Japanese. MPHANT_APP runs another app than the one built here,
# such as the Flatpak.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/pages${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start now "${1:-light}"

said() { # what is meant, a pattern of what a page has said since `forget`
    for _ in $(seq 40); do
        if grep -q "$2" /tmp/said; then
            told 0 "$1"
            return
        fi
        sleep 0.25
    done
    told 1 "$1" "the page said: $(tail -5 /tmp/said 2>/dev/null | tr '\n' ';')"
}
browser() { # what is meant, the address it should have
    sleep 1.5
    got=$(tail -1 /tmp/browser)
    : >/tmp/browser
    # shellcheck disable=SC2254 # a pattern it is
    case $got in
    $2) told 0 "$1" ;;
    *) told 1 "$1" "it has “$got”" ;;
    esac
}
at() { # what is meant, a pattern the status line has
    got=$(python3 test/drive.py place)
    # shellcheck disable=SC2254 # a pattern it is
    case $got in
    $2) told 0 "$1" ;;
    *) told 1 "$1" "“$got”" ;;
    esac
}
point() { # where the pointer clicks, in points of the window, and how often
    xdotool mousemove "$(($1 * 2))" "$(($2 * 2))"
    sleep 0.2
    xdotool click --repeat "${3:-1}" --delay 80 1
    sleep 0.6
}
on() { # what the page has there, and how often
    # Where the page begins in the window.
    spot=$(grep "^spot $1 " /tmp/spots | tail -1)
    spot=${spot#spot "$1" }
    point "$((780 + ${spot% *}))" "$((68 + ${spot#* }))" "${2:-1}"
}
unsaid() { # what is meant, a pattern
    sleep 1
    grep -q "$2" /tmp/said && told 1 "$1" "$(grep "$2" /tmp/said | head -1)" || told 0 "$1"
}
forget() { : >/tmp/said; }
serve() {
    (cd "$site" && setsid npx vite --port 5173 --strictPort >/tmp/vite.log 2>&1 </dev/null &)
    until grep -q ready /tmp/vite.log; do sleep 0.2; done
}

project=$HOME/src/miniphant
site=$project/site
mkdir -p "$project/slides"
cp -r test/site "$site"
cp test/site/slides.html "$project/slides/index.html"
(cd "$site" && rm slides.html && npm init -y >/dev/null && npm install --silent --no-audit --no-fund vite)
printf 'node_modules\n' >"$site/.gitignore"
openssl req -x509 -newkey rsa:2048 -nodes -subj /CN=localhost -days 2 \
    -keyout /tmp/own.pem -out /tmp/own.pem 2>/dev/null
# What the user's browser is given.
mkdir -p "$XDG_DATA_HOME/applications"
printf '#!/bin/sh\necho "$1" >>/tmp/browser\n' >"$HOME/bin/browser"
chmod 755 "$HOME/bin/browser"
printf '[Desktop Entry]\nType=Application\nName=Browser\nExec=%s %%u\nMimeType=x-scheme-handler/http;x-scheme-handler/https;\n' \
    "$HOME/bin/browser" >"$XDG_DATA_HOME/applications/browser.desktop"
printf '[Default Applications]\nx-scheme-handler/http=browser.desktop\nx-scheme-handler/https=browser.desktop\n' \
    >"$XDG_CONFIG_HOME/mimeapps.list"
: >/tmp/browser
: >/tmp/spots
forget
python3 test/said.py &
serve

run_app
sleep 2
key Return
shows "the agents have answered" "Claude Max"
key space a n
sleep 0.7
say "mini"
key Return
sleep 4
say "$(either "page" "page ja")"
key Return
shows "what is served stands under the conversation" "Bookings"
shot served 1
key Escape
sleep 0.5
press "Bookings"
said "a click on it opens the page" "^load  computer"
shot page 2
dark=$([ "${1:-}" = dark ] && echo true || echo false)
said "the page is light or dark as the app is" "^dark $dark"

# Vim's keys scroll in it, and are none of its own.
forget
key shift+g
said "G goes to its end" "^scroll [1-9]"
forget
key g g
said "gg to its beginning" "^scroll 0"
forget
key ctrl+d
said "Ctrl+D goes down" "^scroll [1-9]"
unsaid "and the page has heard of no key" "^key"
key g g slash
say "heron"
shot search 1
key Return
sleep 0.5
key Escape
forget
key n
sleep 0.5

# Live reload.
forget
sed -i 's/--head: 18rem/--head: 9rem/' "$site/src/style.css"
said "what the agent changes is there at once" "^live"
shot live-reload 1

# Its fields have the keys after a click, and give them back.
key g g
sleep 0.5
forget
key i
at "i gives it the keys" "PROGRAM*"
key Tab
say "Ann jk"
said "letters are its own" "^key k"
key Return
sleep 1
shot confirm 1
shows "its question names it" "$(either "“Bookings” says" "「Bookings」")"
key Return
said "what is typed is in its field" "^name Ann jk"
said "and the answer reaches it" "^confirm true"
forget
key ctrl+backslash ctrl+n
sleep 0.5
at "Ctrl+\\ Ctrl+N takes them back" "NORMAL*"
key j
unsaid "and they are no more its own" "^key j"

# As on a phone.
forget
key p
said "it is as wide as on a phone, and knows that" "^load  phone 3"
shot phone 1.5
key p
sleep 1.5

# Its links, which the pointer follows.
on '#web'
browser "a link to the internet is the browser's" "https://example.com/"
at "and the page stays" "NORMAL Bookings*"
key g x
browser "gx shows the page there" "http://localhost:5173/"
forget
on '#own'
said "a link for a window of its own opens here" "^load ?window"
key ctrl+o
sleep 1
# The name in its form.
on '#name'
at "a click into a field gives it the keys" "PROGRAM*"
key ctrl+backslash ctrl+n

# To the agent, with what is selected.
on h2 3
key c
sleep 2.5
shot tell 0.5
written=$(python3 test/drive.py written)
told "$(echo "$written" | grep -q "http://localhost:5173"; echo $?)" "its address is in the message" "$written"
told "$(echo "$written" | grep -q "> Gull"; echo $?)" "and what is selected" "$written"
shows "and its picture" "page.png"
at "one goes on writing" "INSERT*"
say "Make the head half as tall"
shot told 0.5
key Return
sleep 2

# Nothing answers.
key Escape ctrl+w l
pkill -f vite || true
sleep 1
: >/tmp/vite.log
forget
key r
shows "nothing answers, and it says where" "$(either "Nothing answers at localhost:5173." "localhost:5173 から応答がありません。")"
shot silent 1
key Return
sleep 1
shot start-again
written=$(python3 test/drive.py written)
told "$(echo "$written" | grep -q "http://localhost:5173"; echo $?)" "the agent is asked to start it" "$written"
serve
said "and it comes by itself" "^load"
key ctrl+u Escape
key ctrl+w l
sleep 2

# What is not for a page.
key space o
sleep 1
shot list
say "localhost:5173/?ask"
key Return
for what in camera microphone place notifications clipboard window; do
    said "$what: refused" "^$what refused"
    unsaid "$what: never allowed" "^$what allowed"
done
shot refused

# Another port in the same window, and back.
key space o
sleep 1
say "localhost:8000"
key Return
shows "another port" "Another port"
sleep 1
key ctrl+o
sleep 1
at "and back" "NORMAL*localhost:5173*"

# The slides, which load again where one is.
forget
key space o
sleep 1
say "slides"
key Return
said "a file is a page" "^slides first draft at 0"
key ctrl+d ctrl+d
shot slides 1
forget
key ctrl+w h i
say "slides"
key Return
said "it loads again at its place once the agent wrote it" "^slides second draft at 1"
shot slides-again 1

key Escape ctrl+w l g x
browser "the browser is let in to a file" "http://127.0.0.1:*/slides/index.html?*"

# A program that signs its certificate itself, and a file for a page.
key space o
sleep 1
say "https://localhost:8443"
key Return
sleep 2
at "its certificate is good enough" "NORMAL Another port*https://localhost:8443*"
if [ -z "${MPHANT_APP:-}" ]; then
    key space o
    sleep 1
    say "8000"
    key Return
    sleep 2
    forget
    point 840 105
    sleep 2
    say "$project/README.md"
    sleep 1
    # GTK writes a part of it itself, behind what is typed.
    key shift+End Delete
    shot file-field 1
    key Return
    said "a file field gets the file" "^file README.md [1-9]"
fi

# Another machine, whose page is at a port that is taken here.
key ctrl+w h
MPHANT_HOME=/tmp/studio/.mphant "$bin/mphd" pair >/tmp/pair.log 2>&1 &
until grep -q 'mphant://pair/' /tmp/pair.log; do sleep 0.2; done
grep -o 'mphant://pair/[A-Za-z0-9_-]*' /tmp/pair.log | head -1 | tr -d '\n' | xclip -selection clipboard
key Escape space m a
sleep 0.7
key ctrl+p
sleep 0.4
key Return
sleep 2
key Return
sleep 1
key Escape colon
sleep 0.4
say "tabnew"
key Return
sleep 0.8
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
forget
key space o
sleep 1.5
say "5173"
key Return
said "a page of another machine comes through its hub" "^load"
at "at the address it has there" "NORMAL*Bookings*localhost:5173*"
shot other-machine 1
key g x
browser "its way is at another port here" "http://localhost:[1-9]*/"
kill "$(cat /tmp/studio/pid)"
sleep 3
shot away
hides "a page that is there stays without its machine" "$(either "Nothing answers" 応答がありません)"
key colon
sleep 0.4
say "tabclose"
key Return
sleep 1

# In and out of tabs, and loaded again and again, while a screen reader listens.
for _ in 1 2 3; do
    key space o
    sleep 1
    say "5173"
    key Return
    sleep 1.5
    key r p
    sleep 1
    python3 test/drive.py tree >/dev/null
    key p r colon
    sleep 0.4
    say "tabnew"
    key Return
    sleep 0.6
    python3 test/drive.py tree >/dev/null
    python3 test/drive.py tree >/dev/null
    key colon
    sleep 0.4
    say "tabclose"
    key Return
    sleep 0.6
    python3 test/drive.py tree >/dev/null
done
shows "a screen reader reads the page after all that" "A room by the sea"

# The standard keyboard.
sed -i 's/^keyboard = .*/keyboard = "standard"/' "$config"
sleep 1.5
key ctrl+alt+o
sleep 1
say "5173"
key Return
sleep 2
forget
key a Escape
said "letters are the page's" "^key a"
said "and so is Esc" "^key Escape"
forget
key ctrl+shift+r
said "Ctrl+Shift+R loads it again" "^load"
sleep 1
key ctrl+alt+m
sleep 2
shows "Ctrl+Alt+M tells the agent" "page.png"
shot standard
finish
