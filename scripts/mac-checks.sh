#!/usr/bin/env bash
# Runs on this Mac what CI needs one for, in four to six minutes:
#
#   scripts/mac-checks.sh [commit]      origin/main without one
#
# GitHub has no Mac free for one job in three, and takes a quarter of an hour where it
# has. This works in a checkout of its own, ~/Library/Caches/miniphant-checks, which keeps
# what was built for the next time (5 to 13 GB, free to be deleted), and behind everything
# else the Mac has to do. What became of it stands beside the commit on GitHub.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
commit=$(git -C "$repo" rev-parse --verify "${1:-origin/main}^{commit}")
cache=$HOME/Library/Caches/miniphant-checks
tree=$cache/tree
# One at a time, as a second one would change the files under the first. The lock goes
# with the process, however that ends.
mkdir -p "$cache"
if [[ -z ${MAC_CHECKS_LOCKED:-} ]]; then
    MAC_CHECKS_LOCKED=1 exec lockf -k "$cache/lock" "$0" "$commit"
fi

if [[ ! -e $tree/.git ]]; then
    git -C "$repo" worktree prune
    git -C "$repo" worktree add --quiet --detach "$tree" "$commit"
fi
cd "$tree"
git checkout --quiet --force --detach "$commit"
git clean -fdq
# Cargo keeps what every commit before was built of.
if [[ -d target && $(du -sk target | cut -f1) -gt $((8 * 1024 * 1024)) ]]; then
    rm -rf target
fi

says() { # <state> <words>
    gh api --silent "repos/{owner}/{repo}/statuses/$commit" \
        -f context="On a Mac of ours" -f state="$1" -f description="$2" ||
        echo "mac-checks: GitHub was not told: $2" >&2
}

says pending "rust-check, apple-test, ios-check and mac-check run"
# With cargo-nextest, if there is one in the folder.
PATH=$cache/bin:$PATH
unset CARGO_TARGET_DIR
if nice -n 10 scripts/check.sh "$(command -v just)" rust-check apple-test ios-check mac-check; then
    says success "rust-check, apple-test, ios-check and mac-check passed in $((SECONDS / 60)) min $((SECONDS % 60)) s"
else
    says failure "One of rust-check, apple-test, ios-check and mac-check failed"
    exit 1
fi
