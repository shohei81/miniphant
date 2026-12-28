#!/usr/bin/env bash
# Checks fastlane/metadata/android against what Google Play takes: the length of
# each text, and the kind and size of each picture
# (https://support.google.com/googleplay/android-developer/answer/9866151).
set -euo pipefail

python3 -B - "$(cd "$(dirname "$0")/.." && pwd)/fastlane/metadata/android" <<'PY'
import struct
import sys
from pathlib import Path

listings = Path(sys.argv[1])
wrong = []


def check(holds, what):
    print(f"{'ok' if holds else 'FAILED'} {what}")
    if not holds:
        wrong.append(what)


def png(file):
    """Width, height, bits of a channel, and whether it has an alpha channel."""
    head = file.read_bytes()[:26]
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        return 0, 0, 0, False
    width, height, bits, color = struct.unpack(">IIBB", head[16:26])
    return width, height, bits, color == 6


for listing in (listings / "en-US", listings / "ja-JP"):
    for name, most in (("title", 30), ("short_description", 80), ("full_description", 4000)):
        text = (listing / f"{name}.txt").read_text(encoding="utf-8").strip()
        check(0 < len(text) <= most, f"{listing.name}/{name}: {len(text)} of {most} characters")
    images = listing / "images"
    for name, size, alpha in (("icon", (512, 512), True), ("featureGraphic", (1024, 500), False)):
        file = images / f"{name}.png"
        width, height, bits, has_alpha = png(file)
        check((width, height) == size and bits == 8 and has_alpha == alpha,
              f"{listing.name}/{name}: {width} x {height}, {'with' if has_alpha else 'without'} alpha")
        check(name != "icon" or file.stat().st_size <= 1024 * 1024, f"{listing.name}/{name}: at most 1024 KB")
    shots = sorted((images / "phoneScreenshots").glob("*.png"))
    check(4 <= len(shots) <= 8, f"{listing.name}: {len(shots)} pictures of the phone, of 4 to 8")
    for file in shots:
        width, height, bits, has_alpha = png(file)
        # 9:16 with 1080 pixels or more is what Google asks of those it recommends.
        check(1080 <= width and height <= 3840 and width * 16 == height * 9 and bits == 8 and not has_alpha
              and file.stat().st_size <= 8_000_000,
              f"{listing.name}/{file.name}: {width} x {height}, {file.stat().st_size // 1000} KB")
sys.exit(bool(wrong))
PY
