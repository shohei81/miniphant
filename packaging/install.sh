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
# Unless you say yes to installing flatpak, nothing runs as root, and nothing
# outside the home directory is changed except the app folder on a Mac.
#
# On a Mac: the app into /Applications (~/Applications when /Applications is
# not writable); the app runs the hub itself, so no service is set up unless
# there is no app (--no-app) or --service asks for one, a launch agent.
# On Linux: the hub as a systemd user service and, on a desktop, the Flatpak
# app. Without flatpak it says which command installs that and, to somebody at
# a terminal, offers to run it: that one asks for the password of an
# administrator.
#
# At the end it says what comes next, and offers to open the app.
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
#
# Sessions go on while the hub is updated: a process of their own holds their
# terminals. `mphd terminals stop` ends them all, before removing Miniphant.
set -eu

repo=https://github.com/shohei81/miniphant
api=https://api.github.com/repos/shohei81/miniphant
installer=https://shohei81.github.io/miniphant/install.sh
app_id=dev.miniphant.Miniphant

version=${MINIPHANT_VERSION:-}
app=${MINIPHANT_APP:-}
app_dir=${MINIPHANT_APP_DIR:-}
bin=${MINIPHANT_BIN:-$HOME/.local/bin}
service=${MINIPHANT_SERVICE:-}

say() {
    printf '%s\n' "$*" >&2
}

fail() {
    say "install.sh: $*"
    exit 1
}

# attended: whether somebody sits at a terminal. Piped into a shell, the script
# itself is the standard input, so answers come from the terminal.
attended() {
    [ -t 2 ] && (: </dev/tty) 2>/dev/null
}

# ask <question>: whether the answer is yes, which Enter means, too.
ask() {
    printf '%s [Y/n] ' "$1" >&2
    read -r reply </dev/tty || return 1
    case $reply in
    '' | [yY]*) ;;
    *) return 1 ;;
    esac
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "needs $1, which is not installed"
}

usage() {
    say "usage: install.sh [--version TAG] [--app | --no-app] [--app-dir DIR] [--bin DIR]"
    say "                  [--service | --no-service]"
    say "The top of https://shohei81.github.io/miniphant/install.sh explains each."
    exit 0
}

# xml <text>: the text with the characters XML reserves escaped.
xml() {
    printf '%s' "$1" | sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g'
}

# unit <text>: the text as it stands in double quotes in a systemd unit.
unit() {
    printf '%s' "$1" | sed 's/[\\"]/\\&/g; s/%/%%/g'
}

# starts <program>: the command of a systemd unit that runs it. systemd takes
# no program with a quote or a backslash in its path, so a shell runs those.
starts() {
    case $1 in
    *[\'\"\\]*)
        printf "/bin/sh -c 'exec \"\$\$0\"' \"%s\"" "$(unit "$1" | sed 's/\$/$$/g')"
        ;;
    *) printf '"%s"' "$(unit "$1")" ;;
    esac
}

while [ $# -gt 0 ]; do
    case $1 in
    --version | --app-dir | --bin)
        [ $# -ge 2 ] || fail "$1 needs a value"
        case $1 in
        --version) version=$2 ;;
        --app-dir) app_dir=$2 ;;
        --bin) bin=$2 ;;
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
# As they were asked for, to be asked for again.
chosen=$version
asked_service=
case $service in
yes) asked_service=--service ;;
no) asked_service=--no-service ;;
esac
# Where Flatpak puts what the menu shows.
exports=${XDG_DATA_HOME:-$HOME/.local/share}/flatpak/exports/share

case $(uname -s) in
Darwin)
    os=macos
    [ "$(uname -m)" = arm64 ] ||
        fail "Miniphant is built for Apple silicon Macs only; on this one, build it from source (see $repo#from-source)"
    sums() { shasum -a 256 "$1"; }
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

# get <file> <url> [<option of curl>]: downloads from GitHub, and tries again
# while it does not answer. Fails when there is no such thing; $final is the
# address it came from.
get() {
    for pause in 2 4 8 16 0; do
        if answer=$(curl -fsSL --connect-timeout 15 --speed-limit 1 --speed-time 30 \
            -w '%{http_code} %{url_effective}' ${3:+"$3"} -o "$1" "$2" 2>"$work/trouble"); then
            final=${answer#* }
            return 0
        fi
        code=${answer%% *}
        case $code in
        404) return 1 ;;
        403 | 429)
            fail "GitHub answers this network no more for now, up to an hour: it was asked too often. Run this again later, or name the version with --version, which asks less."
            ;;
        [45]??) trouble="error $code" ;;
        *) trouble="no connection" ;;
        esac
        if [ "$pause" != 0 ]; then
            say "GitHub does not answer ($trouble). Trying again in $pause seconds."
            sleep "$pause"
        fi
    done
    if [ "$trouble" = "no connection" ]; then
        say "$(tail -n 1 "$work/trouble")"
        fail "cannot reach GitHub. Check the connection to the internet, then run this again."
    fi
    fail "GitHub does not answer ($trouble). That is on its side and mostly over within minutes: run this again then. https://www.githubstatus.com says more."
}

