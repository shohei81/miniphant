#!/bin/sh
# Builds every file of a release on an Apple silicon Mac, checks them, and
# stops before anything leaves the machine:
#
#   packaging/release-all.sh [--dry-run] <version>
#
# 1. Checks: a clean tree on the commit to release, the version in every
#    file that carries it, no tag for it yet, the tools the builds need,
#    then `just check`.
# 2. Builds into dist/<version> (MPH_RELEASE_OUT to change it):
#    - Miniphant-<v>.dmg and miniphant-hub-<v>-macos-arm64.tar.gz
#      (packaging/macos/release.sh; signed and notarized when its
#      variables are set);
#    - Miniphant-<v>.apk, or Miniphant-<v>-debug-signed.apk without a
#      release key (android/app/build.gradle.kts says where it looks);
#    - Miniphant-<v>.ipa, without a signature (packaging/ios/release.sh);
#    - Miniphant-<v>-linux-{x86_64,arm64}.flatpak, in Docker;
#    - miniphant-hub-<v>-linux-{x86_64,arm64}.tar.gz, with cargo zigbuild
#      against glibc 2.28;
#    - miniphant-<v>.tar.gz (the source), install.sh, the Homebrew formula
#      and cask filled in, and SHA256SUMS.
# 3. Checks the files (packaging/verify-release.sh) and prints the commands
#    that tag and publish them. It runs none of them.
#
# --dry-run runs the checks of 1 (reporting what would stop a release
# rather than stopping) and `just check`, skips the heavy builds, makes the
# cheap files, and checks what is in the directory, reusing a disk image,
# APK, Flatpak or archive of this version already there. docs/releasing.md
# has the whole procedure.
set -eu

usage() {
    echo "usage: packaging/release-all.sh [--dry-run] <version>" >&2
    exit 2
}
dry=false
case ${1:-} in
--dry-run)
    dry=true
    shift
    ;;
