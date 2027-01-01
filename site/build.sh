#!/bin/sh
# Assembles the landing page and the privacy policy, both in English and
# Japanese, into one directory: `site/build.sh <out>`.
# Needs qrencode, jq and GitHub. The result is what the gh-pages branch holds, with the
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
# What AltStore and SideStore read: each release that has the app, the latest
# first, which they offer as an update.
curl -fsSL "https://api.github.com/repos/shohei81/miniphant/releases?per_page=100" |
    jq --slurpfile source "$here/altstore.json" '
        [.[] | select(.draft | not) as $release | .assets[] | select(.name | endswith(".ipa")) | {
            version: $release.tag_name | ltrimstr("v"),
            buildVersion: "1",
            date: $release.published_at,
            localizedDescription: "github.com/shohei81/miniphant/releases/tag/\($release.tag_name)",
            downloadURL: .browser_download_url,
            size,
            sha256: ((.digest // "") | ltrimstr("sha256:")),
            minOSVersion: "17.0"
        } | if .sha256 == "" then del(.sha256) else . end] as $versions
        | $source[0] | .apps[0].versions = $versions' >"$out/altstore.json"
jq -e '.apps[0].versions != []' "$out/altstore.json" >/dev/null || {
    echo "build.sh: no release has the iPhone and iPad app yet: there is nothing for AltStore." >&2
    rm "$out/altstore.json"
}
: >"$out/.nojekyll"
