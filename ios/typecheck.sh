#!/bin/sh
# Checks the iOS app without Xcode:
#
#   ios/typecheck.sh          type-checks the app and its tests, and its strings
#   ios/typecheck.sh --test   links them as well, and runs the unit tests
#
# The Command Line Tools have no iOS SDK, but the macOS SDK carries the
# frameworks of Mac Catalyst (System/iOSSupport): UIKit, and SwiftUI and
# AVFoundation with their iOS API. Checking against the Catalyst target
# (arm64-apple-ios17.0-macabi) catches nearly every error an iOS build
# would. It is not an iOS build: an API that exists on iOS but not on
# Catalyst, or the reverse, can slip either way. `just ios`, with Xcode, is
# the real check.
#
# The tests run in a Mac Catalyst app of their own, started by the system and
# not by this shell: whatever the terminal may do (use the camera, read
# folders) does not pass on to it. The code that reaches the camera and the
# photo library is type-checked like the rest but not in it:
# without-capture/Capture.swift is built in its place. It has no window and
# not the entitlements the Keychain asks for; the suites that need one of
# those are named in $needs_an_app below and stay out.
#
# The strings the compiler finds in the sources are compared with
# Miniphant/Localizable.xcstrings: each must be there, in Japanese too, and
# none that the sources no longer use.
#
# Needs: the Command Line Tools, cargo and jq (part of macOS 15 and later).
set -eu

# The Keychain refuses a process without an application identifier.
needs_an_app="SecretStoreTests"

case "${1:-}" in
"") run_tests= ;;
--test) run_tests=1 ;;
*)
    echo "usage: ios/typecheck.sh [--test]" >&2
    exit 2
    ;;
esac

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
sdk=$(xcrun --sdk macosx --show-sdk-path)
catalyst=$sdk/System/iOSSupport
target=arm64-apple-ios17.0-macabi
tmp=${TMPDIR:-/tmp}
out=$(mktemp -d "${tmp%/}/miniphant-ios.XXXXXX")
trap 'rm -rf "$out"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
mkdir "$out/bindgen" "$out/built" "$out/strings"

"$repo/scripts/client-bindings.sh" mobile swift "$out/bindgen"
mv "$out/bindgen/mphant_ffiFFI.modulemap" "$out/bindgen/module.modulemap"

swiftc() {
    xcrun swiftc -target "$target" -sdk "$sdk" -j "$(sysctl -n hw.ncpu)" \
        -Fsystem "$catalyst/System/Library/Frameworks" -I "$catalyst/usr/lib/swift" \
        -L "$catalyst/usr/lib/swift" -L "$catalyst/usr/lib" \
        -I "$out/bindgen" -I "$out/built" -L "$out/built" \
        -swift-version 6 -parse-as-library "$@"
}

# module <name> <the modules it links> <its sources and flags>
module() {
    name=$1
    links=
    for linked in $2; do links="$links -l$linked"; done
    shift 2
    if [ -n "$run_tests" ]; then
        # shellcheck disable=SC2086 # one flag a word
        set -- -emit-library -o "$out/built/lib$name.dylib" \
            -Xlinker -install_name -Xlinker "$out/built/lib$name.dylib" $links "$@"
    fi
    swiftc -emit-module -module-name "$name" \
        -emit-module-path "$out/built/$name.swiftmodule" "$@"
}

if [ -n "$run_tests" ]; then
    # The core as built for this Mac. Its code runs in a Catalyst process as
    # it is; only the platform written in the library has to say so.
    core=$out/built/libmphant_ffi.dylib
    xcrun vtool -set-build-version maccatalyst 17.0 "$(xcrun --sdk macosx --show-sdk-version)" \
        -replace -output "$core" "$out/bindgen/libmphant_ffi.dylib" 2>/dev/null
    install_name_tool -id "$core" "$core" 2>/dev/null
    codesign --force --sign - "$core" 2>/dev/null
fi

