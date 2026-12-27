#!/usr/bin/env bash
# Checks that packaging/macos/release.sh hands a keychain with spaces in its
# path to every tool that searches it, with stand-ins for the tools and for
# the build.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/bin" "$tmp/repo/macos" "$tmp/repo/packaging/macos"
cp -R "$repo/packaging/macos/release.sh" "$repo/packaging/macos/dmg" "$tmp/repo/packaging/macos/"
printf '#!/bin/sh\n' >"$tmp/repo/packaging/pack-hub.sh"
# shellcheck disable=SC2016 # expanded by the stand-in, not here
printf '#!/bin/sh\nmkdir -p "$MPH_APP"\n' >"$tmp/repo/macos/build-app.sh"
for tool in ditto hdiutil spctl; do
    printf '#!/bin/sh\n' >"$tmp/bin/$tool"
done
# Logs which tool was given the keychain as one argument.
cat >"$tmp/bin/security" <<'EOS'
#!/bin/sh
for argument; do
    [ "$argument" != "$MPH_KEYCHAIN" ] || echo "$(basename "$0") $1" >>"$LOG"
done
echo '  1) 0123 "Ann"'
echo 'status: Accepted'
EOS
cp "$tmp/bin/security" "$tmp/bin/codesign"
cp "$tmp/bin/security" "$tmp/bin/xcrun"
chmod +x "$tmp/bin"/* "$tmp/repo/macos/build-app.sh" "$tmp/repo/packaging/pack-hub.sh"

fail=0
try() { # <what> <keychain> <expected log, in one line>
    local seen
    : >"$tmp/log"
    PATH="$tmp/bin:$PATH" LOG="$tmp/log" MPH_KEYCHAIN="$2" MPH_SIGN_IDENTITY=Ann \
        MPH_NOTARY_PROFILE=miniphant MPH_VERSION=1.2.3 MPH_OUT="$tmp/out" \
        "$tmp/repo/packaging/macos/release.sh" >/dev/null 2>&1 || echo "exit $?" >>"$tmp/log"
    seen=$(tr '\n' ',' <"$tmp/log")
    if [[ $seen == "$3" ]]; then
        echo "ok $1"
    else
        echo "FAIL $1: expected '$3', seen '$seen'" >&2
        fail=1
    fi
}
# The app and the disk image are notarized each.
try "a keychain with spaces" "$tmp/my own.keychain-db" \
    "security find-identity,xcrun notarytool,codesign --force,xcrun notarytool,"
try "no keychain" "" ""

exit "$fail"
