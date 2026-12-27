#!/bin/sh
# Builds the client core (crates/mphant-ffi) for this machine and writes its
# bindings for an app:
#
#   scripts/client-bindings.sh [--release] desktop|mobile swift|kotlin <directory> [uniffi-bindgen's own flags]
#
# With only the half of the core that app has, so that nothing leans on what
# the others have of it. The directory gets the bindings, and the static and
# dynamic library they were read from: the next build, with the other half,
# replaces those in Cargo's own directory.
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
# Before cargo runs from the repository. A relative CARGO_TARGET_DIR is the
# directory this script was started from.
# shellcheck source=cargo-target.sh
# shellcheck disable=SC1091
. "$repo/scripts/cargo-target.sh"

profile=debug
if [ "${1:-}" = --release ]; then
    profile=release
    shift
fi
if [ $# -lt 3 ]; then
    echo "usage: client-bindings.sh [--release] desktop|mobile swift|kotlin <directory> [flags]" >&2
    exit 2
fi
half=$1
language=$2
mkdir -p "$3"
out=$(cd "$3" && pwd)
shift 3

cd "$repo"
case "$(uname -s)" in
Darwin) dynamic=libmphant_ffi.dylib clone=-c ;; # a clone takes no room on APFS
*) dynamic=libmphant_ffi.so clone= ;;
esac
if [ "$profile" = release ]; then
    # Cargo optimises no library as a whole that other crates may use.
    cargo rustc --release --locked -p mphant-ffi --lib --crate-type staticlib,cdylib \
        --no-default-features --features "$half"
else
    cargo build --locked -p mphant-ffi --no-default-features --features "$half"
fi
for library in libmphant_ffi.a "$dynamic"; do
    # shellcheck disable=SC2086 # nothing, or one flag
    # shellcheck disable=SC2154 # cargo_target is set by the sourced file
    cp $clone "$cargo_target/$profile/$library" "$out/"
done
# The tool that reads it is not shipped: a release build of it would take as
# long as the library's once more.
cargo run --locked --quiet -p mphant-ffi --no-default-features --features "$half" \
    --bin uniffi-bindgen -- generate "$out/$dynamic" --language "$language" --out-dir "$out" "$@"
