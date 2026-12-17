#!/bin/sh
# Builds macos/build/Miniphant.app with the Command Line Tools alone:
# the Rust client core, its Swift bindings, the hub and the command line that
# the app carries, libghostty, then the Swift package.
#
# Environment, all optional:
#   MPH_SIGN_IDENTITY  what to sign with. Default `-`: an ad-hoc signature,
#                      which is valid on this Mac and unknown to Gatekeeper.
#                      A "Developer ID Application: ..." identity gives a
#                      bundle that can be notarized (packaging/macos/release.sh).
#   MPH_KEYCHAIN       a keychain to find that identity in, besides the
#                      user's own, e.g. one a CI job made for it.
#   MPH_BUNDLE_ID      the bundle identifier. Default dev.miniphant.app. A copy
#                      with another identifier has its own settings, Keychain
#                      items, launch agent and hub files, so it can run beside
#                      the installed app.
#   MPH_APP            where the bundle is written. Default build/Miniphant.app.
#   MPH_VERSION        the app's version, e.g. from a release tag (v1.2.3).
#                      Default: the version in Cargo.toml.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
# Before cargo runs in a subshell whose directory is the repository. A
# relative CARGO_TARGET_DIR is the directory this script was started from.
# shellcheck source=../scripts/cargo-target.sh
# shellcheck disable=SC1091
. "$repo/scripts/cargo-target.sh"
# shellcheck disable=SC2154 # cargo_target is set by the sourced file
target_dir=$cargo_target
generated=$here/Generated
vendor=$here/vendor
identity=${MPH_SIGN_IDENTITY:--}
bundle_id=${MPH_BUNDLE_ID:-dev.miniphant.app}
app=${MPH_APP:-$here/build/Miniphant.app}

# libghostty comes prebuilt from Calyx (MIT), which keeps the arm64 static
# archive of Ghostty 1.4.0 in git-lfs. Building it here would need Zig and the
# Metal compiler from full Xcode. Both downloads are pinned.
calyx_commit=4d90f5fca0039cbdf155218a42d9d13b1f3f4862
ghostty_archive_sha256=39ec85ec13fbfc76a6568719b12f9c3755b7d8a33ccd094a0accc3cf6c28ac22
ghostty_archive=GhosttyKit.xcframework/macos-arm64/libghostty-internal.a

if [ "$(uname -m)" != arm64 ]; then
    echo "Miniphant for macOS builds on Apple silicon only (libghostty is arm64)." >&2
    exit 1
fi

sha256() {
    shasum -a 256 "$1" | cut -d' ' -f1
}

fetch_ghostty() {
    if [ -f "$vendor/$ghostty_archive" ] && [ -f "$vendor/.calyx-commit" ] &&
        [ "$(cat "$vendor/.calyx-commit")" = "$calyx_commit" ] &&
        [ "$(sha256 "$vendor/$ghostty_archive")" = "$ghostty_archive_sha256" ]; then
        return
    fi
    echo "Fetching libghostty (about 150 MB)..."
    rm -rf "$vendor"
    mkdir -p "$vendor"
    curl -fsSL "https://codeload.github.com/yuuichieguchi/Calyx/tar.gz/$calyx_commit" |
        tar -xz -C "$vendor" --strip-components 1 \
            "Calyx-$calyx_commit/GhosttyKit.xcframework/Info.plist" \
            "Calyx-$calyx_commit/GhosttyKit.xcframework/macos-arm64/Headers" \
            "Calyx-$calyx_commit/Resources/ghostty/terminfo" \
            "Calyx-$calyx_commit/Resources/ghostty/themes"
    curl -fsSL -o "$vendor/$ghostty_archive" \
        "https://media.githubusercontent.com/media/yuuichieguchi/Calyx/$calyx_commit/$ghostty_archive"
    if [ "$(sha256 "$vendor/$ghostty_archive")" != "$ghostty_archive_sha256" ]; then
        echo "libghostty does not match its pinned checksum." >&2
        exit 1
    fi
    echo "$calyx_commit" >"$vendor/.calyx-commit"
}

build_rust() {
    # Matches the package's deployment target, so the C objects inside the
    # Rust archive are not stamped with the build machine's OS version, and
    # the hub runs on every macOS the app does.
    (cd "$repo" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release --locked \
        -p mphant-ffi -p mphantd -p mphant)
    rm -rf "$generated"
    mkdir -p "$generated/MphantFFI" "$generated/mphant_ffiFFI" "$generated/lib" "$generated/bindgen"
    (cd "$repo" && cargo run --release --locked --quiet -p mphant-ffi --bin uniffi-bindgen -- generate \
        --library "$target_dir/release/libmphant_ffi.dylib" \
        --language swift --out-dir "$generated/bindgen")
    mv "$generated/bindgen/mphant_ffi.swift" "$generated/MphantFFI/"
    mv "$generated/bindgen/mphant_ffiFFI.h" "$generated/mphant_ffiFFI/"
    # SwiftPM looks for this exact file name in a system library target.
    mv "$generated/bindgen/mphant_ffiFFI.modulemap" "$generated/mphant_ffiFFI/module.modulemap"
    rmdir "$generated/bindgen"
    cp "$target_dir/release/libmphant_ffi.a" "$generated/lib/"
}

# Signs one piece of code. The hardened runtime is on for every signature, so
# what is tried here is what a notarized build runs as. A timestamp exists
# only for a real identity; Apple's service refuses ad-hoc signatures.
sign() {
    if [ "$identity" = - ]; then
        codesign --force --sign - --options runtime --timestamp=none "$@"
    elif [ -n "${MPH_KEYCHAIN:-}" ]; then
        codesign --force --sign "$identity" --options runtime --timestamp \
            --keychain "$MPH_KEYCHAIN" "$@"
    else
        codesign --force --sign "$identity" --options runtime --timestamp "$@"
    fi
}

assemble_app() {
    version=${MPH_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)}
    version=${version#v}
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Resources/ghostty"
    cp "$here/.build/release/Miniphant" "$app/Contents/MacOS/"
    # The hub and the command line. The hub starts `mph` from its own
    # directory for a bot, so the two stay side by side.
    cp "$target_dir/release/mphd" "$target_dir/release/mph" "$app/Contents/Helpers/"
    cp "$here/Resources/Info.plist" "$app/Contents/"
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" \
        -c "Set :CFBundleVersion ${version%%-*}" \
        -c "Set :CFBundleIdentifier $bundle_id" "$app/Contents/Info.plist"
    cp "$here/Resources/THIRD_PARTY_NOTICES.txt" "$app/Contents/Resources/"
    cp "$here/Resources/Miniphant.icns" "$app/Contents/Resources/"
    # libghostty derives TERMINFO from the parent of its resources directory.
    cp -R "$vendor/Resources/ghostty/terminfo" "$app/Contents/Resources/"
    cp -R "$vendor/Resources/ghostty/themes" "$app/Contents/Resources/ghostty/"
    # Inside out: a bundle's signature seals the signatures of the code in
    # it. The helpers keep fixed identifiers of their own, so the Keychain
    # knows the hub as the same program whichever copy of the app carries it.
    # They need no entitlement; the app's one is the microphone, for calls.
    sign --identifier dev.miniphant.mphd "$app/Contents/Helpers/mphd"
    sign --identifier dev.miniphant.mph "$app/Contents/Helpers/mph"
    sign --identifier "$bundle_id" \
        --entitlements "$here/Resources/Miniphant.entitlements" "$app"
    codesign --verify --strict --deep "$app"
}

fetch_ghostty
build_rust
(cd "$here" && swift build -c release)
assemble_app
echo "Built $app"
