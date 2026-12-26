#!/bin/sh
# Runs a hub in the session of session.sh, whose home it uses, with a
# stand-in for Claude Code (claude.py) and a git repository to work in. The
# app offers to use it when it starts. Build both first:
#
#   cargo build --manifest-path ../Cargo.toml -p mphantd && cargo build
#   . test/session.sh && test/hub.sh && /target/debug/miniphant
set -eu
bin=${CARGO_TARGET_DIR:-/target}/debug
mkdir -p "$HOME/.local/bin" "$HOME/.ssh" "$HOME/bin" "$HOME/src/miniphant/scripts" "$HOME/src/dotfiles" "$HOME/研究/論文"
install -m 755 "$(dirname "$0")/claude.py" "$HOME/bin/claude"
install -m 755 "$(dirname "$0")/ssh.py" "$HOME/bin/ssh"
printf 'Host gpu-01\n  User ann\n  HostName gpu-01.example.net\n' >"$HOME/.ssh/config"
ln -sf "$bin/mphd" "$HOME/.local/bin/mphd"
# The folders zoxide would know.
cat >"$HOME/bin/zoxide" <<ZOXIDE
#!/bin/sh
printf '%s\n' "$HOME/src/miniphant" "$HOME/src/dotfiles" "$HOME/研究/論文"
ZOXIDE
chmod 755 "$HOME/bin/zoxide"
printf 'export PATH="$HOME/bin:$PATH"\nPS1="\\w \\$ "\n' | tee "$HOME/.bashrc" >"$HOME/.profile"
cd "$HOME/src/miniphant"
if [ ! -d .git ]; then
    git init -q -b main
    git config user.name Ann && git config user.email ann@example.com
    printf '#!/bin/sh\nset -eu\nrm -rf target\necho cleaned\n' >scripts/clean.sh
    printf '# Miniphant\n\nCoding agents, from the keyboard.\n\n日本語の行です。\n' >README.md
    seq 1 400 | sed 's/^/const LINE_/; s/$/: u32 = 1; \/\/ すべての行/' >lib.rs
    git add . && git commit -qm "First" && git checkout -q -b fix-clean
    printf '#!/bin/sh\nset -eu\n# Only what this build made.\ncargo clean -p "$1"\necho "cleaned $1"\n' >scripts/clean.sh
    sed -i 's/^const LINE_20:.*/const LINE_20: u32 = 20; \/\/ 二十/; 200d' lib.rs
fi
# What Claude Code last read of its limits.
printf '{"cachedUsageUtilization": {"fetchedAtMs": %s000, "utilization": {
    "five_hour": {"utilization": 42, "resets_at": "2099-01-01T00:00:00+00:00"},
    "seven_day": {"utilization": 18, "resets_at": "2099-01-01T00:00:00+00:00"}}}}' "$(date +%s)" >"$HOME/.claude.json"
export SHELL=/bin/bash MPHANT_HOME="$HOME/.mphant" MPHANT_LISTEN=127.0.0.1:4747
cd "$HOME"
if ! pgrep -x mphd >/dev/null; then
    # Nothing here talks to a relay.
    "$bin/mphd" relay off >/dev/null
    setsid "$bin/mphd" >/tmp/hub.log 2>&1 </dev/null &
    until [ -s "$MPHANT_HOME/listen" ]; do sleep 0.2; done
fi
# Other machines, each with a hub of its own, named by what `hostname` says:
# "studio" is seen nearby, "build-01" gives a link, "gpu-01" is reached with
# ssh.py, "kitchen" wants in,
# "den" gives a link with which "attic" comes along.
other() { # its name, its port
    mkdir -p "/tmp/$1/bin" "/tmp/$1/.local/bin"
    ln -sf "$bin/mphd" "/tmp/$1/.local/bin/mphd"
    printf '#!/bin/sh\necho %s\n' "$1" >"/tmp/$1/bin/hostname"
    chmod 755 "/tmp/$1/bin/hostname"
    printf 'PATH="$HOME/bin:$PATH"\n' >"/tmp/$1/.profile"
    export MPHANT_HOME="/tmp/$1/.mphant" MPHANT_LISTEN="127.0.0.1:$2"
    [ -s "$MPHANT_HOME/listen" ] && return
    "$bin/mphd" relay off >/dev/null
    PATH="/tmp/$1/bin:$PATH" setsid "$bin/mphd" >"/tmp/$1/hub.log" 2>&1 </dev/null &
    echo $! >"/tmp/$1/pid"
    until [ -s "$MPHANT_HOME/listen" ]; do sleep 0.2; done
    PATH="/tmp/$1/bin:$PATH" "$bin/mphd" join --name visible --kind computer |
        grep -o 'mphant://[^"]*' >"/tmp/$1/login"
}
other studio 4848
other build-01 4849
other gpu-01 4850
other kitchen 4851
other den 4852
other attic 4853
