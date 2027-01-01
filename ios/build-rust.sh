#!/bin/sh
# Builds the Rust client core (crates/mphant-ffi) for iOS devices and the
# simulator on Apple silicon, packs the two static libraries into
# ios/Generated/MphantFFI.xcframework, and regenerates the Swift bindings.
# Run before generating the Xcode project; everything it writes is
# git-ignored. Of the core's features the phone needs `mobile`: terminals the
# app draws itself, not the desktop's desk and pipes.
#
# Needs: rustup, and Xcode with the iOS SDK. The targets themselves install
# without Xcode, but crates/mphant-client's TLS (rustls on aws-lc-rs)
# compiles C, and cc-rs asks xcrun for the iphoneos and iphonesimulator SDKs
# to do that; with the Command Line Tools alone it stops there.
#
#   ios/build-rust.sh [--device]    with --device for devices alone
set -eu

targets="aarch64-apple-ios aarch64-apple-ios-sim"
sdks="iphoneos iphonesimulator"
case "${1:-}" in
"") ;;
--device) targets=aarch64-apple-ios sdks=iphoneos ;;
*)
    echo "usage: ios/build-rust.sh [--device]" >&2
    exit 2
    ;;
esac
# Keep in step with deploymentTarget in project.yml.
export IPHONEOS_DEPLOYMENT_TARGET=17.0

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
# Before cargo runs from the repository. A relative CARGO_TARGET_DIR is the
# directory this script was started from.
# shellcheck source=../scripts/cargo-target.sh
# shellcheck disable=SC1091
. "$repo/scripts/cargo-target.sh"
# shellcheck disable=SC2154 # cargo_target is set by the sourced file
target_dir=$cargo_target
generated=$here/Generated

for sdk in $sdks; do
    xcrun --sdk "$sdk" --show-sdk-path >/dev/null 2>&1 || {
        echo "build-rust.sh: the $sdk SDK is missing. Install Xcode, then run" >&2
        echo "  sudo xcode-select -s /Applications/Xcode.app/Contents/Developer" >&2
        exit 1
    }
done

# Homebrew keeps rustup out of PATH because it conflicts with its own Rust,
# which has no iOS targets.
if ! command -v rustup >/dev/null && command -v brew >/dev/null; then
    PATH="$(brew --prefix rustup)/bin:$PATH"
fi
command -v rustup >/dev/null || {
    echo "build-rust.sh: rustup not found" >&2
    exit 1
}
# shellcheck disable=SC2086
rustup target add $targets
# cargo and the rustc it starts must both be rustup's.
PATH="$(dirname "$(rustup which cargo)"):$PATH"
export PATH

cd "$repo"
# Only the static library, as Cargo optimises no library as a whole that other
# crates may use, and for size: the two almost halve it.
for target in $targets; do
    CARGO_PROFILE_RELEASE_OPT_LEVEL=s cargo rustc --locked --release \
        --package mphant-ffi --lib --crate-type staticlib \
        --no-default-features --features mobile --target "$target"
done

# uniffi-bindgen reads the interface from a library's symbol table; a host
# build of the same sources stands in for the iOS archives.
rm -rf "$generated"
mkdir -p "$generated/MphantFFI" "$generated/include" "$generated/headers"
"$repo/scripts/client-bindings.sh" mobile swift "$generated/bindgen"
mv "$generated/bindgen/mphant_ffi.swift" "$generated/MphantFFI/"
# The C module the bindings import, found through SWIFT_INCLUDE_PATHS
# (project.yml). The XCFramework carries the header only, so no second
# module map lands in the build's shared include folder.
cp "$generated/bindgen/mphant_ffiFFI.h" "$generated/include/"
mv "$generated/bindgen/mphant_ffiFFI.modulemap" "$generated/include/module.modulemap"
mv "$generated/bindgen/mphant_ffiFFI.h" "$generated/headers/"
rm -r "$generated/bindgen"

set --
for target in $targets; do
    set -- "$@" -library "$target_dir/$target/release/libmphant_ffi.a" -headers "$generated/headers"
done
xcodebuild -create-xcframework "$@" -output "$generated/MphantFFI.xcframework"
rm -rf "$generated/headers"
echo "Built $generated/MphantFFI.xcframework"
