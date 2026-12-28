#!/bin/sh
# The user's devices know each other: three computers in the container of
# README.md, each with an app, a hub and a screen of its own. One joins with a
# code, one is nearby, a machine is added on one and there on all, and a device
# that is removed is out everywhere. Photographs in linux/target/devices;
# `devices.sh dark` in the dark theme, `devices.sh ja` in Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/devices${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
theme=${1:-light}
language=en
[ "$theme" != ja ] || language=ja
rm -rf "$out" && mkdir -p "$out"
cargo build --manifest-path ../Cargo.toml -q -p mphantd
cargo build -q --bins

# Every app asks the system what its computer is called.
printf '%s\n' '#include <stdlib.h>' '#include <string.h>' \
    'int gethostname(char *name, size_t size) { strncpy(name, getenv("COMPUTER"), size); return 0; }' |
    cc -shared -fPIC -x c -o /tmp/computer.so -

export GDK_BACKEND=x11 GDK_SCALE=2 GTK_A11Y=atspi NO_AT_BRIDGE=0
export LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8 SHELL=/bin/bash
# Machines nearby are looked for on this one only.
export MPHANT_NEARBY_PORT=53530
path=$PATH

# at <computer>: what follows happens there.
at() {
    export COMPUTER=$1
    case $1 in
    air) DISPLAY=:91 port=4911 ;;
    studio) DISPLAY=:92 port=4912 ;;
    kitchen) DISPLAY=:93 port=4913 ;;
    build-01) DISPLAY=:94 port=4914 ;;
    esac
    export DISPLAY HOME="/tmp/computers/$1"
    export XDG_RUNTIME_DIR="$HOME/run" XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
    export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
    export MPHANT_HOME="$HOME/.mphant" MPHANT_LISTEN="127.0.0.1:$port"
    export PATH="$HOME/bin:$path"
}

hub() {
    at "$1"
    mkdir -p "$HOME/bin" "$HOME/.local/bin" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/gtk-4.0" "$XDG_CONFIG_HOME/miniphant"
    chmod 700 "$XDG_RUNTIME_DIR"
    printf '#!/bin/sh\necho %s\n' "$1" >"$HOME/bin/hostname"
    chmod 755 "$HOME/bin/hostname"
    ln -sf "$bin/mphd" "$HOME/.local/bin/mphd"
    setsid "$bin/mphd" >"$HOME/hub.log" 2>&1 </dev/null &
    until [ -s "$MPHANT_HOME/listen" ]; do sleep 0.2; done
}

# Its hub, a screen, and the app, which its hub lets in.
computer() {
    hub "$1"
    printf '[Settings]\ngtk-font-name=Cantarell 11\ngtk-hint-font-metrics=true\n' >"$XDG_CONFIG_HOME/gtk-4.0/settings.ini"
    # Computers nearby find it, which is off at first.
    printf '{"hidden": false}' >"$XDG_CONFIG_HOME/miniphant/app.json"
    # One subscription, which Claude Code spends on every computer.
    printf '{"oauthAccount": {"accountUuid": "ann", "organizationUuid": "home", "organizationType": "claude_max",
        "emailAddress": "ann@example.com"}, "cachedUsageUtilization": {"accountUuid": "ann", "fetchedAtMs": %s000,
        "utilization": {"five_hour": {"utilization": 28, "resets_at": "2099-01-01T00:00:00+00:00"},
        "seven_day": {"utilization": 86, "resets_at": "2099-01-05T00:00:00+00:00"}}}}' "$(date +%s)" >"$HOME/.claude.json"
    printf 'keyboard = "vim"\n' >"$XDG_CONFIG_HOME/miniphant/config.toml"
    [ "$theme" != dark ] || printf '[appearance]\ntheme = "dark"\n' >>"$XDG_CONFIG_HOME/miniphant/config.toml"
    dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --fork --nopidfile
    Xvfb "$DISPLAY" -screen 0 2560x1640x24 -nolisten tcp >"$HOME/xvfb.log" 2>&1 &
    sleep 1
    open_app
    shows "$1: the app greets" "$(either "Welcome to Miniphant" "Miniphantへようこそ")"
    key Return
    shows "$1: its hub lets it in" "Claude Max"
    key space f c
    sleep 0.5
    key Escape
}

open_app() {
    [ "$language" != ja ] || export LANG=ja_JP.UTF-8
    LD_PRELOAD=/tmp/computer.so "$bin/miniphant" >>"$HOME/app.log" 2>&1 &
    echo $! >"$HOME/app.pid"
    export LANG=C.UTF-8
    window=$(timeout 30 xdotool search --sync --onlyvisible --name Miniphant | head -1)
    xdotool windowsize "$window" 2560 1640
    xdotool windowfocus "$window"
    sleep 2
}

quit_all() {
    pkill -x miniphant || true
    pkill -x mphd || true
    pkill -x Xvfb || true
}
trap quit_all EXIT

# What the app here keeps.
machines() {
    python3 -c 'import json, os
for one in json.load(open(os.environ["XDG_CONFIG_HOME"] + "/miniphant/app.json"))["machines"]:
    print(one["hub_name"], end=" ")'
}

