#!/usr/bin/env bash
# Checks what macos/build-app.sh calls the app: a build by hand is an app of its
# own, and packaging/macos/release.sh makes the one that is installed. With
# stand-ins for the compilers, the signing and the disk image. macOS only.
set -euo pipefail

if [[ $(uname -s) != Darwin ]]; then
    echo "skip: the Mac app is put together on a Mac"
    exit
fi

repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mac=$tmp/repo/macos
mkdir -p "$tmp/bin" "$tmp/repo/scripts" "$tmp/repo/packaging/macos" "$tmp/repo/target/release" \
    "$mac/.build/release" "$mac/Resources/icons" "$mac/vendor/Resources/ghostty/terminfo" \
    "$mac/vendor/Resources/ghostty/themes"
cp "$repo/macos/build-app.sh" "$mac/"
cp "$repo/scripts/cargo-target.sh" "$tmp/repo/scripts/"
cp -R "$repo/packaging/macos/release.sh" "$repo/packaging/macos/dmg" "$tmp/repo/packaging/macos/"
cp -R "$repo/macos/Resources/Info.plist" "$repo/macos/Resources/en.lproj" "$repo/macos/Resources/ja.lproj" \
    "$mac/Resources/"
touch "$tmp/repo/LICENSE" "$mac/Resources/THIRD_PARTY_NOTICES.txt" "$mac/Resources/Miniphant.icns" \
    "$mac/.build/release/Miniphant" "$tmp/repo/target/release/mphd" "$tmp/repo/target/release/mph"
printf 'version = "1.2.3"\n' >"$tmp/repo/Cargo.toml"
# shellcheck disable=SC2016 # expanded where it is sourced
printf 'vendor=$here/vendor\nfetch_ghostty() { :; }\ngenerate_core() { :; }\n' >"$mac/core.sh"
for stub in bin/cargo bin/swift repo/packaging/notices.py repo/packaging/pack-hub.sh; do
    printf '#!/bin/sh\n' >"$tmp/$stub"
done
# The identifier the app is signed with, which it is given last.
cat >"$tmp/bin/codesign" <<'EOS'
#!/bin/sh
while [ $# -gt 1 ]; do
    [ "$1" != --identifier ] || echo "$2" >"$SIGNED"
    shift
done
EOS
# Keeps the app that would go into the image.
cat >"$tmp/bin/hdiutil" <<'EOS'
#!/bin/sh
while [ $# -gt 1 ]; do
    [ "$1" != -srcfolder ] || cp -R "$2" "$IMAGE"
    shift
done
EOS
chmod +x "$tmp"/bin/* "$tmp"/repo/packaging/*.* "$mac/build-app.sh"

fail=0
run() { # <script>, with nothing of the caller's own
    env -u CARGO_TARGET_DIR -u MPH_NAME -u MPH_BUNDLE_ID -u MPH_APP -u MPH_VERSION -u MPH_SIGN_IDENTITY \
        -u MPH_KEYCHAIN -u MPH_NOTARY_PROFILE -u MPH_NOTARY_APPLE_ID PATH="$tmp/bin:$PATH" \
        SIGNED="$tmp/signed" IMAGE="$tmp/image" MPH_OUT="$tmp/out" "$1" >"$tmp/log" 2>&1 || {
        cat "$tmp/log" >&2
        fail=1
    }
}
says() { # <app>: its name, identifier, version, signature and the links it opens
    local plist="$1/Contents/Info.plist" key
    for key in CFBundleName CFBundleIdentifier CFBundleShortVersionString; do
        /usr/libexec/PlistBuddy -c "Print :$key" "$plist" 2>&1
    done | paste -sd, -
    cat "$tmp/signed"
    /usr/libexec/PlistBuddy -c "Print :CFBundleURLTypes:0:CFBundleURLSchemes:0" "$plist" 2>/dev/null || echo none
}
expect() { # <what> <expected> <seen>
    if [[ $3 == "$2" ]]; then
        echo "ok $1"
    else
        echo "FAIL $1: expected '$2', seen '$3'" >&2
        fail=1
    fi
}

run "$mac/build-app.sh"
expect "a build by hand" $'Miniphant Dev,dev.miniphant.dev,1.2.3\ndev.miniphant.dev\nnone' \
    "$(says "$mac/build/Miniphant Dev.app")"
run "$tmp/repo/packaging/macos/release.sh"
expect "a release" $'Miniphant,dev.miniphant.Miniphant,1.2.3\ndev.miniphant.Miniphant\nmphant' \
    "$(says "$tmp/image/Miniphant.app")"

exit "$fail"
