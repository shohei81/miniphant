#!/bin/sh
# Source this; do not execute it. What a build of the Mac app and its check
# (build-app.sh, check.sh) both need before Swift compiles: libghostty in
# vendor/, and the client core with its bindings in Generated/. The caller
# sets $here to this directory's absolute path first.
: "${here:?core.sh: set here to the absolute path of macos/ before sourcing}"
generated=$here/Generated
vendor=$here/vendor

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

# Builds the desktop half of the client core and lays its bindings and static
# library out as Package.swift expects them. Takes --release or nothing.
# Files that did not change stay as they are, so that Swift compiles only
# what depends on a change.
generate_core() {
    new=$here/build/core
    rm -rf "$new"
    "$here/../scripts/client-bindings.sh" "$@" desktop swift "$new"
    place mphant_ffi.swift MphantFFI/mphant_ffi.swift
    place mphant_ffiFFI.h mphant_ffiFFI/mphant_ffiFFI.h
    # SwiftPM looks for this exact file name in a system library target.
    place mphant_ffiFFI.modulemap mphant_ffiFFI/module.modulemap
    place libmphant_ffi.a lib/libmphant_ffi.a
    rm -rf "$new"
}

place() {
    mkdir -p "$(dirname "$generated/$2")"
    cmp -s "$new/$1" "$generated/$2" || mv "$new/$1" "$generated/$2"
}
