#!/usr/bin/env bash
# Checks packaging/install.sh with stand-ins for the machine and the release:
# the systemd unit and the launch agent it writes for folders that have
# characters with a meaning to systemd or in XML, what it does while GitHub does
# not answer, and what it says last on a desktop and on a server.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd -P)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/bin"
for name in linux-x86_64 macos-arm64; do
    name=miniphant-hub-1.2.3-$name
    mkdir -p "$tmp/release/$name"
    # shellcheck disable=SC2016 # expanded by the stand-in, not here
    printf '%s\n' '#!/bin/sh' 'printf "%s\n" "$0"' >"$tmp/release/$name/mphd"
    cp "$tmp/release/$name/mphd" "$tmp/release/$name/mph"
    tar -czf "$tmp/release/$name.tar.gz" -C "$tmp/release" "$name"
done

cat >"$tmp/bin/uname" <<'EOS'
#!/bin/sh
case $1 in -s) echo "$SYSTEM" ;; -m) echo "$MACHINE" ;; esac
EOS
cat >"$tmp/bin/curl" <<'EOS'
#!/usr/bin/env bash
# curl <option>... -o <file> <url>, from a GitHub that does not answer as often
# as the file `silent` says.
while [ $# -gt 1 ]; do
    [ "$1" != -o ] || file=$2
    shift
done
here=$(dirname "$0")/..
left=$(cat "$here/silent" 2>/dev/null || echo 0)
if [ "$left" -gt 0 ]; then
    echo $((left - 1)) >"$here/silent"
    printf '504 %s' "$1"
    exit 22
fi
case $1 in
*/releases/latest) printf '200 %s' "${1%latest}tag/v1.2.3"; exit ;;
esac
if ! [[ $1 == */v1.2.3/* ]] || ! cp "$here/release/${1##*/}" "$file"; then
    printf '404 %s' "$1"
    exit 22
fi
printf '200 %s' "$1"
EOS
printf '#!/bin/sh\n' >"$tmp/bin/sleep"
cat >"$tmp/bin/sha256sum" <<'EOS'
#!/bin/sh
for file; do :; done
exec openssl dgst -sha256 -r "$file"
EOS
cp "$tmp/bin/sha256sum" "$tmp/bin/shasum"
printf '#!/bin/sh\n' >"$tmp/bin/systemctl"
cp "$tmp/bin/systemctl" "$tmp/bin/launchctl"
printf '#!/bin/sh\necho yes\n' >"$tmp/bin/loginctl"
chmod +x "$tmp/bin"/*
echo bundle >"$tmp/release/Miniphant-1.2.3-linux-x86_64.flatpak"
for archive in "$tmp/release"/*.tar.gz "$tmp/release"/*.flatpak; do
    sum=$("$tmp/bin/sha256sum" "$archive")
    echo "${sum%% *}  ${archive##*/}" >>"$tmp/release/SHA256SUMS"
done

# Reads the unit the way systemd does, or the launch agent, and prints what it
# sets PATH to, then runs its command.
cat >"$tmp/start" <<'EOS'
import plistlib, re, shlex, subprocess, sys
if sys.argv[1].endswith(".plist"):
    agent = plistlib.load(open(sys.argv[1], "rb"))
    print("PATH=" + agent["EnvironmentVariables"]["PATH"], flush=True)
    subprocess.run(agent["ProgramArguments"], check=True)
    sys.exit()
settings = dict(line.rstrip("\n").split("=", 1) for line in open(sys.argv[1]) if re.match(r"\w+=", line))
def words(key):
    return [re.sub("%(.)", lambda m: "%" if m[1] == "%" else "<specifier>", word) for word in shlex.split(settings[key])]
print(*words("Environment"), sep="\n", flush=True)
command = words("ExecStart")
if re.search(r"""["'\\]""", command[0]):
    sys.exit("Executable path contains special characters: " + command[0])
command[1:] = [word.replace("$$", "$") for word in command[1:]]
subprocess.run(command, check=True)
EOS