module MphantFFI mphant_ffi "$out/bindgen/mphant_ffi.swift"
rules="NotificationRules ConnectionRules PageRules UsageRules"
for name in $rules; do
    module "$name" "" "$repo/apple/Sources/$name"/*.swift
done
# The hub connection shared with the Mac, over these bindings, as project.yml
# builds it.
module HubSession "MphantFFI" -enable-testing "$repo"/apple/Sources/HubSession/*.swift

# The app, as a module its tests import.
find "$here/Miniphant" -name '*.swift' | LC_ALL=C sort >"$out/sources"
if [ -n "$run_tests" ]; then
    # The real one, which the tests' app is built without.
    swiftc -typecheck -module-name Miniphant "@$out/sources"
    sed "s|^$here/Miniphant/Views/Capture.swift\$|$here/without-capture/Capture.swift|" \
        "$out/sources" >"$out/safe"
    # shellcheck disable=SC2046 # one file a word
    if grep -lE 'AVCapture|AVAudio|UIImagePicker|PhotosPicker|PHPhoto|CLLocation|CNContact' $(cat "$out/safe") >&2; then
        echo "typecheck.sh: this belongs into Miniphant/Views/Capture.swift, which is not run here" >&2
        exit 1
    fi
    mv "$out/safe" "$out/sources"
fi
module Miniphant "HubSession MphantFFI $rules" -enable-testing \
    -emit-localized-strings -emit-localized-strings-path "$out/strings" "@$out/sources"

jq -rs '[.[].tables.Localizable // [] | .[].key] | unique[] | select(. != "")' "$out"/strings/*.stringsdata |
    LC_ALL=C sort -u >"$out/used"
jq -r '.strings | to_entries[] | select(.value.localizations.ja != null) | .key' \
    "$here/Miniphant/Localizable.xcstrings" | LC_ALL=C sort -u >"$out/translated"
if ! diff "$out/used" "$out/translated" >"$out/strings.diff"; then
    echo "typecheck.sh: Localizable.xcstrings and the sources differ" >&2
    echo "(< used but not translated to Japanese, > translated but not used):" >&2
    grep '^[<>]' "$out/strings.diff" >&2
    exit 1
fi

# Swift Testing, its Catalyst interface and macro plugin included, comes with
# the Command Line Tools, and with Xcode in another place.
tools=$(xcode-select -p)
if [ -d "$tools/Platforms" ]; then
    frameworks=$tools/Platforms/MacOSX.platform/Developer/Library/Frameworks
    libraries=$tools/Platforms/MacOSX.platform/Developer/usr/lib
    plugins=$tools/Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/host/plugins/testing
else
    frameworks=$tools/Library/Developer/Frameworks
    libraries=$tools/Library/Developer/usr/lib
    plugins=$tools/usr/lib/swift/host/plugins/testing
fi

if [ -z "$run_tests" ]; then
    swiftc -typecheck -F "$frameworks" -plugin-path "$plugins" "$here"/MiniphantTests/*.swift
    echo "The iOS sources type-check against Mac Catalyst ($target)."
    exit
fi

# What `swift test` generates for a package.
cat >"$out/Entry.swift" <<'SWIFT'
import Testing

@main struct Entry {
    static func main() async { await Testing.__swiftPMEntryPoint() as Never }
}
SWIFT
app=$out/Tests.app
mkdir -p "$app/Contents/MacOS"
cat >"$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Tests</string>
<key>CFBundleIdentifier</key><string>dev.miniphant.ios.typecheck-tests</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSBackgroundOnly</key><true/>
<key>UIDeviceFamily</key><array><integer>2</integer></array>
</dict></plist>
PLIST
swiftc -F "$frameworks" -plugin-path "$plugins" \
    -Xlinker -rpath -Xlinker "$frameworks" -Xlinker -rpath -Xlinker "$libraries" \
    -lMiniphant -lHubSession -lMphantFFI -lNotificationRules -lUsageRules \
    -o "$app/Contents/MacOS/Tests" "$here"/MiniphantTests/*.swift "$out/Entry.swift"
codesign --force --sign - "$app" 2>/dev/null

set --
for suite in $needs_an_app; do
    grep -qr "struct $suite\b" "$here/MiniphantTests" || {
        echo "typecheck.sh: there is no suite $suite to leave out any more" >&2
        exit 1
    }
    set -- "$@" --skip "$suite"
done
# Preferences and files the tests write go to a home of their own. `open`
# does not pass on how the tests ended; their last line says it.
mkdir "$out/home"
: >"$out/log"
open -n -g -W --stdout "$out/log" --stderr "$out/log" \
    --env HOME="$out/home" --env CFFIXED_USER_HOME="$out/home" "$app" --args "$@"
cat "$out/log"
grep -qE '^. Test run with [0-9]+ tests.* passed' "$out/log" || {
    echo "typecheck.sh: the tests did not pass" >&2
    exit 1
}
echo "The iOS app's unit tests pass on Mac Catalyst; left out: $needs_an_app."
