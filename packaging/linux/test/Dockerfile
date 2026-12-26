# A Linux machine with systemd as its init, for trying install.sh and the
# hub as a systemd user service: a user with lingering on, so their service
# manager runs without a login, and python3 to serve the release.
FROM debian:trixie
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        systemd systemd-sysv dbus dbus-user-session libpam-systemd \
        curl ca-certificates git python3 procps \
    && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home --shell /bin/bash ann \
    && mkdir -p /var/lib/systemd/linger && touch /var/lib/systemd/linger/ann
# systemd-binfmt would clear the binary formats of the machine the
# container runs on, which a privileged container shares: Docker Desktop's
# emulation of other architectures would be gone for every container.
RUN systemctl mask systemd-binfmt.service proc-sys-fs-binfmt_misc.automount proc-sys-fs-binfmt_misc.mount
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