home=$tmp/"a b %h \$d"
path=$tmp/bin:/usr/bin:/bin:$tmp/"\"b\" \\c 'e'"

# check <what> <system> <machine> <service file> <folder of the programs> [<as it is given>]
check() {
    env -u XDG_CONFIG_HOME SYSTEM="$2" MACHINE="$3" HOME="$home" PATH="$path" \
        sh "$here/../packaging/install.sh" --version 1.2.3 --no-app --service --bin "${6:-$5}" 2>/dev/null
    local seen expected
    seen=$(cd / && python3 "$tmp/start" "$home/$4" 2>&1) || true
    expected="PATH=$5:$path
$5/mphd"
    if [[ $seen != "$expected" ]]; then
        printf 'FAIL %s\nexpected:\n%s\nseen:\n%s\n' "$1" "$expected" "$seen" >&2
        exit 1
    fi
    echo "ok $1"
}

unit=.config/systemd/user/mphd.service
agent=Library/LaunchAgents/dev.miniphant.hub.plist
quoted=$tmp/"it's \"b\" \\c %h \$d \${e} <&>"
check "the unit of a home folder and a PATH with special characters" Linux x86_64 "$unit" "$home/.local/bin"
check "the unit of a program with quotes and a backslash in its path" Linux x86_64 "$unit" "$quoted"
check "the launch agent of a program with special characters in its path" Darwin arm64 "$agent" "$quoted"
mkdir "$tmp/here"
cd "$tmp/here"
for service in "Linux x86_64 $unit" "Darwin arm64 $agent"; do
    read -r system machine file <<<"$service"
    check "the service of a relative folder on $system" "$system" "$machine" "$file" "$tmp/my bin" "../my bin/"
    check "the service of a folder with a quoted ~ on $system" "$system" "$machine" "$file" "$home/my bin" \~/"my bin"
done

# says <what> <exit status> <pattern of the whole of what it says> [<option>...]:
# on a Linux desktop, with only the programs of the stand-ins and `tools`.
says() {
    local what=$1 status=$2 pattern=$3 seen=0 said
    shift 3
    said=$(env -u XDG_CONFIG_HOME -u XDG_DATA_HOME SYSTEM=Linux MACHINE=x86_64 \
        DISPLAY=:0 HOME="$tmp/ann" PATH="$tmp/bin:$tmp/tools" \
        sh "$here/../packaging/install.sh" "$@" 2>&1 </dev/null) || seen=$?
    # shellcheck disable=SC2053 # a pattern
    if [[ $seen != "$status" || $said != $pattern ]]; then
        printf 'FAIL %s\nended with %s and said:\n%s\n' "$what" "$seen" "$said" >&2
        exit 1
    fi
    echo "ok $what"
}

unset XDG_DATA_DIRS
mkdir "$tmp/tools"
for tool in sh sed cut cat tail head tar gzip mktemp mkdir cp mv chmod rm id bash dirname basename openssl grep \
    dd ln stty; do
    ln -s "$(command -v "$tool")" "$tmp/tools/$tool"
done
printf '#!/bin/sh\n' >"$tmp/tools/apt-get"
cp "$tmp/tools/apt-get" "$tmp/tools/sudo"
chmod +x "$tmp/tools/apt-get" "$tmp/tools/sudo"

echo 2 >"$tmp/silent"
says "it tries again while GitHub does not answer" 0 \
    "GitHub does not answer (error 504)*again in 4 seconds.
Installing Miniphant 1.2.3.*Next, connect a phone*/mphd pair *" --no-app
echo 99 >"$tmp/silent"
says "it says so when GitHub goes on not answering" 1 "*install.sh: GitHub does not answer (error 504)*run this again*"
rm "$tmp/silent"
says "a release that is not there is none" 1 "*install.sh: found no release v9*" --version 9
says "without flatpak the last word is the command that leads to the app" 1 \
    "*The hub is installed. The app is still missing*
  sudo apt-get update && sudo apt-get install -y flatpak && curl -fsSL https://*/install.sh | sh -s -- --app --bin '$tmp/it'\\\\''s' --no-service" \
    --bin "$tmp/it's" --service --no-service

