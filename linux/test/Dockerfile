# Debian 13 with what the Linux app needs, which linux/test/container.sh
# builds and runs; the whole file also builds the app's Flatpak.
FROM rust:1-slim-trixie AS app
# Rust, GTK 4, libadwaita and VTE, and a virtual display: enough to lint the
# app and to run its tests. The packages are listed in a file of their own,
# which the CI job installs from too.
COPY check-packages /tmp/
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive xargs apt-get install -y --no-install-recommends </tmp/check-packages \
    && rm -rf /var/lib/apt/lists/* /tmp/check-packages \
    && rustup component add clippy rustfmt
# What is built and downloaded goes to the volume at /target, and is kept
# small: no debug info, nothing for incremental builds.
ENV CARGO_HOME=/target/cargo CARGO_TARGET_DIR=/target \
    CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0

# The tools that drive and photograph the app, an input method to type
# Japanese with, and a sound server to hear what it plays.
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        ca-certificates curl file git procps python3 \
        libgtk-4-media-gstreamer gstreamer1.0-plugins-good gstreamer1.0-pulseaudio \
        xclip xdotool x11-utils imagemagick dbus dbus-x11 at-spi2-core \
        python3-pyatspi gir1.2-atspi-2.0 gnome-keyring libsecret-tools \
        pulseaudio-utils pulseaudio fonts-cantarell fonts-symbola \
        fonts-ipafont-gothic fcitx5 fcitx5-anthy fcitx5-frontend-gtk4 \
    && rm -rf /var/lib/apt/lists/*

# The x86_64 cross toolchain, which builds the hub and CLI for x86_64 on an
# arm64 machine, whose emulator cannot run rustc itself, and Flatpak, to
# build the app's bundle and run it in the same session: the portals that a
# sandboxed app reaches its notifications and secrets through, and the
# session helper behind `flatpak-spawn --host`.
FROM app
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        gcc-x86-64-linux-gnu libc6-dev-amd64-cross \
        flatpak flatpak-builder elfutils xdg-desktop-portal xdg-desktop-portal-gtk \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-unknown-linux-gnu
# The scripts of packaging/linux keep the registry in a volume of their own.
ENV CARGO_HOME=/usr/local/cargo \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc \
    QEMU_LD_PREFIX=/usr/x86_64-linux-gnu
