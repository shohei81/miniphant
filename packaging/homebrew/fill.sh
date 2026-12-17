#!/bin/sh
# Fills in the Homebrew formula and cask for a release:
#
#   packaging/homebrew/fill.sh <version> <release directory>
#
# The directory holds the release's files. From miniphant-<version>.tar.gz
# (the source) it writes miniphant.rb, the formula with that file's address
# and checksum; from Miniphant-<version>.dmg it writes miniphant-app.rb, the
# cask with the version and the image's checksum. Without the image the cask
# is left out, and the script says so.
set -eu

[ $# -eq 2 ] || {
    echo "usage: packaging/homebrew/fill.sh <version> <release directory>" >&2
    exit 2
}
here=$(cd "$(dirname "$0")" && pwd)
version=${1#v}
dir=$2

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

src=$dir/miniphant-$version.tar.gz
[ -f "$src" ] || {
    echo "fill.sh: no $src" >&2
    exit 1
}
sha=$(sha256 "$src")
sed -e "s|/releases/download/v[^/]*/miniphant-[^/]*\.tar\.gz|/releases/download/v$version/miniphant-$version.tar.gz|" \
    -e "s|^  sha256 \"[0-9a-f]*\"|  sha256 \"$sha\"|" \
    "$here/miniphant.rb" >"$dir/miniphant.rb"
if ! { grep -q "download/v$version/miniphant-$version.tar.gz\"" "$dir/miniphant.rb" &&
    grep -q "sha256 \"$sha\"" "$dir/miniphant.rb"; }; then
    echo "fill.sh: the formula's url or sha256 line has changed shape; update this script." >&2
    exit 1
fi

dmg=$dir/Miniphant-$version.dmg
if [ ! -f "$dmg" ]; then
    echo "fill.sh: no $dmg, so no cask." >&2
    exit 0
fi
sha=$(sha256 "$dmg")
sed -e "s|^  version \".*\"|  version \"$version\"|" \
    -e "s|^  sha256 \".*\"|  sha256 \"$sha\"|" \
    "$here/miniphant-app.rb" >"$dir/miniphant-app.rb"
if ! { grep -q "^  version \"$version\"" "$dir/miniphant-app.rb" &&
    grep -q "sha256 \"$sha\"" "$dir/miniphant-app.rb"; }; then
    echo "fill.sh: the cask's version or sha256 line has changed shape; update this script." >&2
    exit 1
fi
