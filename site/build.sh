#!/bin/sh
# Assembles the landing page and the privacy policy, both in English and
# Japanese, into one directory: `site/build.sh <out>`.
# Needs qrencode. The result is what the gh-pages branch holds, with the
# installer beside the page.
set -eu

out=${1:?usage: site/build.sh <output directory>}
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")

mkdir -p "$out/ja"
cp "$here"/*.html "$here/style.css" "$out/"
# Why the Android app has a foreground service, seen on a screen. The declaration
# in Google's Play Console links to it.
cp "$here/connected-device.mp4" "$out/"
cp "$here/ja/index.html" "$out/ja/"
cp "$root/design/icon/rounded.png" "$out/icon.png"
cp "$root"/docs/images/*.webp "$out/"
# The installer, at https://shohei81.github.io/miniphant/install.sh.
cp "$root/packaging/install.sh" "$out/install.sh"
# A QR code for the APK, from its address on the page.
apk=$(sed -n 's/.*href="\(https:[^"]*\.apk\)".*/\1/p' "$here/index.html" | head -n 1)
qrencode -t SVG -m 2 --svg-path -o "$out/apk-qr.svg" "$apk"
: >"$out/.nojekyll"
