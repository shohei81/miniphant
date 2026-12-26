#!/bin/sh
# Tries install.sh in a Linux container with systemd: the hub runs as a
# systemd user service, a stand-in for Claude Code runs in a session of it,
# and the session must outlive a restart of the hub and a second run of the
# installer.
#
#   packaging/linux/test/try.sh <dir>
#
# <dir> holds a release's Linux archive for the container's architecture
# and SHA256SUMS, as the release workflow makes them; install.sh fetches
# them from there instead of GitHub. Leaves the hub running, for a device to
# be paired with. Remove the container with `docker rm -f mph-try-systemd`.
# MPH_TRY_NAME and MPH_TRY_HOST name the container and its host.
set -eu

dir=$(cd "$1" && pwd)
name=${MPH_TRY_NAME:-mph-try-systemd}
here=$(cd "$(dirname "$0")" && pwd)
archive=$(basename "$(find "$dir" -maxdepth 1 -name 'miniphant-hub-*-linux-*.tar.gz' | head -n 1)")
version=${archive#miniphant-hub-}
version=${version%%-linux-*}

docker build -q -t "$name" "$here" >/dev/null
# Privileged, so systemd can be the container's init.
docker run -d --name "$name" --hostname "${MPH_TRY_HOST:-debian}" --privileged --cgroupns=private \
    --tmpfs /run --tmpfs /run/lock \
    -v "$dir:/srv/fake/releases/download/v$version:ro" \
    -v "$here/../../install.sh:/opt/install.sh:ro" "$name" >/dev/null
until docker exec "$name" test -S /run/user/1000/bus 2>/dev/null; do sleep 1; done

as_ann() {
    docker exec -u ann -w /home/ann -e HOME=/home/ann -e XDG_RUNTIME_DIR=/run/user/1000 \
        -e DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus "$name" sh -c "$1"
}
install() {
    as_ann "sed 's#^repo=.*#repo=http://127.0.0.1:8000/fake#' /opt/install.sh >/tmp/install.sh &&
        MINIPHANT_VERSION=v$version sh /tmp/install.sh"
}
# Waits until the hub answers `mph`, for ten seconds at most.
answers() {
    as_ann 'for _ in 1 2 3 4 5 6 7 8 9 10; do
        .local/bin/mph sessions >/dev/null 2>&1 && exit 0
        sleep 1
    done
    .local/bin/mph sessions'
}
agent() {
    docker exec "$name" pgrep -u ann -f 'sh .*/bin/claude'
}

# The release, served the way GitHub serves it.
docker exec -d "$name" python3 -m http.server 8000 --bind 127.0.0.1 --directory /srv
# The stand-in, in ~/bin, which Debian's ~/.profile puts on the PATH.
# shellcheck disable=SC2016 # expanded by the stand-in, not here
as_ann 'mkdir -p bin project && cat >bin/claude <<"EOF"
#!/bin/sh
echo "Claude Code (stand-in)"
while printf "\n> " && read -r line; do echo "You asked: $line"; done
EOF
chmod 755 bin/claude'
install

as_ann '.local/bin/mph login'
answers
as_ann '.local/bin/mph new claude project'
before=$(agent)

as_ann 'systemctl --user restart mphd.service'
answers
install
answers
if [ "$(agent)" != "$before" ]; then
    echo "try.sh: the agent did not outlive the hub's restart" >&2
    exit 1
fi
as_ann '.local/bin/mph sessions'

echo "To pair a device with it: docker exec -it -u ann $name .local/bin/mphd pair"
