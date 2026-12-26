#!/bin/sh
# Builds and tests the Swift package in the current directory. The Command
# Line Tools suffice.
#
# With them alone, swift does not always find the macros of Swift Testing;
# their folder is named then. Xcode finds them itself.
set -eu

tools=$(dirname "$(xcrun --find swift)")
plugins=$tools/../lib/swift/host/plugins/testing
case "$tools" in
/Library/Developer/CommandLineTools/*)
    [ ! -d "$plugins" ] || set -- "$@" -Xswiftc -plugin-path -Xswiftc "$plugins"
    ;;
esac
# One build for both: `swift build` and `swift test` each compile everything
# their own way, over what the other left.
swift build --build-tests "$@"
swift test --skip-build "$@"