# On a terminal it asks where the cursor is, to show how far it is, and reads the
# answer from its input.
cat >"$tmp/bin/flatpak" <<'EOS'
#!/bin/sh
echo "$*" >>"$(dirname "$0")/../flatpak"
if [ "$1" = install ]; then
    exports=$HOME/.local/share/flatpak/exports/share/applications
    mkdir -p "$exports"
    echo entry >"$exports/dev.miniphant.Miniphant.desktop"
fi
if [ "$1" = install ] && [ -t 2 ]; then
    printf '\033[6n' >&2
    if [ -t 0 ]; then
        before=$(stty -g)
        stty -icanon -echo
        dd bs=1 count=7 of=/dev/null 2>/dev/null
        stty "$before"
    fi
fi
[ "$1" != info ]
EOS
printf '#!/bin/sh\nexec "$@"\n' >"$tmp/bin/setsid"
chmod +x "$tmp/bin/flatpak" "$tmp/bin/setsid"
share=$tmp/ann/.local/share
says "with flatpak it leads to the app" 0 \
    "*mphd runs as a systemd user service.*about
700 MB*Miniphant 1.2.3 is installed.*in the menu of your desktop. From a terminal:

  flatpak run dev.miniphant.Miniphant"
grep -q "^install --user .*--bundle .*x86_64.flatpak$" "$tmp/flatpak"
entry=$share/applications/dev.miniphant.Miniphant.desktop
[[ $(cat "$entry") = entry ]]
echo "ok the menu has the app before the next login"
known=$share/flatpak/exports/share:/usr/share
XDG_DATA_DIRS=$known says "the menu keeps it after the next login" 0 "*in the menu*"
[[ -L $entry ]]
rm "$entry"
XDG_DATA_DIRS=$known says "a desktop that knows flatpak needs no links" 0 "*in the menu*"
[[ ! -L $entry ]]
echo mine >"$entry"
says "an entry that somebody made stays" 0 "*in the menu*"
[[ $(cat "$entry") = mine ]]
rm "$entry"

# The terminal says where its cursor is as often as it is asked, and somebody
# presses Enter at each question.
cat >"$tmp/terminal" <<'EOS'
import os
import pty
import sys

child, terminal = pty.fork()
if child == 0:
    os.execvp(sys.argv[1], sys.argv[1:])
said, answered = b"", {b"\x1b[6n": 0, b"[Y/n] ": 0}
while True:
    try:
        new = os.read(terminal, 4096)
    except OSError:
        break
    if not new:
        break
    said += new
    for asks, answer in ((b"\x1b[6n", b"\x1b[24;1R"), (b"[Y/n] ", b"\r")):
        while said.count(asks) > answered[asks]:
            answered[asks] += 1
            os.write(terminal, answer)
sys.stdout.buffer.write(said)
sys.exit(os.waitstatus_to_exitcode(os.waitpid(child, 0)[1]))
EOS
cat >"$tmp/shell" <<'EOS'
# shell <where its app says that it runs> <sleep> <installer>
sh "$3" || exit
for _ in {1..50}; do
    ! grep -qx "run dev.miniphant.Miniphant" "$1" || exit 0
    "$2" 0.1
done
exit 1
EOS
python=$(command -v python3)
sleep=$(command -v sleep)
: >"$tmp/flatpak"
if ! env -u XDG_CONFIG_HOME -u XDG_DATA_HOME SYSTEM=Linux MACHINE=x86_64 \
    DISPLAY=:0 HOME="$tmp/ann" PATH="$tmp/bin:$tmp/tools" \
    "$python" "$tmp/terminal" bash "$tmp/shell" "$tmp/flatpak" "$sleep" "$here/../packaging/install.sh" >"$tmp/said"; then
    printf 'FAIL Enter opens the app after Flatpak drew on the terminal\nit said:\n%s\n' "$(cat -v "$tmp/said")" >&2
    exit 1
fi
echo "ok Enter opens the app after Flatpak drew on the terminal"
