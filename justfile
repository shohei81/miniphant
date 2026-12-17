set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# The gate to pass before every push: every check below; stops at the first failure.
check: rust-check linux-check scripts-test relay-test apple-test

# Format, lint and test the Rust workspace.
rust-check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# Check the Linux app (its own Cargo workspace): formatting everywhere; lint
# only on Linux with the GTK 4.18, libadwaita 1.7, VTE and libpulse headers;
# tests there too, given a display or xvfb-run (one test starts GTK).
linux-check:
    #!/usr/bin/env bash
    set -euo pipefail
    cd linux
    cargo fmt --all --check
    if [[ "$(uname -s)" == Linux ]] && command -v pkg-config >/dev/null \
        && pkg-config --exists 'gtk4 >= 4.18' 'libadwaita-1 >= 1.7' vte-2.91-gtk4 libpulse; then
        cargo clippy --all-targets -- -D warnings
        if [[ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]]; then
            cargo test
        elif command -v xvfb-run >/dev/null; then
            xvfb-run -a cargo test
        else
            echo "linux-check: skipping tests of linux/ (they need a display or xvfb-run)"
        fi
    else
        echo "linux-check: skipping clippy and tests of linux/ (they need Linux with GTK 4.18, libadwaita 1.7, VTE and libpulse)"
    fi

# Run every scripts/*.test.sh.
scripts-test:
    #!/usr/bin/env bash
    set -euo pipefail
    for t in scripts/*.test.sh; do
        echo "== $t"
        "$t"
    done

# Test the relay; installs its packages first when node_modules is missing or
# older than package-lock.json.
relay-test:
    #!/usr/bin/env bash
    set -euo pipefail
    cd relay
    if [[ ! -f node_modules/.package-lock.json || package-lock.json -nt node_modules/.package-lock.json ]]; then
        npm ci
    fi
    npm test

# Format the Rust workspace and the Linux app.
fmt:
    cargo fmt --all
    cd linux && cargo fmt --all

# Test the Swift rules the macOS and iOS apps share; Command Line Tools suffice.
# Skipped, with a note, off macOS.
apple-test:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "$(uname -s)" != Darwin ]]; then
        echo "apple-test: skipped, the apple package needs macOS"
        exit 0
    fi
    cd apple
    # With the Command Line Tools alone, swift test does not always find the
    # Swift Testing macros; name their folder then. Xcode finds them itself.
    flags=()
    swift_bin="$(dirname "$(xcrun --find swift)")"
    plugins="$swift_bin/../lib/swift/host/plugins/testing"
    if [[ "$swift_bin" == /Library/Developer/CommandLineTools/* && -d "$plugins" ]]; then
        flags=(-Xswiftc -plugin-path -Xswiftc "$plugins")
    fi
    swift test ${flags[@]+"${flags[@]}"}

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
