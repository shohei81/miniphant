#!/bin/sh
# Photographs every piece the app is made of (src/desk/gallery.rs) into
# linux/target/gallery, in the container.
set -eu
cd "$(dirname "$0")/.."
rm -rf target/gallery
GDK_SCALE=2 GALLERY=$PWD/target/gallery xvfb-run -a -s '-screen 0 2560x2400x24' \
    cargo test -q gallery -- --ignored
