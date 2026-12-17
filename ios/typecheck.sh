#!/bin/sh
# Type-checks the iOS app's Swift sources and its tests without Xcode.
#
# The Command Line Tools have no iOS SDK, but the macOS SDK carries the
# frameworks of Mac Catalyst (System/iOSSupport): UIKit, and SwiftUI and
# AVFoundation with their iOS API. Checking against the Catalyst target
# (arm64-apple-ios17.0-macabi) catches nearly every error an iOS build
# would. It is not an iOS build: it links nothing, runs nothing, and an API
# that exists on iOS but not on Catalyst, or the reverse, can slip either
# way. `just ios`, with Xcode, is the real check.
#
# Needs: the Command Line Tools and cargo. Uses a host build of the client
# core only to generate its Swift bindings.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
# Before cargo runs from the repository. A relative CARGO_TARGET_DIR is the
# directory this script was started from.
# shellcheck source=../scripts/cargo-target.sh
# shellcheck disable=SC1091
. "$repo/scripts/cargo-target.sh"
# shellcheck disable=SC2154 # cargo_target is set by the sourced file
target_dir=$cargo_target
out=${TMPDIR:-/tmp}/miniphant-ios-typecheck
sdk=$(xcrun --sdk macosx --show-sdk-path)
catalyst="$sdk/System/iOSSupport"
target=arm64-apple-ios17.0-macabi

rm -rf "$out"
mkdir -p "$out/bindgen" "$out/modules"

(cd "$repo" && cargo build --locked --quiet -p mphant-ffi)
(cd "$repo" && cargo run --locked --quiet -p mphant-ffi --bin uniffi-bindgen -- generate \
    --library "$target_dir/debug/libmphant_ffi.dylib" --language swift --out-dir "$out/bindgen")
mv "$out/bindgen/mphant_ffiFFI.modulemap" "$out/bindgen/module.modulemap"

swiftc() {
    xcrun swiftc -target "$target" -sdk "$sdk" \
        -Fsystem "$catalyst/System/Library/Frameworks" -I "$catalyst/usr/lib/swift" \
        -I "$out/bindgen" -I "$out/modules" -swift-version 6 "$@"
}

module() {
    name=$1
    shift
    swiftc -parse-as-library -emit-module -module-name "$name" \
        -emit-module-path "$out/modules/$name.swiftmodule" "$@"
}

module MphantFFI "$out/bindgen/mphant_ffi.swift"
for rules in NotificationRules SessionRules LayoutRules ConnectionRules BotRules; do
    module "$rules" "$repo"/apple/Sources/"$rules"/*.swift
done
# The hub connection shared with the Mac, over these bindings, as project.yml
# builds it.
module HubSession "$repo"/apple/Sources/HubSession/*.swift

# The app, as a module its tests import.
module Miniphant -enable-testing \
    $(find "$here/Miniphant" -name '*.swift' | sort)
# Swift Testing comes with the Command Line Tools, Catalyst interface and
# macro plugin included.
tools=$(xcode-select -p)
swiftc -parse-as-library -typecheck \
    -F "$tools/Library/Developer/Frameworks" \
    -plugin-path "$tools/usr/lib/swift/host/plugins/testing" \
    "$here"/MiniphantTests/*.swift

echo "The iOS sources type-check against Mac Catalyst ($target)."
