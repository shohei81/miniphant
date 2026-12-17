#!/bin/sh
# Builds the Rust client core (crates/mphant-ffi) for Android and regenerates
# its Kotlin bindings. Run before Gradle; both outputs are git-ignored.
#
# Needs: rustup, cargo-ndk (`cargo install cargo-ndk`), and an Android SDK
# with an NDK (`sdkmanager "ndk;<version>"`).
set -eu

abis="arm64-v8a x86_64"
targets="aarch64-linux-android x86_64-linux-android"
# Keep in step with minSdk in app/build.gradle.kts.
min_sdk=26

# Before cd. Cargo runs from this directory and from the repository, so a
# relative CARGO_TARGET_DIR is fixed from where the script was started.
here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
# shellcheck source=../scripts/cargo-target.sh
# shellcheck disable=SC1091
. "$repo/scripts/cargo-target.sh"
cd "$here"
android=$(pwd)
# shellcheck disable=SC2154 # cargo_target is set by the sourced file
target_dir=$cargo_target
jni_libs="$android/app/src/main/jniLibs"
bindings="$android/app/src/bindings/kotlin"

# Homebrew keeps rustup out of PATH because it conflicts with its own Rust,
# which has no Android targets.
if ! command -v rustup >/dev/null && command -v brew >/dev/null; then
    PATH="$(brew --prefix rustup)/bin:$PATH"
fi
command -v rustup >/dev/null || {
    echo "build-rust.sh: rustup not found" >&2
    exit 1
}

if [ -z "${ANDROID_HOME:-}" ]; then
    for sdk in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" \
        /opt/homebrew/share/android-commandlinetools; do
        if [ -d "$sdk/ndk" ]; then
            ANDROID_HOME=$sdk
            break
        fi
    done
    [ -n "${ANDROID_HOME:-}" ] || {
        echo "build-rust.sh: set ANDROID_HOME to an Android SDK that has an NDK" >&2
        exit 1
    }
    # Gradle finds the SDK through ANDROID_HOME or this file.
    [ -e "$android/local.properties" ] || echo "sdk.dir=$ANDROID_HOME" >"$android/local.properties"
fi
export ANDROID_HOME

# shellcheck disable=SC2086
rustup target add --toolchain stable $targets

# The toolchain's own directory goes first: cargo and the rustc it starts
# must both be rustup's, not another Rust that happens to be earlier in PATH.
PATH="$(dirname "$(rustup which --toolchain stable cargo)"):$PATH"
export PATH

# The .so files are replaced as a set so a dropped ABI cannot linger.
rm -rf "$jni_libs" "$bindings"

ndk_targets=""
for abi in $abis; do
    ndk_targets="$ndk_targets --target $abi"
done
# shellcheck disable=SC2086
CARGO_PROFILE_RELEASE_STRIP=symbols cargo ndk $ndk_targets --platform "$min_sdk" \
    --output-dir "$jni_libs" \
    build --manifest-path "$repo/Cargo.toml" --package mphant-ffi --release

# uniffi-bindgen reads the interface from a library's symbol table, which the
# stripped Android libraries no longer have; a host build of the same sources
# stands in for them.
cd "$repo"
cargo build --package mphant-ffi
case "$(uname -s)" in
Darwin) host_lib=$target_dir/debug/libmphant_ffi.dylib ;;
*) host_lib=$target_dir/debug/libmphant_ffi.so ;;
esac
cargo run --package mphant-ffi --bin uniffi-bindgen -- generate "$host_lib" \
    --language kotlin --no-format \
    --config "$android/uniffi.toml" \
    --out-dir "$bindings"
