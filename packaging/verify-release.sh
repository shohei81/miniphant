#!/bin/sh
# Checks a release's files before they are published:
#
#   packaging/verify-release.sh [--partial] <version> <release directory>
#   packaging/verify-release.sh --play <version> <bundle>
#
# The second checks the bundle for Google Play, which is no file of a release.
# Every file a release has must be there and nothing else; --partial lets
# files be missing (a dry run, or a CI job holding some of them). Each check
# prints ok, FAIL or skip (a tool this machine lacks: the disk image is
# checked on macOS only, the APK where the Android SDK's build tools are);
# the script fails if any check failed.
# `check && ok || bad`: ok always succeeds, so bad runs only when check fails.
# shellcheck disable=SC2015
set -eu

partial=false
play=false
case ${1:-} in
--partial) partial=true && shift ;;
--play) play=true && shift ;;
esac
[ $# -eq 2 ] || {
    echo "usage: packaging/verify-release.sh [--partial] <version> <release directory>" >&2
    echo "       packaging/verify-release.sh --play <version> <bundle>" >&2
    exit 2
}
repo=$(cd "$(dirname "$0")/.." && pwd)
v=${1#v}
if $play; then bundle=$2; else dir=$(cd "$2" && pwd); fi

failures=0
ok() { echo "  ok    $*"; }
bad() {
    echo "  FAIL  $*"
    failures=$((failures + 1))
}
skip() { echo "  skip  $*"; }
sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

work=$(mktemp -d)
mounted=
cleanup() {
    [ -z "$mounted" ] || hdiutil detach -quiet "$mounted" || true
    rm -rf "$work"
}
trap cleanup EXIT

finish() {
    if [ "$failures" -gt 0 ]; then
        echo "verify-release.sh: $failures check(s) failed." >&2
        exit 1
    fi
    echo "verify-release.sh: every check passed."
}

# The release key's certificate (docs/releasing.md).
android_key=1A:E9:6E:87:84:A8:F2:B3:0B:20:82:80:AE:65:47:33:93:5D:0A:B6:AA:E7:E8:B9:78:C5:6F:8C:F4:6F:72:BD

if $play; then
    echo "Bundle for Google Play"
    unzip -q "$bundle" -d "$work/play"
    # The merged manifest is a protobuf, whose texts are as they are.
    manifest=$work/play/base/manifest/AndroidManifest.xml
    grep -aq dev.miniphant.app "$manifest" && ok "manifest of dev.miniphant.app" || bad "no manifest of dev.miniphant.app"
    grep -aqF "$v" "$manifest" && ok "version $v" || bad "the manifest does not have version $v"
    for permission in REQUEST_INSTALL_PACKAGES UPDATE_PACKAGES_WITHOUT_USER_ACTION; do
        grep -aq "$permission" "$manifest" && bad "asks for $permission" || ok "does not ask for $permission"
    done
    grep -arqE 'shohei81/miniphant/releases' "$work/play" && bad "has the address of GitHub's releases" ||
        ok "no address of GitHub's releases"
    for abi in arm64-v8a x86_64; do
        [ -f "$work/play/base/lib/$abi/libmphant_ffi.so" ] && ok "client core for $abi" ||
            bad "no lib/$abi/libmphant_ffi.so"
        # What makes the crash reports in the Play Console readable, and nothing for a phone to download.
        [ -s "$work/play/BUNDLE-METADATA/com.android.tools.build.debugsymbols/$abi/libmphant_ffi.so.sym" ] &&
            ok "names of its functions for $abi" || bad "no names of the client core's functions for $abi"
        if command -v readelf >/dev/null; then
            readelf -SW "$work/play/base/lib/$abi/libmphant_ffi.so" | grep -qF .symtab &&
                bad "phones would download those names for $abi" || ok "phones download it without them"
        fi
    done
    # Phones with 16 KB pages load only libraries whose segments lie on such pages.
    if command -v readelf >/dev/null; then
        for lib in "$work"/play/base/lib/*/*.so; do
            readelf -lW "$lib" | awk '$1 == "LOAD" { n++; if ($NF !~ /000$/ || $NF == "0x1000" || $NF == "0x2000") small = 1 } END { exit small || !n }' &&
                ok "16 KB pages: ${lib#"$work"/play/base/lib/}" || bad "not for 16 KB pages: ${lib#"$work"/play/base/lib/}"
        done
    else
        skip "no readelf: the layout for 16 KB pages is not checked"
    fi
    if command -v keytool >/dev/null && cert=$(keytool -printcert -jarfile "$bundle" 2>&1); then
        case $cert in
        *"$android_key"*) ok "signed with the release key" ;;
        *"CN=Android Debug"*) skip "debug-signed: Google Play does not take it" ;;
        *) bad "not signed with the release key" ;;
        esac
    else
        skip "no Java: the signature is not checked"
    fi
    finish
    exit
fi

apk=Miniphant-$v.apk
[ -f "$dir/$apk" ] || apk=Miniphant-$v-debug-signed.apk
expected="Miniphant-$v.dmg $apk Miniphant-$v.ipa Miniphant-$v-linux-x86_64.flatpak Miniphant-$v-linux-arm64.flatpak
miniphant-hub-$v-macos-arm64.tar.gz miniphant-hub-$v-linux-x86_64.tar.gz miniphant-hub-$v-linux-arm64.tar.gz
miniphant-$v.tar.gz install.sh miniphant.rb miniphant-app.rb SHA256SUMS"

echo "Files"
for f in $expected; do
    if [ -f "$dir/$f" ]; then
        ok "$f"
    elif $partial; then
        skip "$f is missing (partial)"
    else
        bad "$f is missing"
    fi
done
for f in "$dir"/* "$dir"/.[!.]*; do
    [ -e "$f" ] || continue
    case " $(echo "$expected" | tr '\n' ' ') " in
    *" $(basename "$f") "*) ;;
    *) bad "$(basename "$f") does not belong in a release" ;;
    esac
done
has() { [ -f "$dir/$1" ]; }

if has SHA256SUMS; then
    echo "SHA256SUMS"
    listed=$(sed 's/^[0-9a-f]\{64\}  //' "$dir/SHA256SUMS" | sort)
    present=$(for f in "$dir"/*; do [ "$f" = "$dir/SHA256SUMS" ] || basename "$f"; done | sort)
    [ "$listed" = "$present" ] && ok "lists every file" ||
        bad "lists $(echo "$listed" | tr '\n' ' ')but the directory has $(echo "$present" | tr '\n' ' ')"
    while read -r sum name; do
        [ -f "$dir/$name" ] || continue
        [ "$(sha256 "$dir/$name")" = "$sum" ] && ok "$name" || bad "$name does not match its checksum"
    done <"$dir/SHA256SUMS"
fi

dmg_authority=
if has "Miniphant-$v.dmg"; then
    echo "Disk image"
    dmg=$dir/Miniphant-$v.dmg
    if [ "$(uname -s)" != Darwin ]; then
        skip "the disk image is checked on macOS"
    else
        hdiutil verify -quiet "$dmg" && ok "image checksum" || bad "hdiutil verify"
        mkdir "$work/mnt"
        if hdiutil attach -quiet -nobrowse -readonly -noautoopen -mountpoint "$work/mnt" "$dmg"; then
            mounted=$work/mnt
            app=$mounted/Miniphant.app
            [ -L "$mounted/Applications" ] && ok "Applications link" || bad "no Applications link"
            got=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist" 2>/dev/null || true)
            [ "$got" = "$v" ] && ok "app version $got" || bad "app version is '$got', not $v"
            # Under these macOS knows the app that is installed already. An identifier
            # that ends in .app would make applications of the folders named after it.
            for known in CFBundleIdentifier=dev.miniphant.Miniphant CFBundleName=Miniphant \
                CFBundleURLTypes:0:CFBundleURLSchemes:0=mphant; do
                got=$(/usr/libexec/PlistBuddy -c "Print :${known%%=*}" "$app/Contents/Info.plist" 2>/dev/null || true)
                [ "$got" = "${known#*=}" ] && ok "${known%%=*} $got" || bad "${known%%=*} is '$got', not ${known#*=}"
            done
            got=$(codesign -dv "$app" 2>&1 | sed -n 's/^Identifier=//p')
            [ "$got" = dev.miniphant.Miniphant ] && ok "signed as $got" || bad "signed as '$got', not dev.miniphant.Miniphant"
            codesign --verify --strict --deep "$app" 2>/dev/null && ok "app signature" || bad "codesign --verify --strict --deep"
            for code in "$app" "$app/Contents/Helpers/mphd" "$app/Contents/Helpers/mph"; do
                codesign -dv "$code" 2>&1 | grep -q '^CodeDirectory.*flags=.*runtime' &&
                    ok "hardened runtime: ${code#"$mounted"/}" || bad "no hardened runtime: ${code#"$mounted"/}"
            done
            ents=$(codesign -d --entitlements - --xml "$app" 2>/dev/null || true)
            echo "$ents" | grep -q com.apple.security && bad "the app has entitlements it does not need" ||
                ok "no entitlements"
            echo "$ents" | grep -q get-task-allow && bad "get-task-allow would block notarization" || true
            dmg_authority=$(codesign -dvv "$app" 2>&1 | sed -n 's/^Authority=//p' | head -n 1)
            case $dmg_authority in
            "Developer ID Application:"*)
                ok "signed by $dmg_authority"
                xcrun stapler validate -q "$app" && ok "app ticket stapled" || bad "no ticket stapled to the app"
                spctl --assess --type execute "$app" 2>/dev/null && ok "Gatekeeper accepts the app" ||
                    bad "spctl rejects the app"
                xcrun stapler validate -q "$dmg" && ok "image ticket stapled" || bad "no ticket stapled to the image"
                spctl --assess --type open --context context:primary-signature "$dmg" 2>/dev/null &&
                    ok "Gatekeeper accepts the image" || bad "spctl rejects the image"
                ;;
            "") skip "ad-hoc signed: not notarized, Gatekeeper asks the user (docs/releasing.md)" ;;
            *)
                ok "signed by $dmg_authority"
                # What macOS keeps the user's permissions under. A hash of
                # the code instead would make every version another app.
                codesign -d -r- "$app" 2>&1 | grep -q 'certificate leaf = H' &&
                    ok "the next version is the same app to macOS" || bad "macOS would ask for every permission again"
                skip "not notarized, Gatekeeper asks the user (docs/releasing.md)"
                ;;
            esac
            hdiutil detach -quiet "$mounted" && mounted=
        else
            bad "the image does not attach"
        fi
    fi
fi

# hub <platform> <file pattern for `file`>
hub() {
    name=miniphant-hub-$v-$1
    has "$name.tar.gz" || return 0
    echo "Hub archive $1"
    # By bytes, whatever the locale says of capitals.
    entries=$(tar -tzf "$dir/$name.tar.gz" | sed 's|/$||' | LC_ALL=C sort | tr '\n' ' ')
    [ "$entries" = "$name $name/LICENSE $name/README.md $name/THIRD_PARTY_NOTICES.txt $name/mph $name/mphd " ] &&
        ok "holds mphd, mph, LICENSE, README.md, THIRD_PARTY_NOTICES.txt" || bad "holds $entries"
    tar -xzf "$dir/$name.tar.gz" -C "$work"
    grep -q '^rustls [0-9]' "$work/$name/THIRD_PARTY_NOTICES.txt" 2>/dev/null && ok "notices of the crates" ||
        bad "the notices do not name rustls"
    for b in mphd mph; do
        file "$work/$name/$b" | grep -q "$2" && ok "$b is $2" || bad "$b: $(file -b "$work/$name/$b")"
    done
    case $1 in
    linux-*)
        # The programs run on glibc 2.28 and later (cargo zigbuild's target).
        glibc=$(grep -aoh 'GLIBC_2\.[0-9]*' "$work/$name/mphd" "$work/$name/mph" |
            awk -F. '$2 > m { m = $2 } END { print m + 0 }')
        [ "$glibc" -le 28 ] && ok "needs glibc 2.$glibc" || bad "needs glibc 2.$glibc, above 2.28"
        ;;
    macos-*)
        if [ "$(uname -s)" = Darwin ]; then
            codesign --verify --strict "$work/$name/mphd" "$work/$name/mph" && ok "signatures" ||
                bad "codesign --verify"
            if [ -n "$dmg_authority" ]; then
                for b in mphd mph; do
                    codesign -dvv "$work/$name/$b" 2>&1 | grep -qF "Authority=$dmg_authority" &&
                        ok "$b signed like the app" || bad "$b is not signed by $dmg_authority"
                done
            fi
        fi
        ;;
    esac
}
# Linux's `file` says "arm64 executable", that of macOS "executable arm64".
hub macos-arm64 'Mach-O 64-bit.*arm64'
hub linux-x86_64 'ELF 64-bit LSB.*x86-64'
hub linux-arm64 'ELF 64-bit LSB.*aarch64'

if has "$apk"; then
    echo "APK"
    sdk=${ANDROID_HOME:-}
    if [ -z "$sdk" ]; then
        for c in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" /opt/homebrew/share/android-commandlinetools; do
            [ -d "$c/build-tools" ] && sdk=$c && break
        done
    fi
    # shellcheck disable=SC2012 # version-sorted, and the names are plain
    tools=$(ls -d "${sdk:-/nonexistent}"/build-tools/* 2>/dev/null | sort -V | tail -n 1)
    unzip -l "$dir/$apk" >"$work/apk.txt"
    for abi in arm64-v8a x86_64; do
        grep -q "lib/$abi/libmphant_ffi.so" "$work/apk.txt" && ok "client core for $abi" ||
            bad "no lib/$abi/libmphant_ffi.so"
    done
    if [ -n "$tools" ] && [ -x "$tools/apksigner" ] && java -version >/dev/null 2>&1; then
        certs=$("$tools/apksigner" verify --print-certs "$dir/$apk" 2>&1) && ok "apksigner verify" ||
            bad "apksigner verify: $certs"
        debug=false
        echo "$certs" | grep -q 'CN=Android Debug' && debug=true
        name=$("$tools/aapt2" dump badging "$dir/$apk" | sed -n "s/.*versionName='\([^']*\)'.*/\1/p")
        if $debug; then
            [ "$apk" = "Miniphant-$v-debug-signed.apk" ] && [ "$name" = "$v-debug-signed" ] &&
                ok "debug-signed, and named and versioned so ($name)" ||
                bad "debug-signed, but named $apk with version $name"
        else
            [ "$apk" = "Miniphant-$v.apk" ] && [ "$name" = "$v" ] &&
                ok "release-signed, version $name" || bad "release-signed, but named $apk with version $name"
        fi
    else
        skip "no Android build tools or Java: the signature is not checked"
    fi
fi

if has "Miniphant-$v.ipa"; then
    echo "iPhone and iPad app"
    unzip -q "$dir/Miniphant-$v.ipa" -d "$work/ipa"
    app=$work/ipa/Payload/Miniphant.app
    [ "$(cd "$work/ipa" && echo ./* ./*/*)" = "./Payload ./Payload/Miniphant.app" ] && ok "Payload/Miniphant.app" ||
        bad "has something else than Payload/Miniphant.app"
    # In the order of the keys, as JSON; python3 reads a property list on Linux, too.
    plist() {
        python3 - "$app/Info.plist" "$@" <<'PY'
import json, plistlib, sys
with open(sys.argv[1], "rb") as file:
    info = plistlib.load(file)
print(" ".join(json.dumps(info.get(key), separators=(",", ":")) for key in sys.argv[2:]))
PY
    }
    plist_is() { # <key> <its value as JSON>
        got=$(plist "$1" 2>/dev/null || true)
        [ "$got" = "$2" ] && ok "$1 $got" || bad "$1 is $got, not $2"
    }
    plist_is CFBundleIdentifier '"dev.miniphant.ios"'
    plist_is CFBundleShortVersionString "\"$v\""
    # site/build.sh tells AltStore so for every version.
    plist_is CFBundleVersion '"1"'
    plist_is MinimumOSVersion '"17.0"'
    plist_is UIDeviceFamily '[1,2]'
    plist_is CFBundleSupportedPlatforms '["iPhoneOS"]'
    file "$app/Miniphant" | grep -q 'Mach-O 64-bit.*arm64' && ok "for devices" ||
        bad "Miniphant: $(file -b "$app/Miniphant")"
    [ ! -e "$app/_CodeSignature" ] && [ ! -e "$app/embedded.mobileprovision" ] && ok "no signature" ||
        bad "signed, which only one developer's devices would take"
    # AltStore refuses an app that asks for something its source does not name.
    python3 - "$app/Info.plist" "$repo/site/altstore.json" <<'PY' && ok "AltStore is told what it asks for" ||
import json, plistlib, sys
with open(sys.argv[1], "rb") as file:
    asks = {key: value for key, value in plistlib.load(file).items() if key.endswith("UsageDescription")}
with open(sys.argv[2]) as file:
    told = json.load(file)["apps"][0]["appPermissions"]["privacy"]
sys.exit(asks != told)
PY
        bad "site/altstore.json names other permissions than the app's"
fi

for arch in x86_64 arm64; do
    f=Miniphant-$v-linux-$arch.flatpak
    has "$f" || continue
    echo "Flatpak $arch"
    size=$(wc -c <"$dir/$f")
    [ "$size" -gt 1000000 ] && ok "$((size / 1000000)) MB" || bad "$f is only $size bytes"
done

if has "miniphant-$v.tar.gz"; then
    echo "Source"
    first=$(tar -tzf "$dir/miniphant-$v.tar.gz" | head -n 1)
    [ "$first" = "miniphant-$v/" ] && ok "one directory, miniphant-$v" || bad "starts with $first"
    tar -tzf "$dir/miniphant-$v.tar.gz" | grep -qx "miniphant-$v/crates/mphantd/Cargo.toml" &&
        ok "has the hub's crate" || bad "has no crates/mphantd"
fi

if has miniphant.rb; then
    echo "Formula"
    ruby -c "$dir/miniphant.rb" >/dev/null 2>&1 && ok "Ruby syntax" || bad "ruby -c miniphant.rb"
    grep -q "url \"https://github.com/shohei81/miniphant/releases/download/v$v/miniphant-$v.tar.gz\"" "$dir/miniphant.rb" &&
        ok "url" || bad "url is not the release's miniphant-$v.tar.gz"
    if has "miniphant-$v.tar.gz"; then
        grep -q "sha256 \"$(sha256 "$dir/miniphant-$v.tar.gz")\"" "$dir/miniphant.rb" && ok "sha256" ||
            bad "sha256 is not the source archive's"
    fi
fi

if has miniphant-app.rb; then
    echo "Cask"
    ruby -c "$dir/miniphant-app.rb" >/dev/null 2>&1 && ok "Ruby syntax" || bad "ruby -c miniphant-app.rb"
    grep -q "^  version \"$v\"" "$dir/miniphant-app.rb" && ok "version" || bad "version is not $v"
    if has "Miniphant-$v.dmg"; then
        grep -q "sha256 \"$(sha256 "$dir/Miniphant-$v.dmg")\"" "$dir/miniphant-app.rb" && ok "sha256" ||
            bad "sha256 is not the disk image's"
    fi
    case $dmg_authority in
    "Developer ID Application:"*)
        grep -q 'not signed by a known developer' "$dir/miniphant-app.rb" &&
            bad "the app is notarized, but the cask's caveats still say it is not signed" || true
        ;;
    esac
fi

if has install.sh; then
    echo "Installer"
    cmp -s "$dir/install.sh" "$repo/packaging/install.sh" && ok "is packaging/install.sh" ||
        bad "differs from packaging/install.sh"
    sh -n "$dir/install.sh" && ok "sh -n" || bad "sh -n install.sh"
fi

finish
