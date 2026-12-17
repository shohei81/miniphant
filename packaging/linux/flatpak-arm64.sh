#!/bin/sh
# Builds the Linux app's arm64 Flatpak on an Apple silicon Mac with Docker:
#
#   packaging/linux/flatpak-arm64.sh
#
# In an arm64 container from linux/test/Dockerfile (privileged, so that
# flatpak-builder can sandbox its builds), flatpak-builder builds
# linux/dev.miniphant.Miniphant.yml as it is, as the release workflow does
# on an arm64 runner. Its build directories stay inside the container:
# rustc maps its files, which fails with SIGBUS on a directory Docker
# Desktop shares from the Mac.
#
# Leaves linux/target/Miniphant-<version>-linux-arm64.flatpak. The runtimes
# stay in the volume miniphant-flatpak-arm64 and flatpak-builder's cache in
# miniphant-flatpak-arm64-state; MPH_VERSION (the tag) sets the version in
# the name.
set -eu

if [ "${1:-}" != --inside ]; then
    root=$(cd "$(dirname "$0")/../.." && pwd)
    docker build -q -t miniphant-linux-test "$root/linux/test" >/dev/null
    # The host's CARGO_TARGET_DIR is not forwarded. flatpak-builder compiles
    # in this container, with its build directory on the flatpak-arm64 volume
    # rather than a directory Docker Desktop shares from the Mac.
    exec docker run --rm --privileged --platform linux/arm64 --name miniphant-flatpak-arm64 \
        -v "$root:/src" -v miniphant-flatpak-arm64:/root/.local/share/flatpak \
        -v miniphant-flatpak-arm64-state:/root/flatpak-arm64 -w /src \
        -e MPH_VERSION="${MPH_VERSION:-}" \
        miniphant-linux-test sh packaging/linux/flatpak-arm64.sh --inside
fi

manifest=linux/dev.miniphant.Miniphant.yml
work=/root/flatpak-arm64
version=${MPH_VERSION:-$(sed -n 's/^version = "\(.*\)"$/\1/p' linux/Cargo.toml)}
version=${version#v}

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse --force-clean \
    --state-dir="$work/state" --repo="$work/repo" "$work/build" "$manifest"
mkdir -p linux/target
bundle=linux/target/Miniphant-$version-linux-arm64.flatpak
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    "$work/repo" "$bundle" dev.miniphant.Miniphant
echo "$bundle"
