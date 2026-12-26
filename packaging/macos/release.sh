#!/bin/sh
# Builds the Mac app and puts it into a disk image: Miniphant-<version>.dmg,
# a window with the app, an arrow and a link to /Applications to drag it to
# (the layout is in dmg/, made by dmg/layout.py). Beside it goes
# miniphant-hub-<version>-macos-arm64.tar.gz, the app's own signed copies of
# the hub and the command line, for a Mac without the app.
#
# Signed with the certificate MPH_SIGN_IDENTITY names, and with a Developer
# ID notarized, stapled and assessed by Gatekeeper when notary credentials
# are given; without one ad-hoc signed. What is not notarized macOS runs
# only after the user allows it (docs/packaging.md says what that means,
# docs/releasing.md how to sign).
#
# Environment, all optional:
#   MPH_SIGN_IDENTITY    "Developer ID Application: Name (TEAMID)", or the
#                        name of a certificate of our own, in the login
#                        keychain or the one in MPH_KEYCHAIN.
#   MPH_KEYCHAIN         a keychain holding the identity and the notary
#                        profile, e.g. one a CI job created for them.
#   MPH_NOTARY_PROFILE   a profile stored with `xcrun notarytool
#                        store-credentials`. Or, instead of a profile:
#   MPH_NOTARY_APPLE_ID, MPH_NOTARY_TEAM_ID, MPH_NOTARY_PASSWORD
#                        the Apple ID, its team and an app-specific password.
#                        Notarizing needs MPH_SIGN_IDENTITY.
#   MPH_VERSION          the version, e.g. the release tag; default Cargo.toml's.
#   MPH_OUT              the directory the files are written to; default
#                        packaging/macos/out.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out=${MPH_OUT:-$here/out}
identity=${MPH_SIGN_IDENTITY:-}
profile=${MPH_NOTARY_PROFILE:-}
version=${MPH_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)}
version=${version#v}

notary=
if [ -n "$profile" ]; then
    notary=profile
elif [ -n "${MPH_NOTARY_APPLE_ID:-}" ]; then
    : "${MPH_NOTARY_TEAM_ID:?release.sh: MPH_NOTARY_APPLE_ID needs MPH_NOTARY_TEAM_ID}"
    : "${MPH_NOTARY_PASSWORD:?release.sh: MPH_NOTARY_APPLE_ID needs MPH_NOTARY_PASSWORD}"
    notary=apple-id
fi

if [ -n "$notary" ] && [ -z "$identity" ]; then
    echo "release.sh: notarizing needs MPH_SIGN_IDENTITY; an ad-hoc signature cannot be notarized." >&2
    exit 1
fi

# A keychain named for codesign and notarytool to search, besides the default ones.
keychain_flags() {
    if [ -n "${MPH_KEYCHAIN:-}" ]; then
        printf '%s\n' --keychain "$MPH_KEYCHAIN"
    fi
}

if [ -n "$identity" ]; then
    # Before a build of several minutes, not after it. One of our own is
    # listed too, though macOS does not call it valid.
    # shellcheck disable=SC2046
    if ! security find-identity -p codesigning $(keychain_flags | tail -n 1) | grep -qF "\"$identity\""; then
        echo "release.sh: no code signing identity \"$identity\" in the keychain${MPH_KEYCHAIN:+ $MPH_KEYCHAIN}." >&2
        exit 1
    fi
    case $notary in
    "") summary="signed with $identity but not notarized: macOS asks the user to allow the app before it first opens." ;;
    *) summary="signed with $identity, notarized and stapled." ;;
    esac
else
    summary="ad-hoc signed and not notarized: macOS asks the user to allow the app before it first opens. Set MPH_SIGN_IDENTITY and MPH_NOTARY_PROFILE for a Developer ID build (docs/releasing.md)."
fi
echo "release.sh: Miniphant $version will be $summary" >&2

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/Miniphant.app
dmg=$out/Miniphant-$version.dmg

# Submits a zip or disk image and waits for Apple's verdict. notarytool's
# exit status does not say whether the submission was accepted, its output
# does; on anything else the log says why.
notarize() {
    name=$(basename "$1")
    echo "Notarizing $name..."
    if [ "$notary" = profile ]; then
        # shellcheck disable=SC2046
        set -- "$1" --keychain-profile "$profile" $(keychain_flags)
    else
        set -- "$1" --apple-id "$MPH_NOTARY_APPLE_ID" --team-id "$MPH_NOTARY_TEAM_ID" \
            --password "$MPH_NOTARY_PASSWORD"
    fi
    result=$(xcrun notarytool submit "$@" --wait 2>&1) || true
    echo "$result"
    if ! echo "$result" | grep -q '^ *status: Accepted'; then
        id=$(echo "$result" | sed -n 's/^ *id: //p' | head -n 1)
        if [ -n "$id" ]; then
            shift
            xcrun notarytool log "$id" "$@" >&2 || true
        fi
        echo "release.sh: notarization of $name failed." >&2
        exit 1
    fi
}

# Everything inside the app is signed by build-app.sh, inside out, with the
# hardened runtime and a secure timestamp when the identity is a real one.
MPH_SIGN_IDENTITY=${identity:--} MPH_VERSION=$version MPH_APP=$app "$repo/macos/build-app.sh"

if [ -n "$notary" ]; then
    # The app is notarized on its own and stapled, so it opens without a
    # network connection once it is copied out of the image. Its ticket
    # covers the helpers inside it, and so the copies in the hub archive.
    ditto -c -k --keepParent "$app" "$work/Miniphant.zip"
    notarize "$work/Miniphant.zip"
    xcrun stapler staple "$app"
    spctl --assess --type execute --verbose "$app"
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
    if [ -n "$notary" ]; then
        notarize "$dmg"
        xcrun stapler staple "$dmg"
        xcrun stapler validate "$dmg"
        # What Gatekeeper decides for a downloaded copy.
        spctl --assess --type open --context context:primary-signature --verbose "$dmg"
    fi
fi

"$repo/packaging/pack-hub.sh" "$version" macos-arm64 "$app/Contents/Helpers" "$out"

echo "Built $dmg"
echo "release.sh: $summary" >&2
