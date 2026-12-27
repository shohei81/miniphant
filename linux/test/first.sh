#!/bin/sh
# Goes through the first start and the settings with the keyboard alone, on a
# computer without a hub, in the container of README.md, and leaves a
# photograph of each step in linux/target/first. `first.sh tokyo` does it with
# Ghostty's Tokyo Night, `first.sh ja` in Japanese.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/first${1:+-$1}
# shellcheck source=linux/test/drive.sh
. test/drive.sh
start later "${1:-light}"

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

# Grok wants a sign-in.
until_row "Grok Build"
shot welcome-grok
key Return
shot sign-in 2
key Return
shows "it is signed in" "xAI"
shot signed-in 1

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
key j h
sleep 0.5
holds "Vim is off in the file" "$config" '^vim = false'
key l j Return
shot leader-awaited 0.6
key comma
sleep 0.5
holds "the leader is another key" "$config" '^leader = ","'
key Return space
sleep 0.5
key j h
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
until_row "$(either "How it is reached" 接続方法)"
key Return
shot settings-reach 1.5
shows "it says where other machines find this one" "$(either "On this network" このネットワーク)"
key Tab j Tab
shot settings-permissions 0.8
key Tab j Tab
shot settings-about 0.8
key Escape
sleep 0.5
hides "Escape closes the settings" "$(either "Close settings" 設定を閉じる)"

# The sidebar at the other side, and hidden.
key space f c
sleep 0.7
say "other side"
[ "${1:-}" != ja ] || key ctrl+u
[ "${1:-}" != ja ] || say "sidebar.side"
sleep 0.5
key Return
shot sidebar-right 1
key space b
shot sidebar-hidden-right 1
key space b
sleep 0.5
key space question
shot keys 1
key q space
shot hints 1
key Escape

# A login that is gone is there again without a word.
kill "$app"
sleep 1
rm "$XDG_DATA_HOME"/miniphant/logins/????????*
run_app
sleep 3
shot joined-again 1
hides "the windows are as they were" "$(either "has ended" 終了しました)"
hides "nobody is asked" "$(either "Connect it again" もう一度接続)"
is "there is a login" "$(ls "$XDG_DATA_HOME/miniphant/logins" | wc -l)" 2
finish
