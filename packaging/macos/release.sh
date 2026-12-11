#!/bin/sh
# Builds the Mac app and puts it into a disk image: Miniphant-<version>.dmg,
# a window with the app, an arrow and a link to /Applications to drag it to
# (the layout is in dmg/, made by dmg/layout.py).
#
# Signed with a Developer ID when MPH_SIGN_IDENTITY names one, then
# notarized and stapled when MPH_NOTARY_PROFILE names a notarytool keychain
# profile; otherwise ad-hoc signed, which macOS runs only after the user
# allows it (docs/packaging.md says what that means).
#
# Environment, all optional:
#   MPH_SIGN_IDENTITY   "Developer ID Application: Name (TEAMID)", in the
#                       login keychain or the one in MPH_KEYCHAIN.
#   MPH_KEYCHAIN        a keychain holding the identity and the notary
#                       profile, e.g. one a CI job created for them.
#   MPH_NOTARY_PROFILE  a profile stored with `xcrun notarytool
#                       store-credentials`; needs MPH_SIGN_IDENTITY.
#   MPH_VERSION         the version, e.g. the release tag; default Cargo.toml's.
#   MPH_OUT             the directory the image is written to; default
#                       packaging/macos/out.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out=${MPH_OUT:-$here/out}
identity=${MPH_SIGN_IDENTITY:-}
profile=${MPH_NOTARY_PROFILE:-}
version=${MPH_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)}
version=${version#v}

if [ -n "$profile" ] && [ -z "$identity" ]; then
    echo "release.sh: notarizing needs MPH_SIGN_IDENTITY; an ad-hoc signature cannot be notarized." >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/Miniphant.app
dmg=$out/Miniphant-$version.dmg

# A keychain named for codesign to search, besides the default ones.
keychain_flags() {
    if [ -n "${MPH_KEYCHAIN:-}" ]; then
        printf '%s\n' --keychain "$MPH_KEYCHAIN"
    fi
}

notarize() {
    echo "Notarizing $(basename "$1")..."
    # shellcheck disable=SC2046
    xcrun notarytool submit "$1" --keychain-profile "$profile" $(keychain_flags) --wait
}

# Everything inside the app is signed by build-app.sh, inside out, with the
# hardened runtime and a secure timestamp when the identity is a real one.
MPH_SIGN_IDENTITY=${identity:--} MPH_VERSION=$version MPH_APP=$app "$repo/macos/build-app.sh"

if [ -n "$profile" ]; then
    # The app is notarized on its own and stapled, so it opens without a
    # network connection once it is copied out of the image.
    ditto -c -k --keepParent "$app" "$work/Miniphant.zip"
    notarize "$work/Miniphant.zip"
    xcrun stapler staple "$app"
fi

mkdir -p "$out" "$work/image"
cp -R "$app" "$work/image/"
ln -s /Applications "$work/image/Applications"
cp "$here/dmg/DS_Store" "$work/image/.DS_Store"
cp "$here/dmg/background.tiff" "$work/image/.background.tiff"
rm -f "$dmg"
hdiutil create -quiet -volname Miniphant -srcfolder "$work/image" -fs HFS+ \
    -format UDZO -ov "$dmg"

if [ -n "$identity" ]; then
    # shellcheck disable=SC2046
    codesign --force --sign "$identity" --timestamp $(keychain_flags) "$dmg"
    if [ -n "$profile" ]; then
        notarize "$dmg"
        xcrun stapler staple "$dmg"
        # What Gatekeeper decides for a downloaded copy.
        spctl --assess --type open --context context:primary-signature --verbose "$dmg"
    fi
else
    echo "Ad-hoc signed: macOS asks the user to allow the app before it first opens." >&2
fi

echo "Built $dmg"
