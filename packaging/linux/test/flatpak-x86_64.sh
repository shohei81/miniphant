#!/bin/sh
# Tries the x86_64 Flatpak on an arm64 machine with Docker: installs the
# bundle in an x86_64 (emulated) Debian 13 container, runs the app in the
# session of linux/test/session.sh, and photographs the screen.
#
#   packaging/linux/test/flatpak-x86_64.sh linux/target/Miniphant-<version>-linux-x86_64.flatpak
#
# Leaves linux/target/flatpak-x86_64/screenshot.png. The GNOME runtime comes
# from the volume packaging/linux/flatpak-x86_64.sh fills. Two things differ
# from an x86_64 computer, because the emulator cannot create namespaces
# and flatpak's seccomp filter only knows x86_64 system calls: bwrap is the
# arm64 one, and runs the app without the filter (bwrap-noseccomp.py).
set -eu

root=$(cd "$(dirname "$0")/../../.." && pwd)
bundle=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
case $bundle in "$root"/*) bundle=/src/${bundle#"$root"/} ;; *) echo "$1 is not in $root" >&2; exit 1 ;; esac
name=miniphant-flatpak-x86_64-try

docker rm -f "$name" >/dev/null 2>&1 || true
docker run -d --platform linux/amd64 --privileged --name "$name" \
    -v "$root:/src" -v miniphant-flatpak-x86_64:/root/.local/share/flatpak -w /src \
    debian:trixie sleep infinity >/dev/null
trap 'docker rm -f "$name" >/dev/null' EXIT
docker exec "$name" sh -c '
    dpkg --add-architecture arm64 && apt-get update -qq &&
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
        flatpak bubblewrap:arm64 dbus xvfb xauth gnome-keyring pulseaudio pulseaudio-utils \
        python3 python3-gi gir1.2-glib-2.0 xdg-desktop-portal xdg-desktop-portal-gtk \
        imagemagick procps ca-certificates >/dev/null'
docker exec -e bundle="$bundle" "$name" sh -c '
    set -e
    flatpak install --user --noninteractive -y --reinstall --bundle "$bundle" >/dev/null 2>&1
    . linux/test/session.sh
    export FLATPAK_BWRAP=/src/packaging/linux/test/bwrap-noseccomp.py
    flatpak run dev.miniphant.Miniphant >/tmp/app.log 2>&1 &
    # The window under emulation takes a while.
    sleep 75
    pgrep -f /app/bin/miniphant >/dev/null || { cat /tmp/app.log; exit 1; }
    mkdir -p linux/target/flatpak-x86_64
    import -window root linux/target/flatpak-x86_64/screenshot.png'
echo linux/target/flatpak-x86_64/screenshot.png