devices_page() {
    key space comma
    sleep 0.5
    python3 test/drive.py click "$(either Devices デバイス)"
    sleep 1
    key Tab
}

rm -rf /tmp/computers
computer air
computer studio

# ── A code ───────────────────────────────────────────────────────────────
at air
key space m d
sleep 1.5
key c
sleep 0.5
link=$(xclip -selection clipboard -o)
at studio
printf %s "$link" | xclip -selection clipboard
key space m a
sleep 0.5
key ctrl+p
sleep 0.3
key Return
at air
shows "air asks whether it is the user's" "$(either "Whose is it?" "だれのデバイスですか？")"
shot is-it-yours 1
key Return
at studio
shows "studio has a machine of its own, and asks too" "$(either "Join your devices with those of air?" "airのデバイスと一緒に使いますか？")"
shot join 1
key Return
sleep 0.7
shows "Enter chooses neither" "$(either "Join your devices" "一緒に使いますか")"
key 1
at air
shows "air has studio without another word" "$(either "studio was added by studio" "studioがstudioを追加しました")"
shot came 0.6
key Return
at studio
shows "studio has air" "air"
shows "their subscription is one" "$(either "Claude Code on air" "airのClaude Code")"
is "and stands there once" "$(python3 test/drive.py tree | grep -c "$(either "Also: Claude Code" "ほかに: ")")" 1

# ── A machine, added on one ──────────────────────────────────────────────
hub build-01
"$bin/mphd" pair >"$HOME/pair.log" 2>&1 &
until grep -q 'mphant://pair/' "$HOME/pair.log"; do sleep 0.2; done
link=$(grep -o 'mphant://pair/[A-Za-z0-9_-]*' "$HOME/pair.log" | head -1)
at air
printf %s "$link" | xclip -selection clipboard
key space m a
sleep 0.5
key ctrl+p
sleep 0.3
key Return
shows "whether the others get it, too" "$(either "Give build-01 to your other devices too?" "build-01をほかのデバイス")"
shot give 1
key Return
at studio
shows "it is there on the other" "$(either "build-01 was added by air" "airがbuild-01を追加しました")"
shot came-machine 0.6

# ── Nearby ───────────────────────────────────────────────────────────────
computer kitchen
key space m a
shows "kitchen sees air" "air"
say "air"
sleep 0.5
key Return
at air
shows "air is asked" "$(either "kitchen wants to connect" "kitchenが接続を求めています")"
shows "it can be the user's own" "$(either "It is mine" "自分のデバイスです")"
shot request-own 1
key m
at kitchen
shows "kitchen is asked for the digits" "$(either "It is mine: same digits" "自分のデバイスです（同じ数字）")"
shot digits-own 1
key Return
shows "and whose devices these are" "$(either "Join your devices with those of air?" "airのデバイスと一緒に使いますか？")"
shot join-nearby 1
key 1
shows "it gets the machine it never heard of" "build-01"
shot all-machines 3
at studio
shows "studio has kitchen" "kitchen"

# ── The settings, and a removal ──────────────────────────────────────────
devices_page
shows "this computer can leave" "$(either "Leave your other devices" "自分のデバイスから抜ける")"
shot settings-devices 1
until_row air
key Return
shows "a device goes from everywhere" "$(either "Remove from everywhere" "すべてのマシンから外す")"
shot settings-device 1
until_row "$(either "Remove from everywhere" "すべてのマシンから外す")"
key Return
shows "whom it let in" "$(either "It let these in" "このデバイスが追加したデバイスです")"
shot remove-device 1
key Tab Return
at air
shows "air is told" "$(either "This device was removed by studio" "このデバイスはstudioから外されました")"
shot removed 1
key Return
sleep 1
is "and has its own machine only" "$(machines)" "air "
at kitchen
shows "kitchen stays, let in by studio now" "build-01"
"$bin/mphd" devices >"$HOME/devices.log"
lacks "its hub lets air in no more" "$HOME/devices.log" "^air"
holds "but studio" "$HOME/devices.log" studio
shot after-removal 1

# ── A machine of all ─────────────────────────────────────────────────────
at studio
key Escape Escape
sleep 0.5
devices_page
until_row build-01
key Return
until_row "$(either "Remove from all my devices" "すべてのデバイスから外す")"
shot settings-machine 0.6
key Return
shot remove-machine 0.8
key Tab Return
sleep 1
at kitchen
shows "gone on the other, which says so" "$(either "build-01 was taken off this device" "build-01はこのデバイスから外れました")"

# ── Leaving ──────────────────────────────────────────────────────────────
devices_page
until_row "$(either "Leave your other devices" "自分のデバイスから抜ける")"
key Return
shot leave 0.8
key Tab Return
sleep 2
is "kitchen has its own machine only" "$(machines)" "kitchen "
shot left 1

# What was kept is there again, and nobody is asked anew.
at studio
kill "$(cat "$HOME/app.pid")"
sleep 1
is "what the devices know is the user's alone" "$(stat -c %a "$XDG_DATA_HOME/miniphant/logins/device-circle")" 600
open_app
hides "nobody is asked again" "$(either "Whose is it" "だれのデバイスですか")"
shot again 1

for name in air studio kitchen; do
    cat "/tmp/computers/$name/app.log"
done >/tmp/app.log
finish
