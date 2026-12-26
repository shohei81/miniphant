#!/bin/sh
# Builds the Mac app without a bundle, and runs its tests, with the Command
# Line Tools alone: `just mac-check`. Everything is a debug build, so it
# shares what the other checks compile. The app to use is build-app.sh's.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=core.sh
# shellcheck disable=SC1091
. "$here/core.sh"

fetch_ghostty
generate_core
cd "$here"
# The core is compiled for this Mac's system, not for the oldest one the app
# runs on; without -w the linker says so for every object in it.
../scripts/swift-test.sh -Xlinker -w
