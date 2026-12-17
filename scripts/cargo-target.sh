#!/bin/sh
# Source this; do not execute it. The caller sets $repo to the absolute
# repository root first:
#
#   repo=$(cd ... && pwd)
#   . "$repo/scripts/cargo-target.sh"
#
# Sets $cargo_target to the directory Cargo will write this build's
# artifacts into, and leaves CARGO_TARGET_DIR either absolute or unset.
#
# A relative CARGO_TARGET_DIR is taken from the working directory at the
# moment this file is sourced (where the user ran the script) and exported
# absolute, so a later cd or subshell still uses that directory. An unset
# or empty value is Cargo's own default for this repository, $repo/target;
# an empty value is removed, because Cargo refuses to build when the
# variable is set but blank.
: "${repo:?cargo-target.sh: set repo to the absolute repository root before sourcing}"
case "$repo" in
/*) ;;
*)
    echo "cargo-target.sh: repo must be an absolute path, got $repo" >&2
    exit 1
    ;;
esac

if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    case "$CARGO_TARGET_DIR" in
    /*) ;;
    *) CARGO_TARGET_DIR="$(pwd)/$CARGO_TARGET_DIR" ;;
    esac
    export CARGO_TARGET_DIR
    # shellcheck disable=SC2034 # the sourcing script reads cargo_target
    cargo_target=$CARGO_TARGET_DIR
else
    unset CARGO_TARGET_DIR
    # shellcheck disable=SC2034 # the sourcing script reads cargo_target
    cargo_target=$repo/target
fi
