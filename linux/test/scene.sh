#!/bin/sh
# Fills the hub of a container started by packaging/linux/test/try.sh with
# what the app's screenshots show, like the Mac app's mockups: sessions in
# three states, a bot whose mail waits for approval, bots with problems,
# a change of engine and routines.
#
#   linux/test/scene.sh <container>

# shellcheck disable=SC2016 # the scripts run in the container expand there
set -eu
name=$1

as_ann() {
    docker exec -u ann -w /home/ann -e HOME=/home/ann -e XDG_RUNTIME_DIR=/run/user/1000 \
        -e DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus -e PATH=/home/ann/.local/bin:/usr/local/bin:/usr/bin:/bin \
        "$name" sh -c "$1"
}

# Stand-ins for coding agents. The text they print is what herdr reads to
# tell working, waiting and idle apart.
as_ann 'mkdir -p bin && cat >bin/agent <<"EOF"
#!/bin/bash
case ${SCENE:-idle} in
working)
    printf "\033[34m❯\033[0m cargo test -p mphantd\n"
    printf "    \033[32mFinished\033[0m test profile [unoptimized + debuginfo] in 6.41s\n"
    printf "     \033[32mRunning\033[0m tests/hub.rs\n\nrunning 28 tests\n"
    for t in paired_device_sees_offline_machine_without_herdr voice_call_connects_the_device_to_a_speech_model outward_app_call_waits_until_the_user_allows_it; do
        printf "test %s ... \033[32mok\033[0m\n" $t
    done
    printf "\ntest result: \033[32mok\033[0m. 28 passed; 0 failed; finished in 2.13s\n\n"
    printf "\033[35m●\033[0m All 28 hub tests pass. Next I will update the README.\n\n"
    printf "\033[35m●\033[0m \033[33mUpdate\033[0m(README.md)\n\n"
    printf "────────────────────────────────────────\n❯ \n────────────────────────────────────────\n"
    printf "  ⏵⏵ esc to interrupt · 41%% context\n" ;;
blocked)
    printf "\033[35m●\033[0m The release build needs a clean target directory.\n\n"
    printf "────────────────────────────────────────\n"
    printf " Allow codex to run this command?\n\n   rm -rf target/ \&\& cargo build --release\n\n"
    printf " › 1. Yes   2. Yes, and do not ask again   3. No\n\n"
    printf " press enter to confirm or esc to cancel\n" ;;
*)
    printf "\033[35m●\033[0m Done. The dotfiles are linked.\n\n❯ \n" ;;
esac
while read -r line; do printf "You asked: %s\n" "$line"; done
EOF
chmod 755 bin/agent && ln -sf agent bin/claude && ln -sf agent bin/codex && ln -sf agent bin/opencode
mkdir -p Documents/repo src/herdr-plugins dotfiles research/fig research/train'

# One workspace per session, its agent started in it.
as_ann 'start() {
    herdr workspace create --cwd "$2" --label "$1" --env SCENE="$4" \
        --env PATH=/home/ann/bin:/usr/local/bin:/usr/bin:/bin >/dev/null
    pane=$(herdr pane list | python3 -c "import json,sys; print(json.load(sys.stdin)[\"result\"][\"panes\"][-1][\"pane_id\"])")
    herdr pane send-text "$pane" "$3" && herdr pane send-keys "$pane" enter
}
herdr workspace close w1 >/dev/null 2>&1 || true
start miniphant /home/ann/Documents/repo claude working
start herdr-plugins /home/ann/src/herdr-plugins codex blocked
start dotfiles /home/ann/dotfiles opencode idle'

# The mail app, and the bots.
as_ann 'cat >.mphant/apps.toml <<"EOF"
[[app]]
name = "mail"
command = ["/usr/local/bin/mail-mcp"]
EOF
systemctl --user restart scripted-provider
mkdir -p .mphant/bots/mail && cat >.mphant/bots/mail/bot.toml <<"EOF"
title = "Mail"
engine = "scripted"
model = "mail-1"
base_url = "http://127.0.0.1:8090/v1"
key = "scripted"
EOF
sed -i "s/^model = .*/model = \"echo-1\"/" .mphant/bots/scribe/bot.toml'
# mph needs a login of its own on the hub.
as_ann 'test -s .mphant/login || .local/bin/mph login "$(.local/bin/mphd pair scene --addr 127.0.0.1:4747 2>/dev/null | grep ^mphant://)"'
as_ann 'mph=.local/bin/mph
$mph bot new pal opencode --title Pal >/dev/null
$mph bot new ops codex --title Ops >/dev/null
$mph routine add ops brief --at 08:00 --days mon,tue,wed,thu,fri Summarize the open pull requests >/dev/null
$mph routine add ops watch --every 30m --report Check that the nightly build passed >/dev/null
$mph bot new research xai --model grok-4 --title Research >/dev/null
$mph chat pal What is still open on the release? >/dev/null 2>&1 || true
$mph chat research Find the papers on reflowing scrollback >/dev/null 2>&1 || true
$mph chat scribe Draft a note for the team >/dev/null
sed -i "s/^model = .*/model = \"echo-2\"/" .mphant/bots/scribe/bot.toml
$mph chat scribe "Now make it **shorter**, as a list" >/dev/null
$mph chat mail "Anything from the landlord this week? If the meter reading is due, reply with last month'"'"'s number." >/dev/null 2>&1 &
sleep 3'
