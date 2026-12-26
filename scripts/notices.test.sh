#!/usr/bin/env bash
# Tests packaging/pack-hub.sh and packaging/notices.py: what is in a hub
# archive, and that the notices are those of the crates in what we ship.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() {
    echo "FAILED $*" >&2
    exit 1
}

mkdir "$tmp/bin"
printf 'hub' >"$tmp/bin/mphd"
printf 'command line' >"$tmp/bin/mph"

for platform in macos-arm64 linux-x86_64; do
    name=miniphant-hub-1.2.3-$platform
    "$repo/packaging/pack-hub.sh" v1.2.3 "$platform" "$tmp/bin" "$tmp/out" >/dev/null
    entries=$(tar -tzf "$tmp/out/$name.tar.gz" | sed 's|/$||' | LC_ALL=C sort | tr '\n' ' ')
    [[ $entries == "$name $name/LICENSE $name/README.md $name/THIRD_PARTY_NOTICES.txt $name/mph $name/mphd " ]] ||
        fail "$platform holds $entries"
    tar -xzf "$tmp/out/$name.tar.gz" -C "$tmp"
    notices=$tmp/$name/THIRD_PARTY_NOTICES.txt
    # A crate under the Apache License, one under another, and a part of a
    # crate that has terms of its own.
    for expected in '^alacritty_terminal [0-9]' '^subtle [0-9]' '^Copyright (c) 1998-2011 The OpenSSL Project'; do
        grep -q "$expected" "$notices" || fail "$platform: no line $expected in the notices"
    done
    # Only in the phone apps.
    ! grep -q '^russh ' "$notices" || fail "$platform: the notices name russh, which is not in the hub"
    echo "ok the archive for $platform"
done

# The apps have crates the hub has not, and the Mac app has the hub in it.
"$repo/packaging/notices.py" mac >"$tmp/mac"
"$repo/packaging/notices.py" linux x86_64 >"$tmp/linux"
for expected in '^uniffi [0-9]' '^tiny-skia [0-9]' '^ratex-font [0-9]' '^rusqlite [0-9]'; do
    grep -q "$expected" "$tmp/mac" || fail "mac: no line $expected in the notices"
done
for expected in '^gtk4 [0-9]' '^tiny-skia [0-9]' '^rustls [0-9]'; do
    grep -q "$expected" "$tmp/linux" || fail "linux: no line $expected in the notices"
done
! grep -q '^russh ' "$tmp/mac" "$tmp/linux" || fail "a desktop app's notices name russh"
echo "ok the notices of the apps"

if "$repo/packaging/pack-hub.sh" 1.2.3 plan9-mips "$tmp/bin" "$tmp/none" >/dev/null 2>&1; then
    fail "packed for a platform without notices"
fi
[[ -z $(ls "$tmp/none") ]] || fail "left an archive without notices"
echo "ok no archive without notices"
