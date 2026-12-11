# The build and test environment for the hub, the CLI and the Linux app:
# Debian 13 with Rust, GTK 4, libadwaita, VTE, PulseAudio's client library,
# and a virtual display with the tools that drive and photograph the app.
# The x86_64 cross toolchain builds the hub and CLI for x86_64 on an arm64
# machine, whose emulator cannot run rustc itself.
FROM rust:1-trixie
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev libpulse-dev \
        xvfb xauth xdotool x11-utils imagemagick dbus dbus-x11 at-spi2-core \
        python3-pyatspi gir1.2-atspi-2.0 gnome-keyring libsecret-tools \
        pulseaudio-utils pulseaudio fonts-cantarell fonts-dejavu-core weston \
        adwaita-icon-theme dconf-gsettings-backend gsettings-desktop-schemas \
        gcc-x86-64-linux-gnu libc6-dev-amd64-cross \
    && rm -rf /var/lib/apt/lists/*
RUN rustup component add clippy && rustup target add x86_64-unknown-linux-gnu
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc \
    QEMU_LD_PREFIX=/usr/x86_64-linux-gnu
# Flatpak, to build the app's Flatpak and run it in the same session: the
# portals that a sandboxed app reaches its notifications and secrets
# through, and the session helper behind `flatpak-spawn --host`. Symbola
# has the symbols coding agents draw that DejaVu lacks, such as ⏵.
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        flatpak flatpak-builder elfutils xdg-desktop-portal xdg-desktop-portal-gtk fonts-symbola \
    && rm -rf /var/lib/apt/lists/*
