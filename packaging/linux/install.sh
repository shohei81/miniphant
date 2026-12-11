#!/bin/sh
# Installs the Miniphant hub (mphd) and command line (mph) for this user on
# Linux, and runs the hub as a systemd user service.
#
#   curl -fsSL https://github.com/shohei81/miniphant/releases/latest/download/install.sh | sh
#
# Downloads the release's archive for this machine, checks it against the
# release's SHA256SUMS, puts the two programs in ~/.local/bin and starts
# mphd.service. Nothing outside the home directory is changed and nothing
# runs as root.
#
# Environment, all optional:
#   MPH_VERSION   a release tag, e.g. v0.1.0; default the latest release.
#   MPH_BIN       where the programs go; default ~/.local/bin.
#   MPH_LISTEN    the address the hub listens on; default 127.0.0.1:4747,
#                 which only this machine reaches. A Tailscale address
#                 (100.x.y.z:4747) lets your other devices reach it.
#   MPH_VAULT     where the hub keeps app secrets: file (the default), an
#                 owner-only file in ~/.mphant, or secret-service, the
#                 desktop's keyring (GNOME Keyring, KWallet; needs
#                 secret-tool). Secrets stay where they were stored.
#   MPH_NO_SERVICE=1  install the programs only.
set -eu

repo=https://github.com/shohei81/miniphant
bin=${MPH_BIN:-$HOME/.local/bin}
listen=${MPH_LISTEN:-127.0.0.1:4747}
vault=${MPH_VAULT:-file}
unit_dir=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
unit=$unit_dir/mphd.service

say() {
    printf '%s\n' "$*" >&2
}

fail() {
    say "install.sh: $*"
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "needs $1"
}

[ "$(uname -s)" = Linux ] || fail "is for Linux; on a Mac, use the app or Homebrew"
need curl
need tar
need sha256sum
case $vault in
file) ;;
secret-service) need secret-tool ;;
*) fail "MPH_VAULT is file or secret-service, not $vault" ;;
esac

case $(uname -m) in
x86_64 | amd64) arch=x86_64 ;;
aarch64 | arm64) arch=arm64 ;;
*) fail "no release is built for $(uname -m); build from source with cargo" ;;
esac

if [ -n "${MPH_VERSION:-}" ]; then
    tag=$MPH_VERSION
else
    # The latest release's page redirects to its tag.
    tag=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$repo/releases/latest")
    tag=${tag##*/}
    case $tag in
    v*) ;;
    *) fail "found no release at $repo/releases" ;;
    esac
fi
version=${tag#v}
name=miniphant-hub-$version-linux-$arch

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

say "Downloading Miniphant $version for $arch..."
curl -fsSL -o "$work/$name.tar.gz" "$repo/releases/download/$tag/$name.tar.gz"
curl -fsSL -o "$work/SHA256SUMS" "$repo/releases/download/$tag/SHA256SUMS"
(cd "$work" && grep " $name.tar.gz\$" SHA256SUMS | sha256sum -c --quiet -) ||
    fail "the download does not match the release's checksum"
tar -xzf "$work/$name.tar.gz" -C "$work"

mkdir -p "$bin"
for program in mphd mph; do
    # Beside the old one first, then renamed over it, so a running hub
    # keeps the file it started from.
    cp "$work/$name/$program" "$bin/.$program.new"
    chmod 755 "$bin/.$program.new"
    mv -f "$bin/.$program.new" "$bin/$program"
done
say "Installed mphd and mph in $bin"
case ":$PATH:" in
*":$bin:"*) ;;
*) say "Add $bin to PATH to run them by name." ;;
esac

if [ "${MPH_NO_SERVICE:-}" = 1 ]; then
    say "Start the hub with: $bin/mphd"
    exit 0
fi
need systemctl
systemctl --user show-environment >/dev/null 2>&1 ||
    fail "found no systemd user session; set MPH_NO_SERVICE=1 and start $bin/mphd yourself"

mkdir -p "$unit_dir"
cat >"$unit" <<EOF
[Unit]
Description=Miniphant hub
Documentation=$repo
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$bin/mphd
Environment=MPHANT_LISTEN=$listen
Environment=MPHANT_VAULT=$vault
# The hub starts the bots' harnesses, which it finds on this PATH.
Environment=PATH=$bin:/usr/local/bin:/usr/bin:/bin
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
EOF
systemctl --user daemon-reload
systemctl --user enable mphd.service >/dev/null
systemctl --user restart mphd.service
say "mphd runs as a systemd user service, listening on $listen."
if [ "$(loginctl show-user "$(id -un)" --property=Linger --value 2>/dev/null)" != yes ]; then
    say "It starts when you log in. For it to run while you are logged out:"
    say "  loginctl enable-linger $(id -un)"
fi
# A hub on every address is paired at the one the device reaches it by.
case $listen in
0.0.0.0:* | \[::\]:*) addr="<this machine's address>:${listen##*:}" ;;
*) addr=$listen ;;
esac
say "Pair a device with it:"
say "  $bin/mphd pair phone --addr $addr"
