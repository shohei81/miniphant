# What the scripts that drive the app have in common; sourced, with $out set
# to the folder of the photographs.
# shellcheck shell=sh
bin=${CARGO_TARGET_DIR:-/target}/debug
failed=0
number=0
others=
# The sixteen colours of Tokyo Night.
tokyo="15161e f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff a9b1d6
414868 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff c0caf5"

# start <now|later> <theme>: builds everything, and makes a session with hubs,
# this computer's too unless later, and the look asked for: `light`, `dark`,
# `tokyo` for a theme of the user's own, `ja` for Japanese.
start() {
    rm -rf "$out" && mkdir -p "$out"
    cargo build --manifest-path ../Cargo.toml -q -p mphantd
    cargo build -q --bins --examples
    # shellcheck source=linux/test/session.sh
    . test/session.sh
    test/hub.sh "$1"
    config=$XDG_CONFIG_HOME/miniphant/config.toml
    language=en
    mkdir -p "$XDG_CONFIG_HOME/miniphant"
    rm -rf "$XDG_CONFIG_HOME/ghostty" "$XDG_CONFIG_HOME/kitty" "$XDG_DATA_HOME/miniphant"
    rm -rf "$XDG_CONFIG_HOME/miniphant"/*
    # Computers nearby are looked for, which is off at first.
    printf '{"hidden": false}' >"$XDG_CONFIG_HOME/miniphant/app.json"
    # Who had the app before there was a choice.
    [ "$1" = later ] || printf 'keyboard = "vim"\n' >"$config"
    case $2 in
    tokyo)
        # One of the user's own.
        mkdir -p "$XDG_CONFIG_HOME/miniphant/themes"
        {
            printf '[dark]\nbackground = "#1a1b26"\nforeground = "#c0caf5"\ncolors = [\n'
            printf '    "#%s",\n' $tokyo
            printf ']\n'
        } >"$XDG_CONFIG_HOME/miniphant/themes/Tokyo.toml"
        printf '[appearance]\ncolors = "Tokyo"\nfont = "DejaVu Sans Mono"\n' >>"$config"
        ;;
    dark) printf '[appearance]\ntheme = "dark"\n' >>"$config" ;;
    ja)
        language=ja
        export LANG=ja_JP.UTF-8
        ;;
    esac
    touch /tmp/typed && : >/tmp/typed
}

# Ghostty and kitty are set to something, which nobody has read for two days.
# From here on nobody may: finish tells.
other_terminals() {
    others="$XDG_CONFIG_HOME/ghostty/config $XDG_CONFIG_HOME/kitty/kitty.conf"
    mkdir -p "$XDG_CONFIG_HOME/ghostty/themes" "$XDG_CONFIG_HOME/kitty"
    printf '%s\n' 'theme = Tokyo Night' 'font-family = DejaVu Sans Mono' \
        'window-padding-x = 4' 'keybind = ctrl+alt+n=goto_split:left' \
        >"$XDG_CONFIG_HOME/ghostty/config"
    {
        printf 'background = 1a1b26\nforeground = c0caf5\ncursor-color = c0caf5\n'
        n=0
        for colour in $tokyo; do
            printf 'palette = %d=#%s\n' "$n" "$colour"
            n=$((n + 1))
        done
    } >"$XDG_CONFIG_HOME/ghostty/themes/Tokyo Night"
    printf 'font_family DejaVu Sans Mono\nbackground #002b36\n' >"$XDG_CONFIG_HOME/kitty/kitty.conf"
    # shellcheck disable=SC2086 # two files
    touch -a -d "2 days ago" $others
    # shellcheck disable=SC2086
    unread=$(stat -c %X $others)
}

run_app() {
    # shellcheck disable=SC2086 # a command and its arguments
    PATH="$HOME/bin:$PATH" ${MPHANT_APP:-$bin/miniphant} >>/tmp/app.log 2>&1 &
    app=$!
    trap 'kill $app 2>/dev/null || true' EXIT
    window=$(timeout 30 xdotool search --sync --onlyvisible --name Miniphant | head -1)
    xdotool windowsize "$window" 2560 1640
    xdotool windowfocus "$window"
}

# finish: how it went, and what the app itself complained of.
finish() {
    if [ -n "$others" ]; then
        # shellcheck disable=SC2086 # two files
        is "no file of another terminal was read" "$(stat -c %X $others)" "$unread"
        # shellcheck disable=SC2086
        cat $others >/dev/null
        # shellcheck disable=SC2086
        [ "$(stat -c %X $others)" != "$unread" ] || told 1 "it would have shown" "no access time is kept here"
    fi
    ! grep -iE 'panic|critical|warning' /tmp/app.log | sort | uniq -c | head -20
    [ "$failed" = 0 ] && echo "all as expected; photographs in $out"
    exit "$failed"
}

either() { # English, Japanese
    if [ "$language" = ja ]; then echo "$2"; else echo "$1"; fi
}
shot() { # name, seconds to wait before
    sleep "${2:-0.6}"
    number=$((number + 1))
    import -window root "$out/$(printf %02d $number)-$1.png"
}
key() { xdotool key --delay 60 "$@"; }
say() { xdotool type --delay 40 "$1"; }
# press <name> [role]: the pointer goes there and clicks, as a hand does.
# `drive.py click` acts without one, which leaves out what a press does.
press() {
    # shellcheck disable=SC2046 # two numbers
    if at=$(python3 test/drive.py spot "$@"); then
        xdotool mousemove $at
        sleep 0.2
        xdotool click 1
        sleep 0.6
    else
        told 1 "a click on “$1”" "it is not there"
    fi
}
# until_row <name>: goes to the row of that name, from the top.
until_row() {
    key Home
    for _ in $(seq 40); do
        [ "$(python3 test/drive.py focus)" = "$1" ] && return
        key Down
    done
    echo "FAIL  there is no row “$1”"
    failed=1
}
told() { # whether, what is meant, what is there instead
    if [ "$1" = 0 ]; then
        echo "ok    $2"
    else
        echo "FAIL  $2: $3"
        failed=1
    fi
}
is() { # what is meant, what is, what should be
    [ "$2" = "$3" ] && told 0 "$1" || told 1 "$1" "“$2”, not “$3”"
}
# What the agent read since the last look, as Python writes bytes.
read_so_far() { python3 -c 'print(open("/tmp/typed", "rb").read())'; }
expect() { # what is meant, the bytes expected at the end
    sleep 0.5
    python3 -c 'import sys; sys.exit(not open("/tmp/typed","rb").read().endswith(eval("b\"" + sys.argv[1] + "\"")))' "$2" &&
        told 0 "$1" || told 1 "$1" "the agent read $(read_so_far)"
}
shows() { # what is meant, a text in the name of something on show
    python3 test/drive.py has "$2" && told 0 "$1" || told 1 "$1" "nothing says “$2”"
}
hides() { # what is meant, a text that is not there
    python3 test/drive.py has "$2" && told 1 "$1" "something says “$2”" || told 0 "$1"
}
holds() { # what is meant, a file, a pattern a line of it matches
    grep -q "$3" "$2" && told 0 "$1" || told 1 "$1" "$(cat "$2")"
}
lacks() { # the same, for one that must not be there
    grep -q "$3" "$2" && told 1 "$1" "$(cat "$2")" || told 0 "$1"
}
