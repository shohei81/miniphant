#!/bin/sh
# Builds the Rust client core (crates/mphant-ffi) for iOS devices and the
# simulator on Apple silicon, packs the two static libraries into
# ios/Generated/MphantFFI.xcframework, and regenerates the Swift bindings.
# Run before generating the Xcode project; everything it writes is
# git-ignored.
#
# Needs: rustup, and Xcode with the iOS SDK. The targets themselves install
# without Xcode, but crates/mphant-client's TLS (rustls on aws-lc-rs)
# compiles C, and cc-rs asks xcrun for the iphoneos and iphonesimulator SDKs
# to do that; with the Command Line Tools alone it stops there.
set -eu

targets="aarch64-apple-ios aarch64-apple-ios-sim"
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

for sdk in iphoneos iphonesimulator; do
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
rustup target add --toolchain stable $targets
# cargo and the rustc it starts must both be rustup's.
PATH="$(dirname "$(rustup which --toolchain stable cargo)"):$PATH"
export PATH

cd "$repo"
# Only the static library is used, which rustc never strips; Cargo's default
# would strip the cdylib and the bindgen binary built alongside it, with a
# rust-objcopy that some rustup toolchains cannot start.
for target in $targets; do
    CARGO_PROFILE_RELEASE_STRIP=false cargo build --locked --release \
        --package mphant-ffi --target "$target"
done

# uniffi-bindgen reads the interface from a library's symbol table; a host
# build of the same sources stands in for the iOS archives.
cargo build --locked --package mphant-ffi
rm -rf "$generated"
mkdir -p "$generated/bindgen" "$generated/MphantFFI" "$generated/include" "$generated/headers"
cargo run --locked --quiet --package mphant-ffi --bin uniffi-bindgen -- generate \
    --library "$target_dir/debug/libmphant_ffi.dylib" \
    --language swift --out-dir "$generated/bindgen"
mv "$generated/bindgen/mphant_ffi.swift" "$generated/MphantFFI/"
# The C module the bindings import, found through SWIFT_INCLUDE_PATHS
# (project.yml). The XCFramework carries the header only, so no second
# module map lands in the build's shared include folder.
cp "$generated/bindgen/mphant_ffiFFI.h" "$generated/include/"
mv "$generated/bindgen/mphant_ffiFFI.modulemap" "$generated/include/module.modulemap"
mv "$generated/bindgen/mphant_ffiFFI.h" "$generated/headers/"
rmdir "$generated/bindgen"

xcodebuild -create-xcframework \
    -library "$target_dir/aarch64-apple-ios/release/libmphant_ffi.a" -headers "$generated/headers" \
    -library "$target_dir/aarch64-apple-ios-sim/release/libmphant_ffi.a" -headers "$generated/headers" \
    -output "$generated/MphantFFI.xcframework"
rm -rf "$generated/headers"
echo "Built $generated/MphantFFI.xcframework"