-*) usage ;;
esac
[ $# -eq 1 ] || usage
version=${1#v}
tag=v$version

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
# Before cd. A relative CARGO_TARGET_DIR is the directory this script was
# started from; cargo zigbuild and the Mac and Android builds each change
# directory, and the Linux hub archives are copied from this path.
# shellcheck source=../scripts/cargo-target.sh
# shellcheck disable=SC1091
. "$repo/scripts/cargo-target.sh"
cd "$repo"
out=${MPH_RELEASE_OUT:-$repo/dist/$version}

step() { printf '\n==> %s\n' "$*"; }
problems=
problem() {
    problems="$problems
  - $*"
}
note() { echo "  $*"; }

step "Checking the tree, the version and the tools"
echo "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' ||
    problem "$version is not a version like 1.2.3 or 1.2.3-rc.1"
[ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || problem "this builds on an Apple silicon Mac only"

[ -z "$(git status --porcelain)" ] || problem "the tree has uncommitted changes (git status)"
commit=$(git rev-parse --short HEAD)
note "releasing $commit on $(git rev-parse --abbrev-ref HEAD)"
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    problem "the tag $tag exists here already"
elif git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null 2>&1; then
    problem "the tag $tag exists on origin already"
fi

# want <file> <what the line looks like with the version in it>
want() {
    grep -qF "$2" "$1" || problem "$1 has no $2 (docs/releasing.md lists the version bump)"
}
want Cargo.toml "version = \"$version\""
want linux/Cargo.toml "version = \"$version\""
want ios/project.yml "MARKETING_VERSION: \"$version\""
want linux/data/dev.miniphant.Miniphant.metainfo.xml "<release version=\"$version\""
want site/index.html "/releases/download/$tag/Miniphant-$version.dmg"
want site/ja/index.html "/releases/download/$tag/Miniphant-$version.dmg"

need() {
    command -v "$1" >/dev/null || problem "$1 not found: $2"
}
need just "brew install just"
need git ""
need python3 "xcode-select --install"
need ruby "macOS has one"
need cargo "https://rustup.rs"
need rustup "https://rustup.rs"
need cargo-ndk "cargo install --locked cargo-ndk"
need cargo-zigbuild "cargo install --locked cargo-zigbuild"
need zig "https://ziglang.org/download"
need docker "Docker Desktop"
need xcodegen "brew install xcodegen"
xcrun --sdk iphoneos --show-sdk-path >/dev/null 2>&1 ||
    problem "no iOS SDK: Xcode, not the Command Line Tools alone (GitHub builds a release without it)"
if command -v docker >/dev/null && ! docker info >/dev/null 2>&1; then
    problem "Docker is installed but not running"
fi
installed=$(rustup target list --installed 2>/dev/null || true)
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-linux-android x86_64-linux-android; do
    echo "$installed" | grep -qx "$t" || problem "rustup target add $t"
done
# Gradle runs on a JDK 17 or later; macOS's /usr/bin/java is a stub without one.
if [ -z "${JAVA_HOME:-}" ] && ! java -version >/dev/null 2>&1; then
    for jdk in /opt/homebrew/opt/openjdk@21 /opt/homebrew/opt/openjdk@17 /opt/homebrew/opt/openjdk; do
        [ -x "$jdk/bin/java" ] && JAVA_HOME=$jdk && export JAVA_HOME && break
    done
fi
if [ -n "${JAVA_HOME:-}" ]; then "$JAVA_HOME/bin/java" -version >/dev/null 2>&1; else java -version >/dev/null 2>&1; fi ||
    problem "no JDK: brew install openjdk@21, or set JAVA_HOME"
sdk=${ANDROID_HOME:-}
if [ -z "$sdk" ]; then
    for c in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" /opt/homebrew/share/android-commandlinetools; do
        [ -d "$c/ndk" ] && sdk=$c && break
    done
fi
# shellcheck disable=SC2012 # version-sorted, and the names are plain
build_tools=$(ls -d "${sdk:-/nonexistent}"/build-tools/* 2>/dev/null | sort -V | tail -n 1)
[ -n "$sdk" ] && [ -d "$sdk/ndk" ] || problem "no Android SDK with an NDK: set ANDROID_HOME (android/build-rust.sh)"
[ -n "$build_tools" ] && [ -x "$build_tools/aapt2" ] && [ -x "$build_tools/apksigner" ] ||
    problem "no Android build tools: sdkmanager \"build-tools;<version>\""

# What the files will be signed with.
if [ -n "${MPH_SIGN_IDENTITY:-}" ]; then
    if [ -n "${MPH_NOTARY_PROFILE:-}${MPH_NOTARY_APPLE_ID:-}" ]; then
        note "Mac: Developer ID ($MPH_SIGN_IDENTITY), notarized"
    else
        case $MPH_SIGN_IDENTITY in
        "Developer ID Application:"*)
            problem "MPH_SIGN_IDENTITY without MPH_NOTARY_PROFILE: the app would be signed but not notarized"
            ;;
        *) note "Mac: signed with our own certificate ($MPH_SIGN_IDENTITY), not notarized" ;;
        esac
    fi
else
    note "Mac: ad-hoc signed, not notarized (no MPH_SIGN_IDENTITY)"
fi
keystore=${MPH_ANDROID_KEYSTORE:-$(sed -n 's/^MPH_ANDROID_KEYSTORE *= *//p' "$HOME/.gradle/gradle.properties" 2>/dev/null || true)}
if [ -n "$keystore" ]; then
    note "Android: release key $keystore"
    apk=Miniphant-$version.apk
else
    note "Android: debug-signed (no MPH_ANDROID_KEYSTORE in the environment or ~/.gradle/gradle.properties)"
    apk=Miniphant-$version-debug-signed.apk
fi

if [ -n "$problems" ]; then
    if $dry; then
        echo "  A release would stop here:$problems"
    else
        echo "release-all.sh: cannot release $version:$problems" >&2
        exit 1
    fi
else
    note "nothing in the way"
fi

step "just check"
# The marks of a Miniphant terminal would reach the tests that start their own.
env -u MPHANT_SESSION -u MPHANT_TERMINAL_SOCKET just check

if $dry; then
    mkdir -p "$out"
else
    rm -rf "$out"
    mkdir -p "$out"
fi

# heavy <file> <what builds it>: true when the build is to run.
heavy() {
    if ! $dry; then
        return 0
    fi
    if [ -f "$out/$1" ]; then
        note "dry run: keeping the $1 already in $out"
    else
        note "dry run: skipped $1 ($2)"
    fi
    return 1
}

step "Mac app and hub"
if heavy "Miniphant-$version.dmg" "packaging/macos/release.sh"; then
    MPH_VERSION=$tag MPH_OUT=$out packaging/macos/release.sh
fi

step "Linux hub"
if heavy "miniphant-hub-$version-linux-x86_64.tar.gz" "cargo zigbuild"; then
    # rustup's cargo, which has the Linux targets, rather than another one
    # earlier on PATH (Homebrew's rust, say).
    toolchain=$(dirname "$(rustup which cargo)")
    for arch in x86_64 arm64; do
        triple=$arch-unknown-linux-gnu
        [ "$arch" = arm64 ] && triple=aarch64-unknown-linux-gnu
        PATH="$toolchain:$PATH" cargo zigbuild --release --locked -p mphantd -p mphant --target "$triple.2.28"
        # cargo_target is set by scripts/cargo-target.sh.
        # shellcheck disable=SC2154
        packaging/pack-hub.sh "$version" "linux-$arch" "$cargo_target/$triple/release" "$out"
    done
fi

step "Android app"
if heavy "$apk" "android/build-rust.sh and ./gradlew assembleApkRelease bundlePlayRelease"; then
    # In a subshell: build-rust.sh changes directory and PATH. It reads the
    # CARGO_TARGET_DIR resolved above.
    (android/build-rust.sh)
    (cd android && MPH_VERSION=$tag ./gradlew --quiet assembleApkRelease bundlePlayRelease)
    built=android/app/build/outputs/apk/apk/release/app-apk-release.apk
    # The APK is named for its version, to which the build adds
    # -debug-signed when it had no release key.
    name=$("$build_tools/aapt2" dump badging "$built" | sed -n "s/.*versionName='\([^']*\)'.*/\1/p")
    cp "$built" "$out/Miniphant-$name.apk"
    # For Google Play, and no file of the release: beside its directory.
    play=$(dirname "$out")/Miniphant-$name.aab
    cp android/app/build/outputs/bundle/playRelease/app-play-release.aab "$play"
    packaging/verify-release.sh --play "$version" "$play"
fi

step "iPhone and iPad app"
if heavy "Miniphant-$version.ipa" "packaging/ios/release.sh"; then
    MPH_VERSION=$tag MPH_OUT=$out packaging/ios/release.sh
fi

step "Linux app"
for arch in x86_64 arm64; do
    if heavy "Miniphant-$version-linux-$arch.flatpak" "packaging/linux/flatpak-$arch.sh"; then
        MPH_VERSION=$tag "packaging/linux/flatpak-$arch.sh"
        mv "linux/target/Miniphant-$version-linux-$arch.flatpak" "$out/"
    fi
done

step "Source, installer, Homebrew"
git archive --format=tar.gz --prefix="miniphant-$version/" -o "$out/miniphant-$version.tar.gz" HEAD
cp packaging/install.sh "$out/install.sh"
packaging/homebrew/fill.sh "$version" "$out"

step "SHA256SUMS"
rm -f "$out/SHA256SUMS"
# Written under a name the glob leaves out, so the list does not list itself.
(cd "$out" && shasum -a 256 -- * >.SHA256SUMS && mv .SHA256SUMS SHA256SUMS)
cat "$out/SHA256SUMS"

step "Checking the files"
if $dry; then
    packaging/verify-release.sh --partial "$version" "$out"
else
    packaging/verify-release.sh "$version" "$out"
fi

prerelease=
case $version in *-*) prerelease=" --prerelease" ;; esac
relout=${out#"$repo"/}
step "Built Miniphant $version from $commit in $relout"
if $dry; then
    echo "This was a dry run: the heavy builds were skipped. Do not publish these files."
fi
cat <<EOF
Nothing has been tagged, pushed or published. To publish (docs/releasing.md):

  git push origin HEAD:main
  git tag -a $tag -m "Miniphant $version" $commit
  git push origin $tag
  gh release create $tag --verify-tag --title "Miniphant $version" --generate-notes$prerelease $relout/*

Add --prerelease to keep it a pre-release, as 0.1.x were.

Then the tap and the landing page:

  gh repo clone shohei81/homebrew-tap /tmp/homebrew-tap
  cp $relout/miniphant.rb /tmp/homebrew-tap/Formula/miniphant.rb
  cp $relout/miniphant-app.rb /tmp/homebrew-tap/Casks/miniphant-app.rb
  git -C /tmp/homebrew-tap commit -am "miniphant $version" && git -C /tmp/homebrew-tap push

  site/build.sh /tmp/miniphant-site
  git worktree add /tmp/miniphant-gh-pages gh-pages
  rsync -a --delete --exclude .git /tmp/miniphant-site/ /tmp/miniphant-gh-pages/
  git -C /tmp/miniphant-gh-pages add -A
  git -C /tmp/miniphant-gh-pages commit -m "Publish the landing page from site/ at $commit"
  git -C /tmp/miniphant-gh-pages push origin gh-pages
EOF
