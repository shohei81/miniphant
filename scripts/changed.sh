#!/usr/bin/env bash
# Names the parts of `just check` that a change can break, one on each line, in
# the order `check` has them:
#
#   scripts/changed.sh <commit>   what differs from that commit, changes that are not
#                                 committed and new files included
#   scripts/changed.sh --green    what is new since the last commit on main that CI was
#                                 green on (needs gh, and GITHUB_REPOSITORY)
#   scripts/changed.sh --files    the files named on standard input
#   scripts/changed.sh --all      all parts
#
# A file that no line below knows can break everything, and so can a commit that is
# not there.
set -euo pipefail

cd "$(dirname "$0")/.."
all="rust-check releases-check scripts-test icons-check android-check linux-check apple-test ios-check mac-check"

parts() { # <file>
    case $1 in
    # Written by design/icons/build.py, which icons-check holds against them.
    macos/Resources/icons/*) echo icons-check mac-check ;;
    ios/Miniphant/Assets.xcassets/Icons/*) echo icons-check ios-check ;;
    android/app/src/main/res/drawable/ic_*) echo icons-check android-check ;;
    linux/data/icons/*) echo icons-check linux-check ;;
    docs/images/agents/*) echo icons-check rust-check ;;
    design/icons/*) echo icons-check rust-check ;;

    # The hub and the command line, which no app is built with.
    crates/mphantd/*) echo rust-check releases-check ;;
    crates/mphant/*) echo rust-check ;;
    # The phones' core has it, too; rust-check builds that.
    crates/mphant-desk/*) echo rust-check linux-check mac-check ;;
    # scripts/demo-story.test.sh compares them with the pictures' story.
    crates/mphant-client/src/demo/*.json) echo rust-check releases-check scripts-test android-check linux-check ios-check mac-check ;;
    # What a hub and an app of another version have to get on with.
    crates/mphant-protocol/* | crates/mphant-client/* | crates/mphant-term/*)
        echo rust-check releases-check android-check linux-check ios-check mac-check
        ;;
    crates/*) echo rust-check android-check linux-check ios-check mac-check ;;

    apple/*) echo apple-test ios-check mac-check ;;
    # scripts/build-app.test.sh runs it.
    macos/build-app.sh) echo scripts-test mac-check ;;
    macos/*) echo mac-check ;;
    ios/*) echo ios-check ;;
    android/*) echo android-check ;;
    # scripts/linux-container.test.sh is about a script in there.
    linux/*) echo linux-check scripts-test ;;
    # scripts/store-listing.test.sh reads the texts and pictures for Google Play.
    packaging/* | fastlane/*) echo scripts-test ;;

    # scripts/demo-story.test.sh holds the demo against the story of the pictures.
    scripts/pictures/demo.py | scripts/pictures/story.py | scripts/pictures/ja.py) echo scripts-test ;;
    # Run by hand: `just pictures`.
    scripts/pictures/*) ;;
    # Tests of the workspace read the page of the keys, and the pictures.
    docs/keys.md | docs/images/* | design/* | site/*) echo rust-check ;;
    *.md | LICENSE | .gitignore) ;;
    *) echo "$all" ;;
    esac
}

files() {
    git diff --name-only --no-renames "$1" --
    git ls-files --others --exclude-standard
}

green() { # the last green commit before this one, or nothing
    local sha
    gh api "repos/$GITHUB_REPOSITORY/actions/workflows/ci.yml/runs?branch=main&status=success&per_page=50" \
        --jq '.workflow_runs[].head_sha' |
        while read -r sha; do
            if git merge-base --is-ancestor "$sha" HEAD 2>/dev/null; then
                echo "$sha"
                break
            fi
        done
}

from=${1:?usage: scripts/changed.sh <commit> | --green | --files | --all}
[[ $from != --green ]] || from=$(green || true)
if [[ $from == --files ]]; then
    list=$(cat)
elif [[ -n $from && $from != --all ]] && git cat-file -e "$from^{commit}" 2>/dev/null; then
    list=$(files "$from")
else
    tr ' ' '\n' <<<"$all"
    exit
fi

touched=" $(while read -r file; do
    [[ -z $file ]] || parts "$file"
done <<<"$list" | tr '\n' ' ') "
for part in $all; do
    [[ $touched != *" $part "* ]] || echo "$part"
done
