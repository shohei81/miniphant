#!/usr/bin/env bash
# Checks the systemd unit packaging/install.sh writes for a home folder and a
# PATH that have characters with a meaning to systemd, with stand-ins for the
# machine and the release.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

name=miniphant-hub-1.2.3-linux-x86_64
mkdir -p "$tmp/bin" "$tmp/release/$name"
# shellcheck disable=SC2016 # expanded by the stand-in, not here
printf '%s\n' '#!/bin/sh' 'printf "%s\n" "$0"' >"$tmp/release/$name/mphd"
cp "$tmp/release/$name/mphd" "$tmp/release/$name/mph"
tar -czf "$tmp/release/$name.tar.gz" -C "$tmp/release" "$name"

cat >"$tmp/bin/uname" <<'EOS'
#!/bin/sh
case $1 in -s) echo Linux ;; -m) echo x86_64 ;; esac
EOS
cat >"$tmp/bin/curl" <<'EOS'
#!/bin/sh
# curl -fsSL -o <file> <url>
cp "$(dirname "$0")/../release/${4##*/}" "$3"
EOS
cat >"$tmp/bin/sha256sum" <<'EOS'
#!/bin/sh
exec openssl dgst -sha256 -r "$1"
EOS
printf '#!/bin/sh\n' >"$tmp/bin/systemctl"
printf '#!/bin/sh\necho yes\n' >"$tmp/bin/loginctl"
chmod +x "$tmp/bin"/*
sum=$("$tmp/bin/sha256sum" "$tmp/release/$name.tar.gz")
echo "${sum%% *}  $name.tar.gz" >"$tmp/release/SHA256SUMS"

# Reads the unit the way systemd does and prints what it sets PATH to, then
# runs its command.
cat >"$tmp/start" <<'EOS'
import re, shlex, subprocess, sys
settings = dict(line.rstrip("\n").split("=", 1) for line in open(sys.argv[1]) if re.match(r"\w+=", line))
def words(key):
    return [re.sub("%(.)", lambda m: "%" if m[1] == "%" else "<specifier>", word) for word in shlex.split(settings[key])]
print(*words("Environment"), sep="\n", flush=True)
command = words("ExecStart")
if re.search(r"""["'\\]""", command[0]):
    sys.exit("Executable path contains special characters: " + command[0])
subprocess.run(command, check=True)
EOS

# systemd runs no program with a quote or a backslash in its path, so those
# are in PATH only.
home=$tmp/"a b %h \$d"
path=$tmp/bin:/usr/bin:/bin:$tmp/"\"b\" \\c 'e'"
env -u XDG_CONFIG_HOME -u MINIPHANT_BIN HOME="$home" PATH="$path" \
    sh "$here/../packaging/install.sh" --version 1.2.3 --no-app --service 2>/dev/null
seen=$(python3 "$tmp/start" "$home/.config/systemd/user/mphd.service" 2>&1) || true
expected="PATH=$home/.local/bin:$path
$home/.local/bin/mphd"
if [[ $seen != "$expected" ]]; then
    printf 'FAIL the unit of a home folder and a PATH with special characters\nexpected:\n%s\nseen:\n%s\n' "$expected" "$seen" >&2
    exit 1
fi
echo "ok the unit of a home folder and a PATH with special characters"
