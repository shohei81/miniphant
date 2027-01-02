#!/bin/sh
# Checks the Linux app: format, clippy and tests. On a computer with GTK
# 4.18, libadwaita 1.7, VTE and WebKitGTK, and a display or xvfb-run (one
# test starts GTK); or in the container that has them: container.sh.
set -eu

cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    cargo test --locked
else
    xvfb-run -a cargo test --locked
fi
