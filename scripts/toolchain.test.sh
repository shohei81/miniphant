#!/usr/bin/env bash
# Checks that the container of the Linux app has the Rust of rust-toolchain.toml:
# with another one in it rustup would fetch that anew at each run.
set -euo pipefail

cd "$(dirname "$0")/.."
wanted=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
seen=$(sed -n 's/^ARG RUST=//p' linux/test/Dockerfile)
if [[ -z $wanted || $seen != "$wanted" ]]; then
    printf 'FAIL linux/test/Dockerfile\nexpected: %s\nseen:     %s\n' "$wanted" "$seen" >&2
    exit 1
fi
echo "ok linux/test/Dockerfile"
