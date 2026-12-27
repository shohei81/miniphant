#!/usr/bin/env bash
# Checks the systemd unit and the launch agent packaging/install.sh writes for
# folders that have characters with a meaning to systemd or in XML, with
# stand-ins for the machine and the release.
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
#!/bin/sh
# curl -fsSL -o <file> <url>
cp "$(dirname "$0")/../release/${4##*/}" "$3"
EOS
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
for archive in "$tmp/release"/*.tar.gz; do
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
