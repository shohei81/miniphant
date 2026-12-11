#!/bin/sh
# Installs Miniphant on a Mac (Apple silicon) or on Linux (x86_64, arm64):
# the hub (mphd) and the command line (mph) for this user, the app on a
# desktop, and optionally the hub as a service that starts at login.
#
#   curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
#   curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh -s -- --no-app
#
# It downloads the release's files for this machine, checks each against the
# release's SHA256SUMS and installs them; running it again updates them.
# Nothing runs as root, and nothing outside the home directory is changed
# except the app folder on a Mac.
#
# On a Mac: the app into /Applications (~/Applications when /Applications is
# not writable); the app runs the hub itself, so no service is set up unless
# there is no app (--no-app) or --service asks for one, a launch agent.
# On Linux: the Flatpak app when there is a desktop and flatpak, and the hub
# as a systemd user service.
#
# Options, or the environment variable beside each:
#   --version TAG     MINIPHANT_VERSION  a release, e.g. v0.1.1; default the
#                     latest release, or the newest pre-release while there
#                     is no release.
#   --app, --no-app   MINIPHANT_APP=yes|no  install the app; default yes on a
#                     Mac and on a Linux desktop.
#   --app-dir DIR     MINIPHANT_APP_DIR  where the Mac app goes.
#   --bin DIR         MINIPHANT_BIN  where mphd and mph go; default ~/.local/bin.
#   --service, --no-service  MINIPHANT_SERVICE=yes|no  run the hub at login.
#   --listen ADDR     MINIPHANT_LISTEN  the address the hub listens on;
#                     default 127.0.0.1:4747, which only this machine
#                     reaches. A Tailscale address (100.x.y.z:4747) lets your
#                     other devices reach it.
#   --vault KIND      MINIPHANT_VAULT  where the hub keeps app secrets: on a
#                     Mac keychain (the default) or file; on Linux file (the
#                     default, an owner-only file in ~/.mphant) or
#                     secret-service, the desktop's keyring.
set -eu

repo=https://github.com/shohei81/miniphant
api=https://api.github.com/repos/shohei81/miniphant

version=${MINIPHANT_VERSION:-}
app=${MINIPHANT_APP:-}
app_dir=${MINIPHANT_APP_DIR:-}
bin=${MINIPHANT_BIN:-$HOME/.local/bin}
service=${MINIPHANT_SERVICE:-}
listen=${MINIPHANT_LISTEN:-127.0.0.1:4747}
vault=${MINIPHANT_VAULT:-}

say() {
    printf '%s\n' "$*" >&2
}

fail() {
    say "install.sh: $*"
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "needs $1, which is not installed"
}

usage() {
    say "usage: install.sh [--version TAG] [--app | --no-app] [--app-dir DIR] [--bin DIR]"
    say "                  [--service | --no-service] [--listen ADDR] [--vault KIND]"
    say "The top of https://shohei81.github.io/miniphant/install.sh explains each."
    exit 0
}

# xml <text>: the text with the characters XML reserves escaped.
xml() {
    printf '%s' "$1" | sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g'
}

while [ $# -gt 0 ]; do
    case $1 in
    --version | --app-dir | --bin | --listen | --vault)
        [ $# -ge 2 ] || fail "$1 needs a value"
        case $1 in
        --version) version=$2 ;;
        --app-dir) app_dir=$2 ;;
        --bin) bin=$2 ;;
        --listen) listen=$2 ;;
        --vault) vault=$2 ;;
        esac
        shift
        ;;
    --app) app=yes ;;
    --no-app) app=no ;;
    --service) service=yes ;;
    --no-service) service=no ;;
    -h | --help) usage ;;
    *) fail "does not know $1; --help lists the options" ;;
    esac
    shift
done

case $(uname -s) in
Darwin)
    os=macos
    [ "$(uname -m)" = arm64 ] ||
        fail "Miniphant is built for Apple silicon Macs only; on this one, build it from source (see $repo#from-source)"
    sums() { shasum -a 256 "$1"; }
    vault=${vault:-keychain}
    case $vault in
    keychain | file) ;;
    *) fail "the vault on a Mac is keychain or file, not $vault" ;;
    esac
    ;;
