#!/bin/sh
# Tests, lints and builds the Android app without its native libraries:
# `just android-check`. The APK it leaves cannot connect; build-rust.sh makes
# one that can. Needs a JDK (17 or later) and an Android SDK, no NDK. Other
# tasks of Gradle than these can be named.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=find-sdk.sh
# shellcheck disable=SC1091
. "$here/find-sdk.sh"

# Prints the version of the JDK in a directory: 21.
jdk_version() {
    [ -x "$1/bin/javac" ] && [ -r "$1/release" ] && sed -n 's/^JAVA_VERSION="\([0-9]*\).*/\1/p' "$1/release"
}

find_jdk() {
    for jdk in "/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
        "$HOME/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
        /opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home \
        /opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home \
        /Library/Java/JavaVirtualMachines/*/Contents/Home \
        /opt/android-studio/jbr /usr/lib/jvm/*; do
        version=$(jdk_version "$jdk") || continue
        if [ "${version:-0}" -ge 17 ]; then
            printf '%s\n' "$jdk"
            return
        fi
    done
    return 1
}

missing=
if [ -n "${JAVA_HOME:-}" ]; then
    version=$(jdk_version "$JAVA_HOME") || version=0
    if [ "${version:-0}" -lt 17 ]; then
        echo "android-check: JAVA_HOME is $JAVA_HOME, which is no JDK 17 or later" >&2
        missing=1
    fi
elif ! JAVA_HOME=$(find_jdk); then
    echo "android-check: no JDK 17 or later: install Android Studio, or a JDK and set JAVA_HOME" >&2
    missing=1
fi
if [ -n "${ANDROID_HOME:-}" ]; then
    if [ ! -d "$ANDROID_HOME/platforms" ]; then
        echo "android-check: ANDROID_HOME is $ANDROID_HOME, which is no Android SDK with a platform" >&2
        missing=1
    fi
elif ! ANDROID_HOME=$(find_sdk platforms); then
    echo "android-check: no Android SDK with a platform: install Android Studio, or the command line tools and set ANDROID_HOME" >&2
    missing=1
fi
[ -z "$missing" ] || exit 1
export JAVA_HOME ANDROID_HOME

"$here/build-bindings.sh"
cd "$here"
if [ $# -eq 0 ]; then set -- testApkDebugUnitTest testPlayDebugUnitTest lintApkDebug lintPlayDebug assembleDebug; fi
./gradlew "$@"
