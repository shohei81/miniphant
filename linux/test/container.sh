#!/usr/bin/env bash
# Runs the checks of the Linux app, or another command, in a container with
# everything the app needs (Dockerfile), e.g. on a Mac:
#
#   linux/test/container.sh                 check.sh, the repository read-only
#   linux/test/container.sh cargo check     a command, in linux/
#   linux/test/container.sh test/scene.sh   the app, driven and photographed
#
# Starts Docker Desktop when no Docker answers, and stops it again at the
# end, also after a failure or Ctrl-C, but only if it was started here and
# nobody else uses it by then. It touches no container but its own, which is
# gone afterwards. What stays is the image miniphant-linux and the volume
# miniphant-linux-target, with what was built and the crates it was built
# from; `docker volume rm` it at any time.
set -euo pipefail

image=miniphant-linux
volume=miniphant-linux-target
# A check that leaves more than this drops what it did not use itself: what
# old crates and compilers, and other commands, left behind.
largest_volume_mb=2000
start_seconds=180

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
container=miniphant-linux-run-$$
child=
started=

say() { echo "container.sh: $*" >&2; }

daemon() { docker version --format '{{.Server.Version}}' >/dev/null 2>&1; }

# In the background and waited for, so that a signal is acted on at once and
# not when the command ends.
run() {
    "$@" &
    child=$!
    wait "$child"
    child=
}

# Whether a container runs that somebody started while Docker was up. Those
# Docker started by itself have a restart policy.
others() {
    local running
    running=$(docker ps -q) || return 1
    [[ -n $running ]] || return 1
    # shellcheck disable=SC2086 # one id a word
    docker inspect --format '{{.HostConfig.RestartPolicy.Name}}' $running |
        grep -vE '^(always|unless-stopped|on-failure)$' >/dev/null
}

cleanup() {
    local status=$?
    trap '' INT TERM HUP
    trap - EXIT
    if [[ -n $child ]]; then
        kill "$child" 2>/dev/null || true
        wait "$child" 2>/dev/null || true
    fi
    if daemon; then
        docker rm -f "$container" >/dev/null 2>&1 || true
    fi
    if [[ -n $started ]]; then
        if daemon && others; then
            say "leaving Docker Desktop running: other containers use it now"
        else
            say "stopping Docker Desktop"
            # In a process group of its own, where a second Ctrl-C does not
            # end it halfway.
            set -m
            docker desktop stop --timeout 60 >/dev/null 2>&1 &
            # It also waits for Android emulators, which it takes for its own.
            wait "$!" || ! daemon || say "Docker Desktop did not stop"
        fi
    fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

command -v docker >/dev/null || {
    say "needs Docker: https://docs.docker.com/desktop/"
    exit 1
}
if ! daemon; then
    docker desktop version >/dev/null 2>&1 || {
        say "Docker does not answer, and there is no Docker Desktop to start"
        exit 1
    }
    # Docker Desktop kills every qemu it finds when it starts, taking it for
    # a leftover of its own. The Android emulator is one.
    if pgrep qemu-system >/dev/null; then
        say "an Android emulator is running, which Docker Desktop would end as it starts:"
        say "close the emulator, or start it after Docker Desktop"
        exit 1
    fi
    # One that is starting already was started by somebody else.
    if [[ $(docker desktop status --format json 2>/dev/null) != *starting* ]]; then
        started=1
    fi
    say "starting Docker Desktop"
    run docker desktop start --timeout "$start_seconds" >/dev/null || true
    deadline=$((SECONDS + start_seconds))
    until daemon; do
        if ((SECONDS >= deadline)); then
            say "Docker Desktop did not start"
            exit 1
        fi
        run sleep 1
    done
fi

before=$(docker image inspect --format '{{.Id}}' "$image" 2>/dev/null || true)
# Without provenance, which has the time in it, the same image has the same id.
run docker build --provenance=false --target app --tag "$image" "$here"
after=$(docker image inspect --format '{{.Id}}' "$image")
# The image this one replaces, unless a container still runs it.
if [[ -n $before && $before != "$after" ]]; then
    docker rmi "$before" >/dev/null 2>&1 || true
fi

# in_volume <shell commands> [their arguments]: something short about what
# was built.
in_volume() {
    run docker run --rm --init --name "$container" -v "$volume:/target" "$image" sh -euc "$1" - "${@:2}"
}

sources=$repo:/src
check=
if (($# == 0)); then
    check=1
    sources+=:ro
    set -- test/check.sh
    # Cargo reads the fingerprint of everything it uses, and reading a file
    # that was last read days ago is noted in its access time.
    # shellcheck disable=SC2016 # for the shell in the container
    in_volume 'mkdir -p /target/debug/build
        find /target/debug/build -type f -exec touch -a -d "2 days ago" {} +'
fi
# The crates' sources are unpacked anew in a second, and would double the
# volume.
options=(--tmpfs /target/cargo/registry/src)
[[ ! -t 1 ]] || options+=(-e CARGO_TERM_COLOR=always)
# WebKit makes sandboxes of its own.
[[ $1 != test/pages.sh ]] || options+=(--privileged)
run docker run --rm --init --name "$container" "${options[@]}" \
    -v "$sources" -v "$volume:/target" -w /src/linux "$image" "$@"

if [[ -n $check && -z $(docker ps -q --filter "volume=$volume") ]]; then
    # One directory a crate and build. What was linked from there has another
    # name in debug/, and goes when that is the last one.
    # shellcheck disable=SC2016 # for the shell in the container
    in_volume '[ "$(du -sm /target | cut -f1)" -gt "$1" ] || exit 0
        cd /target/debug
        for unit in build/*/*/; do
            [ -n "$(find "$unit" -type f -atime -1 -print -quit)" ] || rm -rf "$unit"
        done
        find . -maxdepth 2 -path ./build -prune -o -type f -links 1 ! -name "*.d" ! -name ".*" -exec rm {} +' \
        "$largest_volume_mb"
fi

say "image $(docker image inspect --format '{{.Size}}' "$image" | awk '{ printf "%d MB", $1 / 1000000 }')," \
    "volume $(docker run --rm --name "$container" -v "$volume:/target:ro" "$image" du -sm /target | cut -f1) MB"
