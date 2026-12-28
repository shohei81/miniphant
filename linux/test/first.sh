#!/bin/sh
# Goes through the first start and the settings with the keyboard alone, on a
# computer without a hub, in the container of README.md, and leaves a
# photograph of each step in linux/target/first. `first.sh tokyo` brings Tokyo
# Night over from Ghostty, `first.sh ja` does it in Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/first${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
case ${1:-light} in
tokyo)
    start later light
    other_terminals
    ;;
*) start later "${1:-light}" ;;
esac

run_app
shot welcome 2
shows "the page greets" "$(either "Welcome to Miniphant" "Miniphantへようこそ")"
# The hub, with its installation.
key Return
shot setting-up 1
shows "the agents have answered" "Claude Max"
shot welcome-agents 2
modes=$(stat -c %a "$XDG_DATA_HOME/miniphant/logins" "$XDG_DATA_HOME"/miniphant/logins/* | sort -u | tr '\n' ' ')
is "the logins are the user's alone" "$modes" "600 700 "

# The keyboard is the usual one, until one chooses Vim's.
holds "the usual keyboard is chosen" "$config" '^keyboard = "standard"'
until_row "$(either Keyboard キーボード)"
shot keyboard 0.6
key Right
sleep 0.5
holds "Vim's is a key away" "$config" '^keyboard = "vim"'
shot keyboard-vim 0.6
key j Return
shot leader-awaited 0.6
key comma
sleep 0.5
holds "the leader is another key" "$config" '^leader = ","'
key Return space
sleep 0.5

# Grok wants a sign-in.
until_row "Grok Build"
shot welcome-grok
key Return
shot sign-in 2
key Return
shows "it is signed in" "xAI"
shot signed-in 1

# What Ghostty and kitty have is offered, and comes with two keys.
if [ "${1:-light}" = tokyo ]; then
    until_row "Import from another terminal"
    shot import-offered
    key Return
    shot import-list 1
    shows "each with what it would bring" "Tokyo Night · DejaVu Sans Mono"
    key Return
    shot import-sheet 1
    shows "what stays is said" "Stays in Ghostty: window-padding-x"
    key Return
    shot imported 1
    holds "the colours are a theme of the user's own" "$config" \
        '^colors = "Ghostty Tokyo Night"  # from Ghostty'
    holds "the font came along" "$config" '^font = "DejaVu Sans Mono"'
    holds "a key of a split, too" "$config" '^"<C-M-n>" = "window.left"'
    key space b u
    shot import-undone 1
    lacks "one key takes it back" "$config" 'from Ghostty'
fi

# The colours are worn while the list is open, and left again with Escape.
key j j j j j j j
key k k k k k k
until_row "$(either Colours 配色)"
key Return
shot colours 1
key j j j
shot colours-tried 1
key Escape
sleep 0.5
key j l
sleep 0.5
shot light 1
# The one the desktop does not have, too.
key l
sleep 0.5
shot dark 1
holds "the app wears the other theme" "$config" '^theme = "dark"'
key h h
sleep 0.5
holds "the theme is as it was" "$config" '^theme = "system"'
until_row "$(either Notifications 通知)"
key h
sleep 0.5
shot notifications-off 0.6
key l Tab
shot start 0.6
key Return
shot new-session 1.5

# What it runs, each with its key.
key ctrl+a
shot new-agent 1
key Escape
key ctrl+o
shot new-model 1
key j j
key Return
sleep 0.5
key ctrl+e
shot new-effort 1
say "low"
key Return
sleep 0.5
say "mini"
shot new-folder 1
key Return
shot session 4
if pgrep -fa 'claude.*--effort low' >/tmp/started; then
    echo "ok    the agent has the effort"
else
    echo "FAIL  the agent has the effort: $(pgrep -fa claude)"
    failed=1
fi

# The settings, a page after the other.
key Escape
sleep 0.5
key space comma
shot settings-general 1
key j
shot settings-agents 1.2
key j Tab
shot settings-appearance 1
until_row "$(either Opacity 不透明度)"
key h h h
shot settings-opacity 0.8
holds "a value is in the file at once" "$config" '^opacity = 0.85'
# An editor changes the file right after the app did, and takes it back.
own=$(cat "$config")
sed -i 's/^opacity = .*/opacity = 0.4/' "$config"
shows "what an editor writes counts" "40%"
printf '%s\n' "$own" >"$config"
shows "what the app wrote does again when it is put back" "85%"
key h
sleep 0.1
sed -i 's/^opacity = .*/opacity = 0.6/' "$config"
shows "what an editor writes right after the app does, too" "60%"
key x
sleep 0.5
lacks "and back to its default" "$config" '^opacity'
until_row "$(either Sidebar サイドバー)"
key l
shot settings-sidebar-right 0.8
key h Tab j Tab
shot settings-keys 0.8
key Tab j Tab
shot settings-notifications 0.8
key Tab j Tab
shot settings-devices 1.2
until_row "$(either "Use from anywhere" どこからでも使う)"
key Return
shot settings-reach 1.5
shows "it says where other machines find this one" "$(either "On this network" このネットワーク)"
key Tab j Tab
shot settings-permissions 0.8
key Tab j Tab
shot settings-about 0.8
shows "without an answer it says so" "$(either "GitHub was silent" GitHubから応答なし)"
page=https://github.com/shohei81/miniphant/releases/tag/v99.0.0
printf '[{"tag_name": "v99.0.0", "html_url": "%s", "prerelease": false}]' "$page" >/tmp/releases.json
until_row "$(either "Newest version" 最新バージョン)"
key Return
shows "a newer version is told of" "$(either "Version 99.0.0 is out" バージョン99.0.0が公開)"
shot settings-update 0.8
holds "the day's check is remembered" "$XDG_CONFIG_HOME/miniphant/app.json" '"updates_checked": [0-9]'
key j Return
sleep 0.5
holds "it can be switched off" "$XDG_CONFIG_HOME/miniphant/app.json" '"updates_off": true'
key Escape
sleep 0.5
hides "Escape closes the settings" "$(either "Close settings" 設定を閉じる)"

# The sidebar at the other side, and hidden.
key space f c
sleep 0.7
say "$(either "other side" sidebar.side)"
sleep 0.5
key Return
shot sidebar-right 1
key space u b
shot sidebar-hidden-right 1
key space u b
sleep 0.5
key space question
shot keys 1
key q space
shot hints 1
key Escape

# A login that is gone is there again without a word. And what other terminals
# are set to is nobody's business once the first start is over.
kill "$app"
sleep 1
other_terminals
rm "$XDG_DATA_HOME"/miniphant/logins/????????*
run_app
sleep 3
shot joined-again 1
hides "the windows are as they were" "$(either "has ended" 終了しました)"
hides "nobody is asked" "$(either "Connect it again" もう一度接続)"
is "there is a login" "$(ls "$XDG_DATA_HOME/miniphant/logins" | grep -cv "^device-")" 1
finish
