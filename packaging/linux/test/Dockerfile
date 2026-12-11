# A Linux machine with systemd as its init, for trying install.sh and the
# hub as a systemd user service: a user with lingering on, so their
# service manager runs without a login, GNOME Keyring for the Secret
# Service vault, herdr for sessions, and scripted providers: a chat model
# with a stand-in mail app for bots, and a voice model for calls.
FROM debian:trixie
ARG TARGETARCH
ARG HERDR=v0.9.5
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        systemd systemd-sysv dbus dbus-user-session libpam-systemd \
        gnome-keyring libsecret-tools curl ca-certificates python3 procps tmux \
    && rm -rf /var/lib/apt/lists/*
RUN case $TARGETARCH in arm64) a=aarch64 ;; amd64) a=x86_64 ;; esac \
    && curl -fsSL -o /usr/local/bin/herdr "https://github.com/herdrdev/herdr/releases/download/$HERDR/herdr-linux-$a" \
    && chmod 755 /usr/local/bin/herdr
RUN useradd --create-home --shell /bin/bash ann \
    && mkdir -p /var/lib/systemd/linger && touch /var/lib/systemd/linger/ann
# systemd-binfmt would clear the binary formats of the machine the
# container runs on, which a privileged container shares: Docker Desktop's
# emulation of other architectures would be gone for every container.
RUN systemctl mask systemd-binfmt.service proc-sys-fs-binfmt_misc.automount proc-sys-fs-binfmt_misc.mount
COPY --chmod=755 provider.py /usr/local/bin/scripted-provider
COPY --chmod=755 voice-provider.py /usr/local/bin/scripted-voice
COPY --chmod=755 mail-mcp.py /usr/local/bin/mail-mcp
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