Linux)
    os=linux
    case $(uname -m) in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=arm64 ;;
    *) fail "no release is built for $(uname -m); build from source with cargo (see $repo#from-source)" ;;
    esac
    need sha256sum
    sums() { sha256sum "$1"; }
    vault=${vault:-file}
    case $vault in
    file) ;;
    secret-service) need secret-tool ;;
    *) fail "the vault on Linux is file or secret-service, not $vault" ;;
    esac
    ;;
*) fail "Miniphant runs on macOS and Linux, not $(uname -s)" ;;
esac
need curl
need tar

for answer in "app=$app" "service=$service"; do
    case ${answer#*=} in
    '' | yes | no) ;;
    *) fail "${answer%%=*} is yes or no, not ${answer#*=}" ;;
    esac
done

if [ -z "$app" ]; then
    if [ $os = macos ] || [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
        app=yes
    else
        app=no
    fi
fi

if [ -n "$version" ]; then
    tag=v${version#v}
else
    # The latest release's page redirects to its tag; with no release but
    # pre-releases it goes to the list instead, and the API names the newest.
    tag=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$repo/releases/latest")
    case $tag in
    */releases/tag/v*) tag=${tag##*/} ;;
    *)
        tag=$(curl -fsSL "$api/releases?per_page=1" |
            sed -n 's/^ *"tag_name": *"\(v[^"]*\)".*/\1/p' | head -1)
        [ -n "$tag" ] || fail "found no release at $repo/releases"
        ;;
    esac
fi
version=${tag#v}

work=$(mktemp -d)
mounted=
cleanup() {
    if [ -n "$mounted" ]; then
        hdiutil detach -quiet "$mounted" || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

say "Installing Miniphant $version."
curl -fsSL -o "$work/SHA256SUMS" "$repo/releases/download/$tag/SHA256SUMS" ||
    fail "found no release $tag at $repo/releases"

# fetch <file>: downloads one of the release's files into the work directory
# and checks it; fails when the release has no such file.
fetch() {
    curl -fsSL -o "$work/$1" "$repo/releases/download/$tag/$1" || return 1
    expected=$(sed -n "s/^\([0-9a-f]\{64\}\)  $1\$/\1/p" "$work/SHA256SUMS")
    [ -n "$expected" ] || fail "$1 is not in the release's SHA256SUMS"
    [ "$(sums "$work/$1" | cut -d' ' -f1)" = "$expected" ] ||
        fail "$1 does not match the release's checksum; nothing was installed from it"
}

# --- The hub and the command line -------------------------------------------

if [ $os = macos ]; then
    hub=miniphant-hub-$version-macos-arm64
else
    hub=miniphant-hub-$version-linux-$arch
fi
fetch "$hub.tar.gz" || fail "the release has no $hub.tar.gz"
tar -xzf "$work/$hub.tar.gz" -C "$work"
mkdir -p "$bin"
for program in mphd mph; do
    # Beside the old one first, then renamed over it, so a running hub keeps
    # the file it started from.
    cp "$work/$hub/$program" "$bin/.$program.new"
    chmod 755 "$bin/.$program.new"
    mv -f "$bin/.$program.new" "$bin/$program"
done
say "Installed mphd and mph in $bin."
case ":$PATH:" in
*":$bin:"*) ;;
*)
    say "To run them by name, add $bin to PATH, e.g.:"
    say "  echo 'export PATH=\"$bin:\$PATH\"' >>~/.profile"
    ;;
esac

# --- The app ----------------------------------------------------------------

install_mac_app() {
    dmg=Miniphant-$version.dmg
    fetch "$dmg" || fail "the release has no $dmg"
    if [ -z "$app_dir" ]; then
        if [ -w /Applications ]; then
            app_dir=/Applications
        else
            app_dir=$HOME/Applications
        fi
    fi
    mkdir -p "$app_dir"
    mounted=$work/image
    mkdir "$mounted"
    hdiutil attach -quiet -nobrowse -readonly -noautoopen -mountpoint "$mounted" "$work/$dmg"
    # Copied beside the old app, then swapped, so a failed copy leaves the
    # old one in place.
    rm -rf "$app_dir/.Miniphant.app.new"
    ditto "$mounted/Miniphant.app" "$app_dir/.Miniphant.app.new"
    hdiutil detach -quiet "$mounted"
    mounted=
    rm -rf "$app_dir/Miniphant.app"
    mv "$app_dir/.Miniphant.app.new" "$app_dir/Miniphant.app"
    say "Installed Miniphant.app in $app_dir."
    if pgrep -qx Miniphant 2>/dev/null; then
        say "Miniphant is running: quit it and open it again to use this version."
    fi
}

install_flatpak() {
    bundle=Miniphant-$version-linux-$arch.flatpak
    if ! command -v flatpak >/dev/null 2>&1; then
        say "Not installing the app: it is a Flatpak, and flatpak is not installed."
        say "Install flatpak (e.g. sudo apt install flatpak, sudo dnf install flatpak),"
        say "then run this again, or install $bundle from $repo/releases/tag/$tag."
        return 0
    fi
    if ! fetch "$bundle"; then
        say "Not installing the app: release $tag has no Flatpak for $arch."
        say "Build it from source (docs/packaging.md in $repo says how)."
        return 0
    fi
    # The app runs on the GNOME runtime, which comes from Flathub.
    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user --noninteractive --reinstall -y --bundle "$work/$bundle" >/dev/null
    say "Installed the Miniphant app (dev.miniphant.Miniphant) with Flatpak."
}

if [ "$app" = yes ]; then
    if [ $os = macos ]; then
        install_mac_app
    else
        install_flatpak
    fi
fi

# --- The hub as a service ---------------------------------------------------

app_agent=$HOME/Library/LaunchAgents/dev.miniphant.app.hub.plist
if [ -z "$service" ]; then
    if [ $os = macos ] && [ "$app" = yes ]; then
        service=no
    else
        service=yes
    fi
fi

# A hub on every address is paired at the one the device reaches it by.
case $listen in
0.0.0.0:* | \[::\]:*) addr="<this machine's address>:${listen##*:}" ;;
*) addr=$listen ;;
esac

