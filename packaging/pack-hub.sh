#!/bin/sh
# Packs the hub and the command line into a release archive:
#
#   packaging/pack-hub.sh <version> <os>-<arch> <directory with mphd and mph> <output directory>
#
# Leaves miniphant-hub-<version>-<os>-<arch>.tar.gz in the output directory:
# a directory of that name holding mphd, mph, LICENSE, README.md and, for the
# crates in the programs, THIRD_PARTY_NOTICES.txt; owned by root, without the
# `._` files macOS's tar adds for extended attributes. Needs cargo and python3.
set -eu

[ $# -eq 4 ] || {
    echo "usage: packaging/pack-hub.sh <version> <os>-<arch> <bin dir> <out dir>" >&2
    exit 2
}
repo=$(cd "$(dirname "$0")/.." && pwd)
version=${1#v}
name=miniphant-hub-$version-$2
bin=$3
mkdir -p "$4"
out=$(cd "$4" && pwd)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/$name"
cp "$bin/mphd" "$bin/mph" "$repo/LICENSE" "$repo/README.md" "$work/$name/"
"$repo/packaging/notices.py" hub "$2" >"$work/$name/THIRD_PARTY_NOTICES.txt"
if tar --version 2>/dev/null | grep -q bsdtar; then
    COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs --uid 0 --gid 0 \
        -czf "$out/$name.tar.gz" -C "$work" "$name"
else
    tar --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" -C "$work" "$name"
fi
echo "$out/$name.tar.gz"
