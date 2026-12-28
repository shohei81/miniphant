#!/bin/sh
# Sets what GitHub says about the repository beside its files: the description,
# the landing page's address and the topics. A step of every release
# (docs/releasing.md); --print only shows the description.
#
# The description begins with the line under the README's title, so it changes
# with it.
set -eu

cd "$(dirname "$0")/.."
line=$(sed -n 's|^<p align="center">\([^<]*\)</p>$|\1|p' README.md | head -n 1)
[ -n "$line" ] || {
    echo "about.sh: README.md has no line under its title" >&2
    exit 1
}
about="$line For Mac, Linux and Android, with standard keys or Vim's. Free and open source."
# What GitHub takes.
[ "${#about}" -le 350 ] || {
    echo "about.sh: the description is ${#about} characters long, 350 are the most" >&2
    exit 1
}
echo "$about"
[ "${1:-}" = --print ] && exit

gh repo edit shohei81/miniphant --description "$about" \
    --homepage https://shohei81.github.io/miniphant/ \
    --add-topic ai-agents,android,claude-code,codex,coding-agents,ios,keyboard-driven,linux \
    --add-topic macos,neovim,opencode,remote,rust,self-hosted,tailscale,terminal,vim
