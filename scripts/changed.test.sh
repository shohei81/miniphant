#!/usr/bin/env bash
# Checks scripts/changed.sh: that a change leads to the parts it can break, that
# what it does not know leads to all, and that nothing gets lost between two runs.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
expect() { # <what> <expected> <seen>
    if [[ $2 == "$3" ]]; then
        echo "ok $1"
    else
        printf 'FAIL %s\nexpected: %s\nseen:     %s\n' "$1" "$2" "$3" >&2
        fail=1
    fi
}
line() { tr '\n' ' ' | sed 's/ $//'; }
of() { printf '%s\n' "$@" | "$here/changed.sh" --files | line; }

all="rust-check releases-check scripts-test icons-check android-check linux-check apple-test ios-check mac-check"
expect "all parts are those of \`just check\` on a Mac" \
    "$(sed -n 's/^checks := //p' "$here/../justfile" | tr -d '"+{}' | sed -E 's/ if os\(\) == macos | else //g' | xargs)" "$all"
expect "--all" "$all" "$("$here/changed.sh" --all | line)"

expect "the hub" "rust-check releases-check" "$(of crates/mphantd/src/lib.rs)"
expect "the command line" "rust-check" "$(of crates/mphant/src/main.rs)"
expect "how the desktop is worked" "rust-check linux-check mac-check" "$(of crates/mphant-desk/src/desk.rs)"
shared="rust-check releases-check android-check linux-check ios-check mac-check"
expect "the protocol" "$shared" "$(of crates/mphant-protocol/src/lib.rs)"
expect "the client core" "$shared" "$(of crates/mphant-client/src/lib.rs)"
expect "what all apps are built with" "rust-check android-check linux-check ios-check mac-check" "$(of crates/mphant-ffi/src/lib.rs)"
expect "one app" "android-check" "$(of android/app/build.gradle.kts)"
expect "how the Mac app is put together" "scripts-test mac-check" "$(of macos/build-app.sh)"
expect "two apps" "android-check mac-check" "$(of android/check.sh macos/Package.swift)"
expect "Swift that two apps share" "apple-test ios-check mac-check" "$(of apple/Package.swift)"
expect "an icon of one app" "icons-check android-check" "$(of android/app/src/main/res/drawable/ic_agent_omp.xml)"
expect "the page a test reads" "rust-check" "$(of docs/keys.md)"
expect "a page nothing reads" "" "$(of docs/tour.md README.md)"
expect "the listing on Google Play" "scripts-test" "$(of fastlane/metadata/android/ja-JP/title.txt)"
expect "the story of the demo" "scripts-test" "$(of scripts/pictures/story.py)"
expect "what the parts are run with" "$all" "$(of justfile)"
expect "a file it does not know" "$all" "$(of docs/tour.md something/new)"
expect "no file" "" "$(of "")"

# A repository of its own, with this script in it: CI was green on the first commit.
mkdir -p "$tmp/repo/scripts" "$tmp/bin"
cp "$here/changed.sh" "$tmp/repo/scripts/"
cd "$tmp/repo"
git init -q -b main .
commit() { # <file>
    mkdir -p "$(dirname "$1")"
    echo x >>"$1"
    git add -A
    git -c user.name=t -c user.email=t@t -c commit.gpgsign=false commit -qm "$1"
}
commit ios/a
first=$(git rev-parse HEAD)
commit android/a
commit docs/tour.md
since() { scripts/changed.sh "$1" | line; }
expect "since a commit" "android-check" "$(since "$first")"
echo x >>ios/a
expect "with what is not committed" "android-check ios-check" "$(since "$first")"
git checkout -q -- ios/a
mkdir apple
echo x >apple/new
expect "and with a new file" "android-check apple-test ios-check mac-check" "$(since "$first")"
rm -r apple
git mv ios/a macos
expect "a file that moved is gone from where it was" "$all" "$(since HEAD)"
git reset -q --hard
expect "a commit that is not there" "$all" "$(since 0000000000000000000000000000000000000000)"

# Stands in for gh: the green commits, the newest first.
printf '#!/bin/sh\ncat "%s/green"\n' "$tmp" >"$tmp/bin/gh"
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH" GITHUB_REPOSITORY=a/b
printf '%s\n' 1111111111111111111111111111111111111111 "$first" >"$tmp/green"
expect "what a red run or one that ended early had is there for the next" "android-check" "$(since --green)"
: >"$tmp/green"
expect "no green run" "$all" "$(since --green)"

exit "$fail"
