#!/bin/sh
# Builds the iPhone and iPad app for devices and packs it, without a
# signature, as Miniphant-<version>.ipa. Apple lets nobody install an app that
# is not signed: whatever installs this one (AltStore, SideStore) signs it with
# the Apple account of whoever it is for. docs/packaging.md says more.
#
# Needs Xcode with the iOS SDK, XcodeGen and rustup.
#
# Environment, both optional:
#   MPH_VERSION  the version, e.g. the release tag; default Cargo.toml's.
#   MPH_OUT      the directory the file is written to; default
#                packaging/ios/out.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out=${MPH_OUT:-$here/out}
version=${MPH_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)}
version=${version#v}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out" "$work/Payload"
out=$(cd "$out" && pwd)

"$repo/ios/build-rust.sh" --device
cd "$repo/ios"
xcodegen generate --quiet
xcodebuild build -quiet -project Miniphant.xcodeproj -scheme Miniphant -configuration Release \
    -destination 'generic/platform=iOS' -derivedDataPath "$work/build" \
    CODE_SIGNING_ALLOWED=NO MARKETING_VERSION="$version"
ditto "$work/build/Build/Products/Release-iphoneos/Miniphant.app" "$work/Payload/Miniphant.app"
rm -f "$out/Miniphant-$version.ipa"
# Without what only a Mac reads: extended attributes and resource forks.
(cd "$work" && zip -qryX "$out/Miniphant-$version.ipa" Payload)
echo "Built $out/Miniphant-$version.ipa"