if [ -n "$version" ]; then
    tag=v${version#v}
else
    # The latest release's page redirects to its tag; with no release but
    # pre-releases it goes to the list instead, and the API names the newest.
    get /dev/null "$repo/releases/latest" -I || final=
    case $final in
    */releases/tag/v*) tag=${final##*/} ;;
    *)
        get "$work/releases" "$api/releases?per_page=1" || fail "found no release at $repo/releases"
        tag=$(sed -n 's/^ *"tag_name": *"\(v[^"]*\)".*/\1/p' "$work/releases" | head -1)
        [ -n "$tag" ] || fail "found no release at $repo/releases"
        ;;
    esac
fi
version=${tag#v}

say "Installing Miniphant $version."
get "$work/SHA256SUMS" "$repo/releases/download/$tag/SHA256SUMS" ||
    fail "found no release $tag at $repo/releases"

# fetch <file>: downloads one of the release's files into the work directory
# and checks it; fails when the release has no such file.
fetch() {
    get "$work/$1" "$repo/releases/download/$tag/$1" || return 1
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
# The service runs elsewhere, and nobody expands a quoted ~.
case $bin in
/*) ;;
\~) bin=$HOME ;;
\~/*) bin=$HOME/${bin#\~/} ;;
*) bin=$PWD/$bin ;;
esac
mkdir -p "$bin"
bin=$(cd "$bin" && pwd)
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

# --- The hub as a service ---------------------------------------------------

# What went wrong without keeping the rest from being installed.
failed=
app_agent=$HOME/Library/LaunchAgents/dev.miniphant.Miniphant.hub.plist
# The same up to 0.1.18, and until the app is opened after its update.
earlier_app_agent=$HOME/Library/LaunchAgents/dev.miniphant.app.hub.plist
if [ -z "$service" ]; then
    if [ $os = macos ] && [ "$app" = yes ]; then
        service=no
    else
        service=yes
    fi
fi

launch_agent() {
    if [ -e "$app_agent" ] || [ -e "$earlier_app_agent" ]; then
        say "The Miniphant app already runs a hub on this Mac; not starting a second one."
        return 0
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
    say "mphd runs as the launch agent $label; its log is $logs/mphd.log."
}

user_service() {
    if ! command -v systemctl >/dev/null 2>&1 ||
        ! systemctl --user show-environment >/dev/null 2>&1; then
        failed="found no systemd user session; run again with --no-service and start $bin/mphd yourself"
        service=no
        return 0
    fi
    unit_dir=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
    mkdir -p "$unit_dir"
    cat >"$unit_dir/mphd.service" <<EOF
[Unit]
Description=Miniphant hub
Documentation=$repo

[Service]
ExecStart=$(starts "$bin/mphd")
# The hub starts git and the coding agents, which it finds on this PATH.
Environment="PATH=$(unit "$bin:$PATH")"
# Only the hub is stopped or restarted: the process that holds the terminals,
# which the hub started, goes on, and the sessions in it.
KillMode=process
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
EOF
    systemctl --user daemon-reload
    systemctl --user enable mphd.service >/dev/null 2>&1
    systemctl --user restart mphd.service
    say "mphd runs as a systemd user service."
    # At a desktop one is logged in.
    if [ "$app" = no ] &&
        [ "$(loginctl show-user "$(id -un)" --property=Linger --value 2>/dev/null)" != yes ]; then
        say "It starts when you log in. For it to run while you are logged out:"
        say "  loginctl enable-linger $(id -un)"
    fi
}

if [ "$service" = yes ]; then
    if [ $os = macos ]; then
        launch_agent
    else
        user_service
    fi
fi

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
}

# flatpak_command: what installs flatpak on this system; nothing when that is
# not known.
flatpak_command() {
    if command -v apt-get >/dev/null 2>&1; then
        set -- "apt-get update" "apt-get install -y flatpak"
    elif command -v dnf >/dev/null 2>&1; then
        set -- "dnf install -y flatpak"
    elif command -v zypper >/dev/null 2>&1; then
        set -- "zypper --non-interactive install flatpak"
    elif command -v pacman >/dev/null 2>&1; then
        set -- "pacman -S --noconfirm --needed flatpak"
    else
        return 0
    fi
    if [ "$(id -u)" = 0 ]; then
        printf '%s' "$1${2:+ && $2}"
    elif command -v sudo >/dev/null 2>&1; then
        printf '%s' "sudo $1${2:+ && sudo $2}"
    else
        printf '%s' "su -c '$1${2:+ && $2}'"
    fi
}

# again: the command that runs this once more, as it was run.
again() {
    set -- --app
    [ -z "$chosen" ] || set -- "$@" --version "$chosen"
    [ "$bin" = "$HOME/.local/bin" ] ||
        set -- "$@" --bin "'$(printf '%s' "$bin" | sed "s/'/'\\\\''/g")'"
    [ -z "$asked_service" ] || set -- "$@" "$asked_service"
    printf '%s' "curl -fsSL $installer | sh -s -- $*"
}

# with_flatpak <argument>...: flatpak, which otherwise remarks on the menu not
# showing its apps yet, for which there is in_menu. It reads from $keys.
keys=/dev/null
with_flatpak() {
    XDG_DATA_DIRS="$exports:/var/lib/flatpak/exports/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}" \
        flatpak "$@" <"$keys"
}

# install_flatpak: the app on Linux; $missing says how to get it when it could
# not be installed.
install_flatpak() {
    bundle=Miniphant-$version-linux-$arch.flatpak
    if ! command -v flatpak >/dev/null 2>&1; then
        getting=$(flatpak_command)
        if [ -z "$getting" ]; then
            missing="The app is still missing: it needs flatpak. https://flatpak.org/setup says how to
install that here. Then run this, which goes on from there:

  $(again)"
            return 0
        fi
        if attended; then
            say
            say "The app needs flatpak, which is not installed. This installs it:"
            say
            say "  $getting"
            say
            if ask "Run it now?"; then
                sh -c "$getting" </dev/tty >&2 || say "That did not work."
            fi
        fi
        if ! command -v flatpak >/dev/null 2>&1; then
            missing="The app is still missing: it needs flatpak. This installs both:

  $getting && $(again)"
            return 0
        fi
    fi
    # Flatpak takes the same version again for a mistake.
    if with_flatpak list --user --app --columns=application,version 2>/dev/null |
        grep -qx "${app_id}[[:space:]]*$version"; then
        say "The app is there in this version already."
        return 0
    fi
    if ! fetch "$bundle"; then
        missing="The app is missing: release $tag has no Flatpak for $arch.
docs/packaging.md in $repo says how to build it."
        return 0
    fi
    say
    if with_flatpak info org.gnome.Platform >/dev/null 2>&1; then
        say "Installing the app."
    else
        say "Installing the app. Flatpak also fetches the GNOME runtime it runs on, once: about"
        say "700 MB, and 2.5 GB on the disk. That takes some minutes."
    fi
    # Flatpak shows how far it is on a terminal, and names each part otherwise. It
    # asks the terminal where the cursor is: what it does not read of the answers
    # would stand before the answer to our next question.
    if attended; then quiet='' keys=/dev/tty; else quiet=--noninteractive; fi
    # The runtime comes from Flathub.
    if with_flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo &&
        with_flatpak install --user $quiet -y --bundle "$work/$bundle" >&2; then
        return 0
    fi
    missing="The app is still missing: Flatpak could not install it, for the reason above.
To try once more:

  $(again)"
}

# in_menu: a desktop that was started before flatpak came looks where that puts
# its apps only after the next login, but always in the home folder. Links there
# lead to the app. They stay: GNOME shows it once with both, and not at all until
# the next login when they go.
in_menu() {
    case :${XDG_DATA_DIRS:-}: in
    *":$exports:"* | *":$exports/:"*) return 0 ;;
    esac
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    for file in "applications/$app_id.desktop" "icons/hicolor/512x512/apps/$app_id.png"; do
        # What somebody put there himself stays.
        if [ -e "$data/$file" ] && [ ! -L "$data/$file" ]; then continue; fi
        mkdir -p "$data/${file%/*}"
        ln -sf "$exports/$file" "$data/$file"
    done
}

missing=
if [ "$app" = yes ]; then
    if [ $os = macos ]; then
        install_mac_app
    else
        install_flatpak
        [ -n "$missing" ] || in_menu
    fi
fi

# --- What comes next --------------------------------------------------------

# running: whether the app is open, in the version before this one.
running() {
    if [ $os = macos ]; then
        pgrep -qx Miniphant 2>/dev/null
    else
        with_flatpak ps --columns=application 2>/dev/null | grep -qx "$app_id"
    fi
}

open_app() {
    if [ $os = macos ]; then
        open "$app_dir/Miniphant.app"
    else
        # It stays open when this terminal is closed.
        setsid flatpak run "$app_id" </dev/null >/dev/null 2>&1 &
    fi
}

say
if [ -n "$missing" ]; then
    say "The hub is installed. $missing"
    [ -z "$failed" ] || say
elif [ "$app" = yes ]; then
    if running; then
        say "Miniphant $version is installed. Quit Miniphant and open it again to use it."
    else
        say "Miniphant $version is installed. Next, open it: its first page has all there is to choose."
        if [ $os = macos ]; then
            say "It is in $app_dir."
        else
            say "It is in the menu of your desktop. From a terminal:"
            say
            say "  flatpak run $app_id"
        fi
        if [ -z "$failed" ] && attended; then
            say
            if ask "Open it now?"; then open_app; fi
        fi
    fi
else
    say "Miniphant $version is installed. Next, connect a phone or another computer to it:"
    say
    if [ "$service" = no ]; then
        say "  $bin/mphd         runs the hub: start it first, and leave it running"
    fi
    say "  $bin/mphd pair    shows a code to scan, and a link"
fi
[ -z "$failed" ] || fail "$failed"
[ -z "$missing" ] || exit 1
