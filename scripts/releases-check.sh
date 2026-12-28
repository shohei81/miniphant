#!/usr/bin/env bash
# Runs what is in the tree with the versions people have: today's app on each
# released hub, and each released `mph` on today's hub, through what a person does
# and through updates of the machine (crates/mphantd/tests/releases.rs).
#
#   scripts/releases-check.sh             every release from 0.1.9 on
#   scripts/releases-check.sh 0.1.11 …    these
#
# The programs are those of the GitHub releases, checked against their SHA256SUMS.
# They stay in target/releases, so only their list and what is new are fetched.
# Where GitHub cannot be reached, it takes those that are there; not in CI.
set -euo pipefail

# The first whose hub speaks to other machines as today's does (docs/upgrading.md).
oldest=0.1.9
repository=https://github.com/shohei81/miniphant

repo=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/cargo-target.sh
. "$repo/scripts/cargo-target.sh"
releases=$cargo_target/releases

case "$(uname -s) $(uname -m)" in
"Darwin arm64") system=macos-arm64 ;;
"Linux x86_64") system=linux-x86_64 ;;
"Linux aarch64" | "Linux arm64") system=linux-arm64 ;;
*)
    echo "releases-check: skipping: no release has a hub for $(uname -s) on $(uname -m)"
    exit
    ;;
esac

# Beside them, so that each comes there whole or not at all.
mkdir -p "$releases"
tmp=$(mktemp -d "$releases/.new.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

published() { # <version>: false when there is only its tag
    local code
    code=$(curl -sSL --retry 3 -o "$tmp/SHA256SUMS" -w '%{http_code}' \
        "$repository/releases/download/v$1/SHA256SUMS") || exit 1
    case $code in
    200) ;;
    404) return 1 ;;
    *)
        echo "releases-check: GitHub answered $code for the SHA256SUMS of v$1" >&2
        exit 1
        ;;
    esac
}

fetch() { # <version>, after `published`
    local name=miniphant-hub-$1-$system
    local archive=$name.tar.gz
    echo "releases-check: fetching $archive"
    curl -fsSL --retry 3 -o "$tmp/$archive" "$repository/releases/download/v$1/$archive"
    if ! grep -qxF "$(sha256 "$tmp/$archive")  $archive" "$tmp/SHA256SUMS"; then
        echo "releases-check: $archive is not what SHA256SUMS of v$1 says" >&2
        exit 1
    fi
    tar xzf "$tmp/$archive" -C "$tmp" "$name/mphd" "$name/mph"
    mv "$tmp/$name" "$releases/$1"
    rm "$tmp/$archive"
}

versions=("$@")
if ((${#versions[@]} == 0)); then
    if tags=$(git ls-remote --tags --refs "$repository" 'v*'); then
        known=$(awk -F/v '{ print $2 }' <<<"$tags" | sort -V | sed -n "/^$oldest\$/,\$p")
    elif [[ -n ${CI:-} ]]; then
        echo "releases-check: GitHub cannot be reached" >&2
        exit 1
    else
        known=$(find "$releases" -mindepth 2 -maxdepth 2 -name mph | awk -F/ '{ print $(NF - 1) }' | sort -V)
        if [[ -z $known ]]; then
            echo "releases-check: skipping: GitHub cannot be reached, and no release is here yet"
            exit
        fi
        echo "releases-check: GitHub cannot be reached, so with those that are here"
    fi
    while read -r version; do
        versions+=("$version")
    done <<<"$known"
fi

folders=
for version in "${versions[@]}"; do
    # GitHub's cache of target keeps the folders, but nothing in them.
    if [[ ! -x $releases/$version/mphd || ! -x $releases/$version/mph ]]; then
        rm -rf "${releases:?}/$version"
        if ! published "$version"; then
            # Its tag is there before it is: it may be the one about to be made.
            if [[ $version == "${versions[${#versions[@]} - 1]}" && ${#versions[@]} -gt 1 ]]; then
                echo "releases-check: v$version is not published yet"
                continue
            fi
            echo "releases-check: v$version has no SHA256SUMS" >&2
            exit 1
        fi
        fetch "$version"
    fi
    folders+=${folders:+:}$releases/$version
done
[[ -n $folders ]] || {
    echo "releases-check: found no release from $oldest on" >&2
    exit 1
}

cd "$repo"
MPHANT_RELEASES=$folders cargo test --locked -p mphantd --test releases -- --ignored --nocapture
