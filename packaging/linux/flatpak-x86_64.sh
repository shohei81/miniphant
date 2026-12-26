#!/bin/sh
# Builds the Linux app's x86_64 Flatpak on an arm64 machine with Docker,
# whose x86_64 emulator cannot run rustc:
#
#   packaging/linux/flatpak-x86_64.sh
#
# In an arm64 container from linux/test/Dockerfile (privileged, so that
# flatpak-builder can sandbox its builds):
#
# 1. VTE is built by flatpak-builder --arch=x86_64 with the x86_64 GNOME
#    SDK's own compiler, under emulation (slow, then cached).
# 2. The app is cross-compiled natively for x86_64-unknown-linux-gnu, linked
#    against the x86_64 SDK's libraries and that VTE as a sysroot.
# 3. flatpak-builder --arch=x86_64 builds dev.miniphant.Miniphant.yml with
#    its miniphant module replaced by one that installs the binary from 2.
#
# Leaves linux/target/Miniphant-<version>-linux-x86_64.flatpak. The
# runtimes stay in the volume miniphant-flatpak-x86_64 and the crates in
# miniphant-cargo; MPH_VERSION (the tag) sets the version in the name.
set -eu

if [ "${1:-}" != --inside ]; then
    root=$(cd "$(dirname "$0")/../.." && pwd)
    docker build -q -t miniphant-linux-test "$root/linux/test" >/dev/null
    # The host's CARGO_TARGET_DIR is not forwarded. The build below sets an
    # absolute target directory on the container's own filesystem: rustc
    # maps its files, which fails with SIGBUS on a directory Docker Desktop
    # shares from the Mac.
    exec docker run --rm --privileged --name miniphant-flatpak-x86_64 \
        -v "$root:/src" -v miniphant-flatpak-x86_64:/root/.local/share/flatpak \
        -v miniphant-cargo:/usr/local/cargo/registry -w /src \
        -e MPH_VERSION="${MPH_VERSION:-}" \
        miniphant-linux-test sh packaging/linux/flatpak-x86_64.sh --inside
fi

manifest=linux/dev.miniphant.Miniphant.yml
work=$PWD/linux/target/flatpak-x86_64
target=x86_64-unknown-linux-gnu
runtime=$(sed -n 's/^runtime-version: "\(.*\)"$/\1/p' "$manifest")
version=${MPH_VERSION:-$(sed -n 's/^version = "\(.*\)"$/\1/p' linux/Cargo.toml)}
version=${version#v}

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user --noninteractive -y --arch=x86_64 flathub \
    "org.gnome.Sdk//$runtime" "org.gnome.Platform//$runtime"

# The manifest without the Rust SDK extension, and with a miniphant module
# that installs what is in $work/app.
mkdir -p "$work/app"
cp linux/vte.yml "$work/"
{
    sed -e '/^sdk-extensions:/,/^command:/{/^command:/!d;}' -e '/^  - name: miniphant$/,$d' "$manifest"
    cat <<'EOF'
  - name: miniphant
    buildsystem: simple
    build-commands:
      - install -Dm755 miniphant -t /app/bin
      - install -Dm644 dev.miniphant.Miniphant.desktop -t /app/share/applications
      - install -Dm644 dev.miniphant.Miniphant.metainfo.xml -t /app/share/metainfo
      - install -Dm644 dev.miniphant.Miniphant.png -t /app/share/icons/hicolor/512x512/apps
      - install -Dm644 LICENSE THIRD_PARTY_NOTICES.txt -t /app/share/licenses/dev.miniphant.Miniphant
    sources:
      - type: dir
        path: app
EOF
} >"$work/dev.miniphant.Miniphant.yml"

builder() {
    flatpak-builder --arch=x86_64 --disable-rofiles-fuse --force-clean \
        --state-dir="$work/state" "$@" "$work/build" "$work/dev.miniphant.Miniphant.yml"
}

# 1. Everything before the app, VTE in $work/build/files (/app).
builder --stop-at=miniphant

# 2. The app, against the x86_64 SDK (/usr) and that /app.
# A bind mount, not a symbolic link: ld looks for the files that the SDK's
# linker scripts (libc.so, libm.so) name in the sysroot only when the
# script's real path is in it.
sysroot=/root/sysroot
mkdir -p "$sysroot/usr"
mountpoint -q "$sysroot/usr" ||
    mount --bind "$(flatpak info --user --arch=x86_64 --show-location "org.gnome.Sdk//$runtime")/files" "$sysroot/usr"
ln -sfn usr/lib64 "$sysroot/lib64"
ln -sfn "$work/build/files" "$sysroot/app"
lib=$sysroot/usr/lib/x86_64-linux-gnu
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR="$sysroot" \
    PKG_CONFIG_LIBDIR="$lib/pkgconfig:$sysroot/usr/share/pkgconfig:$sysroot/app/lib/pkgconfig" \
    CFLAGS_x86_64_unknown_linux_gnu="--sysroot=$sysroot" \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=--sysroot=$sysroot -C link-arg=-Wl,-rpath-link,$lib:$sysroot/app/lib"
# Absolute, and not the host's CARGO_TARGET_DIR: rustc maps its files, which
# fails with SIGBUS on a directory Docker Desktop shares from the Mac.
export CARGO_TARGET_DIR=/root/target
cargo build --release --locked --manifest-path linux/Cargo.toml --target "$target"
cp "$CARGO_TARGET_DIR/$target/release/miniphant" linux/data/dev.miniphant.Miniphant.desktop \
    linux/data/dev.miniphant.Miniphant.metainfo.xml linux/data/dev.miniphant.Miniphant.png \
    LICENSE packaging/linux/THIRD_PARTY_NOTICES.txt "$work/app/"
packaging/notices.py linux x86_64 >>"$work/app/THIRD_PARTY_NOTICES.txt"

# 3. The Flatpak, VTE from flatpak-builder's cache.
builder --repo="$work/repo"
bundle=linux/target/Miniphant-$version-linux-x86_64.flatpak
flatpak build-bundle --arch=x86_64 --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    "$work/repo" "$bundle" dev.miniphant.Miniphant
echo "$bundle"
