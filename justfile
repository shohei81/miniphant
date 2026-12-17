set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# Format, lint and test the Rust workspace; stops at the first failure.
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# Format the Rust workspace.
fmt:
    cargo fmt --all

# Test the Swift rules the macOS and iOS apps share; Command Line Tools suffice.
apple-test:
    cd apple && swift test

# Type-check the iOS app against Mac Catalyst, without Xcode (see ios/typecheck.sh).
ios-typecheck:
    ios/typecheck.sh

# Build the iOS app (Rust core, Xcode project) and test it on a simulator; needs Xcode and XcodeGen.
ios simulator="iPhone 17":
    #!/usr/bin/env bash
    set -euo pipefail
    if ! xcrun --sdk iphonesimulator --show-sdk-path >/dev/null 2>&1; then
        echo "just ios needs Xcode with its iOS SDK; the selected developer directory is $(xcode-select -p)." >&2
        echo "Install Xcode, then: sudo xcode-select -s /Applications/Xcode.app/Contents/Developer" >&2
        exit 1
    fi
    command -v xcodegen >/dev/null || {
        echo "just ios needs XcodeGen: brew install xcodegen" >&2
        exit 1
    }
    ios/build-rust.sh
    (cd ios && xcodegen generate)
    xcodebuild test -project ios/Miniphant.xcodeproj -scheme Miniphant \
        -destination "platform=iOS Simulator,name={{simulator}}"
