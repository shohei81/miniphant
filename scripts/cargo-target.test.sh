#!/bin/sh
# shellcheck disable=SC1090,SC1091,SC2016,SC2154
# Checks scripts/cargo-target.sh, and that the release scripts copy the
# Linux hub from the directory it resolves.
#
#   scripts/cargo-target.test.sh
#
# Covers CARGO_TARGET_DIR unset, empty, absolute and relative (including a
# path with a space), and that a later cd still sees the directory chosen
# where the script started. When cargo and python3 are on PATH, Cargo's own
# target_directory is compared with that result.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
helper=$here/cargo-target.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
ok() { printf 'ok %s\n' "$1"; }
bad() {
    printf 'FAIL %s\n' "$1" >&2
    fail=1
}

if (
    set -eu
    cd "$tmp"
    unset CARGO_TARGET_DIR
    . "$helper"
    [ "$cargo_target" = "$repo/target" ]
    [ -z "${CARGO_TARGET_DIR+x}" ]
); then ok "unset falls back to <repo>/target"; else bad "unset falls back to <repo>/target"; fi

if (
    set -eu
    cd "$tmp"
    CARGO_TARGET_DIR=
    export CARGO_TARGET_DIR
    . "$helper"
    [ "$cargo_target" = "$repo/target" ]
    [ -z "${CARGO_TARGET_DIR+x}" ]
); then ok "empty is unset and falls back to <repo>/target"; else bad "empty is unset and falls back to <repo>/target"; fi

if (
    set -eu
    cd "$tmp"
    CARGO_TARGET_DIR=/var/tmp/mph-target
    export CARGO_TARGET_DIR
    . "$helper"
    cd /tmp
    [ "$cargo_target" = /var/tmp/mph-target ]
    [ "$CARGO_TARGET_DIR" = /var/tmp/mph-target ]
); then ok "absolute path survives cd"; else bad "absolute path survives cd"; fi

if (
    set -eu
    mkdir -p "$tmp/start/sub"
    cd "$tmp/start/sub"
    CARGO_TARGET_DIR=../../custom
    export CARGO_TARGET_DIR
    . "$helper"
    cd "$repo"
    [ "$cargo_target" = "$tmp/start/sub/../../custom" ]
    [ "$CARGO_TARGET_DIR" = "$tmp/start/sub/../../custom" ]
    [ "$cargo_target/x86_64-unknown-linux-gnu/release" = "$tmp/start/sub/../../custom/x86_64-unknown-linux-gnu/release" ]
); then ok "relative path is fixed before cd"; else bad "relative path is fixed before cd"; fi

spaced="$tmp/my target"
if (
    set -eu
    mkdir -p "$spaced"
    cd "$spaced"
    CARGO_TARGET_DIR=out
    export CARGO_TARGET_DIR
    . "$helper"
    cd /tmp
    [ "$cargo_target" = "$spaced/out" ]
    [ "$CARGO_TARGET_DIR" = "$spaced/out" ]
); then ok "relative path with a space"; else bad "relative path with a space"; fi

if (
    set -eu
    cd "$tmp"
    CARGO_TARGET_DIR=once
    export CARGO_TARGET_DIR
    . "$helper"
    first=$cargo_target
    cd /tmp
    . "$helper"
    [ "$cargo_target" = "$first" ]
    [ "$CARGO_TARGET_DIR" = "$first" ]
); then ok "sourcing again keeps the absolute path"; else bad "sourcing again keeps the absolute path"; fi

# release-all.sh resolves the directory, then cd's to the repository.
src=$(grep -n 'scripts/cargo-target.sh' "$repo/packaging/release-all.sh" | head -n 1 | cut -d: -f1)
cdline=$(grep -n 'cd "\$repo"' "$repo/packaging/release-all.sh" | head -n 1 | cut -d: -f1)
if [ -n "$src" ] && [ -n "$cdline" ] && [ "$src" -lt "$cdline" ]; then
    ok "release-all.sh resolves CARGO_TARGET_DIR before cd"
else
    bad "release-all.sh resolves CARGO_TARGET_DIR before cd"
fi

if grep -q 'scripts/cargo-target.sh' "$repo/.github/workflows/release.yml"; then
    ok "release workflow sources cargo-target.sh"
else
    bad "release workflow sources cargo-target.sh"
fi

for f in "$repo/packaging/release-all.sh" "$repo/.github/workflows/release.yml"; do
    if grep -q '"\$cargo_target/\$triple/release"' "$f"; then
        ok "packs the Linux hub from \$cargo_target ($(basename "$f"))"
    else
        bad "packs the Linux hub from \$cargo_target ($(basename "$f"))"
    fi
    if grep -q '"target/\$triple/release"' "$f"; then
        bad "still copies target/<triple>/release ($(basename "$f"))"
    else
        ok "no hard-coded target/<triple>/release ($(basename "$f"))"
    fi
done

if grep -q 'unset CARGO_TARGET_DIR' "$repo/packaging/release-all.sh"; then
    bad "release-all.sh unsets CARGO_TARGET_DIR around a build"
else
    ok "release-all.sh does not unset CARGO_TARGET_DIR"
fi

if command -v cargo >/dev/null && command -v python3 >/dev/null; then
    proj=$tmp/proj
    mkdir -p "$proj/src"
    cat >"$proj/Cargo.toml" <<'EOF'
[package]
name = "cargo-target-dir-probe"
version = "0.0.0"
edition = "2021"
EOF
    echo 'fn main() {}' >"$proj/src/main.rs"
    reported() {
        cargo metadata --format-version 1 --no-deps --offline --quiet \
            --manifest-path "$proj/Cargo.toml" |
            python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])'
    }
    if (
        set -eu
        cd "$tmp/start"
        unset CARGO_TARGET_DIR
        repo=$proj
        # shellcheck source=cargo-target.sh
        . "$helper"
        cd /tmp
        [ "$(reported)" = "$cargo_target" ]
        [ "$(reported)" = "$proj/target" ]
    ); then ok "cargo agrees when CARGO_TARGET_DIR is unset"; else bad "cargo agrees when CARGO_TARGET_DIR is unset"; fi
    if (
        set -eu
        cd "$tmp/start"
        CARGO_TARGET_DIR=
        export CARGO_TARGET_DIR
        repo=$proj
        # shellcheck source=cargo-target.sh
        . "$helper"
        cd /tmp
        [ "$(reported)" = "$proj/target" ]
    ); then ok "cargo agrees when CARGO_TARGET_DIR is empty"; else bad "cargo agrees when CARGO_TARGET_DIR is empty"; fi
    if (
        set -eu
        cd "$spaced"
        CARGO_TARGET_DIR=./custom
        export CARGO_TARGET_DIR
        repo=$proj
        # shellcheck source=cargo-target.sh
        . "$helper"
        cd "$proj"
        [ "$(reported)" = "$cargo_target" ]
        [ "$(reported)" = "$spaced/./custom" ]
    ); then ok "cargo agrees on a relative path after cd"; else bad "cargo agrees on a relative path after cd"; fi
else
    echo "skipped cargo metadata (cargo or python3 is not on PATH)"
fi

if [ "$fail" -ne 0 ]; then
    echo "cargo-target: failed" >&2
    exit 1
fi
echo "cargo-target: ok"