if [ "$service" = no ]; then
    if [ $os = macos ] && [ "$app" = yes ]; then
        say "Open Miniphant and choose Run the hub: the app runs the hub on this Mac from then on."
    else
        say "Start the hub with: $bin/mphd"
    fi
    exit 0
fi

if [ $os = macos ]; then
    if [ -e "$app_agent" ]; then
        say "The Miniphant app already runs a hub on this Mac; not starting a second one."
        exit 0
    fi
    label=dev.miniphant.hub
    agents=$HOME/Library/LaunchAgents
    plist=$agents/$label.plist
    logs=$HOME/Library/Logs/Miniphant
    mkdir -p "$agents" "$logs"
    cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>$label</string>
	<key>ProgramArguments</key>
	<array>
		<string>$(xml "$bin/mphd")</string>
	</array>
	<key>EnvironmentVariables</key>
	<dict>
		<key>HOME</key>
		<string>$(xml "$HOME")</string>
		<key>PATH</key>
		<string>$(xml "$bin:$PATH")</string>
		<key>MPHANT_LISTEN</key>
		<string>$listen</string>
		<key>MPHANT_VAULT</key>
		<string>$vault</string>
	</dict>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>SuccessfulExit</key>
		<false/>
	</dict>
	<key>StandardOutPath</key>
	<string>$(xml "$logs/mphd.log")</string>
	<key>StandardErrorPath</key>
	<string>$(xml "$logs/mphd.log")</string>
</dict>
</plist>
EOF
    domain=gui/$(id -u)
    launchctl bootout "$domain/$label" 2>/dev/null || true
    launchctl bootstrap "$domain" "$plist"
    say "mphd runs as the launch agent $label, listening on $listen; its log is $logs/mphd.log."
else
    if ! command -v systemctl >/dev/null 2>&1 ||
        ! systemctl --user show-environment >/dev/null 2>&1; then
        fail "found no systemd user session; run again with --no-service and start $bin/mphd yourself"
    fi
    unit_dir=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
    mkdir -p "$unit_dir"
    cat >"$unit_dir/mphd.service" <<EOF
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
Environment="PATH=$(printf '%s' "$bin:$PATH" | sed 's/%/%%/g')"
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
EOF
    systemctl --user daemon-reload
    systemctl --user enable mphd.service >/dev/null 2>&1
    systemctl --user restart mphd.service
    say "mphd runs as a systemd user service, listening on $listen."
    if [ "$(loginctl show-user "$(id -un)" --property=Linger --value 2>/dev/null)" != yes ]; then
        say "It starts when you log in. For it to run while you are logged out:"
        say "  loginctl enable-linger $(id -un)"
    fi
fi
say "Pair a device with it:"
say "  $bin/mphd pair phone --addr $addr"
