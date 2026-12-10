#!/bin/sh
# Builds macos/build/Miniphant.app with the Command Line Tools alone:
# the Rust client core, its Swift bindings, libghostty, then the Swift package.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
target_dir=${CARGO_TARGET_DIR:-$repo/target}
generated=$here/Generated
vendor=$here/vendor
app=$here/build/Miniphant.app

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

build_client_core() {
    # Matches the package's deployment target, so the C objects inside the
    # Rust archive are not stamped with the build machine's OS version.
    (cd "$repo" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p mphant-ffi)
    rm -rf "$generated"
    mkdir -p "$generated/MphantFFI" "$generated/mphant_ffiFFI" "$generated/lib" "$generated/bindgen"
    (cd "$repo" && cargo run --release --quiet -p mphant-ffi --bin uniffi-bindgen -- generate \
        --library "$target_dir/release/libmphant_ffi.dylib" \
        --language swift --out-dir "$generated/bindgen")
    mv "$generated/bindgen/mphant_ffi.swift" "$generated/MphantFFI/"
    mv "$generated/bindgen/mphant_ffiFFI.h" "$generated/mphant_ffiFFI/"
    # SwiftPM looks for this exact file name in a system library target.
    mv "$generated/bindgen/mphant_ffiFFI.modulemap" "$generated/mphant_ffiFFI/module.modulemap"
    rmdir "$generated/bindgen"
    cp "$target_dir/release/libmphant_ffi.a" "$generated/lib/"
}

assemble_app() {
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/ghostty"
    cp "$here/.build/release/Miniphant" "$app/Contents/MacOS/"
    cp "$here/Resources/Info.plist" "$app/Contents/"
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" \
        -c "Set :CFBundleVersion $version" "$app/Contents/Info.plist"
    cp "$here/Resources/THIRD_PARTY_NOTICES.txt" "$app/Contents/Resources/"
    cp "$here/Resources/Miniphant.icns" "$app/Contents/Resources/"
    # libghostty derives TERMINFO from the parent of its resources directory.
    cp -R "$vendor/Resources/ghostty/terminfo" "$app/Contents/Resources/"
    cp -R "$vendor/Resources/ghostty/themes" "$app/Contents/Resources/ghostty/"
    # The entitlement only matters under the hardened runtime, which a
    # Developer ID signature needs; it is here so such a build can hear.
    codesign --force --sign - --identifier dev.miniphant.app \
        --entitlements "$here/Resources/Miniphant.entitlements" "$app"
}

fetch_ghostty
build_client_core
(cd "$here" && swift build -c release)
assemble_app
echo "Built $app"
