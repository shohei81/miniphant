#!/bin/sh
# Tries install.sh in a Linux container with systemd: the hub runs as a
# systemd user service with the Secret Service vault, next to herdr with a
# stand-in agent and a scripted model provider, and is published on this
# machine at 127.0.0.1:$MPH_PORT (default 4790).
#
#   packaging/linux/test/try.sh <dir>
#
# <dir> holds a release's Linux archive for the container's architecture
# and SHA256SUMS, as the release workflow makes them; install.sh fetches
# them from there instead of GitHub. Prints a pairing link for a device on
# this machine. Remove the container with `docker rm -f mph-try-systemd`.
# MPH_TRY_NAME and MPH_TRY_HOST name the container and its host.
set -eu

dir=$(cd "$1" && pwd)
port=${MPH_PORT:-4790}
name=${MPH_TRY_NAME:-mph-try-systemd}
here=$(cd "$(dirname "$0")" && pwd)
archive=$(basename "$(find "$dir" -maxdepth 1 -name 'miniphant-hub-*-linux-*.tar.gz' | head -n 1)")
version=${archive#miniphant-hub-}
version=${version%%-linux-*}

docker build -q -t "$name" "$here" >/dev/null
# Privileged, so systemd can be the container's init.
docker run -d --name "$name" --hostname "${MPH_TRY_HOST:-debian}" --privileged --cgroupns=private \
    --tmpfs /run --tmpfs /run/lock -p "127.0.0.1:$port:4747" \
    -v "$dir:/srv/fake/releases/download/v$version:ro" \
    -v "$here/../../install.sh:/opt/install.sh:ro" "$name" >/dev/null
until docker exec "$name" test -S /run/user/1000/bus 2>/dev/null; do sleep 1; done

as_ann() {
    docker exec -u ann -w /home/ann -e HOME=/home/ann -e XDG_RUNTIME_DIR=/run/user/1000 \
        -e DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus "$name" sh -c "$1"
}

# The release, served the way GitHub serves it.
docker exec -d "$name" python3 -m http.server 8000 --bind 127.0.0.1 --directory /srv
# A keyring, unlocked as a desktop login would.
as_ann 'printf login-password | gnome-keyring-daemon --replace --unlock --components=secrets --daemonize >/dev/null'
# A bot on the scripted provider, there before the hub starts.
as_ann 'mkdir -p .mphant/bots/scribe && chmod 700 .mphant && cat >.mphant/bots/scribe/bot.toml <<"EOF"
title = "Scribe"
engine = "scripted"
model = "echo-1"
base_url = "http://127.0.0.1:8090/v1"
key = "scripted"
EOF'
as_ann "sed 's#^repo=.*#repo=http://127.0.0.1:8000/fake#' /opt/install.sh >/tmp/install.sh &&
    MINIPHANT_VERSION=v$version MINIPHANT_LISTEN=0.0.0.0:4747 MINIPHANT_VAULT=secret-service sh /tmp/install.sh"

# herdr, with one workspace running a stand-in for Claude Code.
# shellcheck disable=SC2016 # expanded by the stand-in, not here
as_ann 'mkdir -p bin project && cat >bin/claude <<"EOF"
#!/bin/sh
echo "Claude Code (stand-in)"
while printf "\n> " && read -r line; do echo "You asked: $line"; done
EOF
chmod 755 bin/claude
systemd-run --user --quiet --unit herdr -E TERM=xterm-256color /usr/local/bin/herdr server
sleep 2
herdr workspace create --cwd /home/ann/project --label project \
    --env PATH=/home/ann/bin:/usr/local/bin:/usr/bin:/bin >/dev/null
sleep 1
herdr pane send-text w1:p1 claude && herdr pane send-keys w1:p1 enter'

# The scripted providers, a chat model and a voice model for calls, share a
# key, which goes into the Secret Service.
as_ann 'systemd-run --user --quiet --unit scripted-provider /usr/local/bin/scripted-provider
systemd-run --user --quiet --unit scripted-voice /usr/local/bin/scripted-voice
cat >.mphant/voice.toml <<"EOF"
engine = "scripted"
model = "voice-1"
voice = "tone"
base_url = "http://127.0.0.1:8091/v1"
key = "scripted"
EOF
printf scripted-key | MPHANT_VAULT=secret-service .local/bin/mphd vault set scripted'

as_ann ".local/bin/mphd pair try --addr 127.0.0.1:$port" | grep '^mphant://'
