set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# The gate to pass before every push: every check below that this system can
# run, which on a Mac is all of them. Stops at the first failure; at the end
# one line per part says how long it took.
[doc("Run every check: the gate before a push.")]
check:
    @scripts/check.sh "{{just_executable()}}" {{checks}}

checks := "rust-check releases-check scripts-test icons-check android-check linux-check" + if os() == "macos" { " apple-test ios-check mac-check" } else { "" }

# Run the checks that what differs from `from` can break, what is not committed
# included. For while one works: `check` stays the gate.
[doc("Run the checks that your changes can break.")]
changed from="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    parts=$(scripts/changed.sh "{{from}}" | grep -xF "$(xargs -n 1 <<<"{{checks}}")" || true)
    if [[ -z $parts ]]; then
        echo "Nothing that a check is for differs from {{from}}."
        exit
    fi
    # shellcheck disable=SC2086
    scripts/check.sh "{{just_executable()}}" $parts

# Format, lint and test the Rust workspace.
rust-check: rust-lint
    scripts/rust-test.sh

# What of that runs none of it.
rust-lint: && feature-check
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Run this tree with the versions people have: today's app on every released hub,
# every released `mph` on today's hub, and machines that are updated or put back
# meanwhile. All since 0.1.9, or those named. Fetches each from GitHub once.
[doc("Run this tree with the released versions, each at the other end.")]
releases-check *versions:
    scripts/releases-check.sh {{versions}}

# Lint the client core as the apps build it: the desktop's features alone, the
# phones' alone, and the terminal's screen without the host of terminals. The
# workspace builds all of them together, which hides what one lacks.
[doc("Lint the client core with each app's features alone.")]
feature-check:
    cargo clippy --locked -p mphant-ffi --no-default-features --features desktop --lib -- -D warnings
    cargo clippy --locked -p mphant-ffi --no-default-features --features mobile --lib -- -D warnings
    cargo clippy --locked -p mphant-term --no-default-features --lib -- -D warnings

# Check the Linux app (its own Cargo workspace): formatting, lint and tests.
# On Linux with the headers of GTK 4.18, libadwaita 1.7, VTE and WebKitGTK, and
# a display or xvfb-run for the tests; without them formatting alone. On a Mac in a
# container, for which Docker Desktop runs as long as needed.
[doc("Format, lint and test the Linux app; on a Mac in a container.")]
linux-check:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "$(uname -s)" != Linux ]]; then
        exec linux/test/container.sh
    fi
    if ! command -v pkg-config >/dev/null \
        || ! pkg-config --exists 'gtk4 >= 4.18' 'libadwaita-1 >= 1.7' vte-2.91-gtk4 webkitgtk-6.0; then
        (cd linux && cargo fmt --all --check)
        echo "linux-check: skipping clippy and tests of linux/ (they need GTK 4.18, libadwaita 1.7, VTE and WebKitGTK)"
        echo "linux-check: linux/test/container.sh runs them in a container"
    else
        linux/test/check.sh
    fi

# Build the Mac app without a bundle, and run its tests; Command Line Tools suffice.
mac-check:
    macos/check.sh

# Test, lint and build the Android app without its native libraries; needs a JDK and an Android SDK.
android-check:
    android/check.sh

# Check the iOS app without Xcode: types, strings, and the unit tests in a Mac Catalyst process.
ios-check:
    ios/typecheck.sh --test

# Compare what the apps have of the icons with design/icons.
icons-check:
    python3 design/icons/build.py --check

# Take the pictures of the README and the page anew, by the Mac app and the
# Android app themselves with made-up sessions (scripts/pictures): all, or
# those of the `mac` or the `phone` alone. Needs ImageMagick, and for the phone
# an Android SDK with an NDK, an emulator and a virtual phone. The emulator
# ends when Docker Desktop starts meanwhile.
#
# `store` takes those of the listing on Google Play, from a release in dist.
[doc("Take the pictures in docs/images anew: all, or `mac` or `phone` alone; or `store`, those on Google Play.")]
pictures *parts:
    python3 -B scripts/pictures/take.py {{parts}}

# Run every scripts/*.test.sh.
scripts-test:
    #!/usr/bin/env bash
    set -euo pipefail
    for t in scripts/*.test.sh; do
        echo "== $t"
        "$t"
    done

# Look for known vulnerabilities in the crates both workspaces lock (deny.toml).
# Not part of check: it needs the network, and fails without a change of ours.
[doc("Look for known vulnerabilities in the crates we use; needs cargo-deny and the network.")]
advisories:
    cargo deny --locked --all-features check advisories
    cargo deny --locked --all-features --manifest-path linux/Cargo.toml --config deny.toml check advisories

# Format the Rust workspace and the Linux app.
fmt:
    cargo fmt --all
    cd linux && cargo fmt --all

# Test the Swift rules the macOS and iOS apps share; Command Line Tools suffice.
apple-test:
    cd apple && ../scripts/swift-test.sh

# Only the types and strings of ios-check, which is quicker.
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
