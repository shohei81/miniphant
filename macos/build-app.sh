#!/bin/sh
# Builds macos/build/Miniphant Dev.app with the Command Line Tools alone:
# the Rust client core, its Swift bindings, the hub and the command line that
# the app carries, libghostty, then the Swift package.
#
# A build by hand is an app of its own beside the installed one, with settings,
# logins, a launch agent and hub files of its own. The name and the identifier
# of the released app are for packaging/macos/release.sh alone: macOS may open
# any app that has them in place of the installed one.
#
# Environment, all optional:
#   MPH_SIGN_IDENTITY  what to sign with. Default `-`: an ad-hoc signature,
#                      which is valid on this Mac and unknown to Gatekeeper.
#                      A "Developer ID Application: ..." identity gives a
#                      bundle that can be notarized (packaging/macos/release.sh).
#   MPH_KEYCHAIN       a keychain to find that identity in, besides the
#                      user's own, e.g. one a CI job made for it.
#   MPH_NAME           the app's name. Default "Miniphant Dev".
#   MPH_BUNDLE_ID      the bundle identifier. Default dev.miniphant.dev. Only
#                      the released app, dev.miniphant.Miniphant, opens mphant:// links.
#   MPH_APP            where the bundle is written. Default build/<name>.app.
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
identity=${MPH_SIGN_IDENTITY:--}
name=${MPH_NAME:-Miniphant Dev}
bundle_id=${MPH_BUNDLE_ID:-dev.miniphant.dev}
app=${MPH_APP:-$here/build/$name.app}

# shellcheck source=core.sh
# shellcheck disable=SC1091
. "$here/core.sh" # sets $vendor

build_rust() (
    # Matches the package's deployment target, so the C objects inside the
    # Rust archive are not stamped with the build machine's OS version, and
    # the hub runs on every macOS the app does.
    export MACOSX_DEPLOYMENT_TARGET=14.0
    cd "$repo"
    cargo build --release --locked -p mphantd -p mphant
    # By itself and with only the desktop half, which the hub's build would
    # otherwise join with the phones'.
    generate_core --release
)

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
    # The hub and the command line. The hub has its agents' hooks run `mph`
    # from its own directory, and the app shows terminals with it.
    cp "$target_dir/release/mphd" "$target_dir/release/mph" "$app/Contents/Helpers/"
    cp "$here/Resources/Info.plist" "$app/Contents/"
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" \
        -c "Set :CFBundleVersion ${version%%-*}" \
        -c "Set :CFBundleName $name" \
        -c "Set :CFBundleIdentifier $bundle_id" "$app/Contents/Info.plist"
    [ "$bundle_id" = dev.miniphant.Miniphant ] ||
        /usr/libexec/PlistBuddy -c "Delete :CFBundleURLTypes" "$app/Contents/Info.plist"
    # What is no crate, then the crates in the app and its helpers. For most of
    # these it is the Apache License, which they expect in LICENSE beside them.
    cp "$repo/LICENSE" "$app/Contents/Resources/"
    cp "$here/Resources/THIRD_PARTY_NOTICES.txt" "$app/Contents/Resources/"
    {
        printf '\n%072d\n\n' 0 | tr 0 =
        "$repo/packaging/notices.py" mac
    } >>"$app/Contents/Resources/THIRD_PARTY_NOTICES.txt"
    cp "$here/Resources/Miniphant.icns" "$app/Contents/Resources/"
    cp -R "$here/Resources/icons" "$app/Contents/Resources/"
    cp -R "$here/Resources/en.lproj" "$here/Resources/ja.lproj" "$app/Contents/Resources/"
    # libghostty derives TERMINFO from the parent of its resources directory.
    # shellcheck disable=SC2154 # vendor is set by the sourced file
    cp -R "$vendor/Resources/ghostty/terminfo" "$app/Contents/Resources/"
    cp -R "$vendor/Resources/ghostty/themes" "$app/Contents/Resources/ghostty/"
    # Inside out: a bundle's signature seals the signatures of the code in
    # it. The helpers keep fixed identifiers of their own, so macOS knows
    # the hub as the same program whichever copy of the app carries it.
    # Nothing here needs an entitlement.
    sign --identifier dev.miniphant.mphd "$app/Contents/Helpers/mphd"
    sign --identifier dev.miniphant.mph "$app/Contents/Helpers/mph"
    sign --identifier "$bundle_id" "$app"
    codesign --verify --strict --deep "$app"
}

fetch_ghostty
build_rust
(cd "$here" && swift build -c release)
assemble_app
echo "Built $app"
