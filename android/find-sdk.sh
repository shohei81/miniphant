#!/bin/sh
# Source this; do not execute it.
#
# find_sdk <part> prints the Android SDK in one of the usual places that has
# this part of it (`ndk`, `platforms`), and fails when there is none.
find_sdk() {
    for sdk in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" \
        /opt/homebrew/share/android-commandlinetools; do
        if [ -d "$sdk/$1" ]; then
            printf '%s\n' "$sdk"
            return
        fi
    done
    return 1
}
