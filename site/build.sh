#!/bin/sh
# Assembles the landing page into one directory: `site/build.sh <out>`.
# Needs ImageMagick (`magick`) and qrencode. The result is what the gh-pages branch holds,
# with the installer beside the page.
#
# The pictures are the README's, in docs/images. Those carry a drop shadow cut
# off at the picture's edge, which shows as a grey box on a page; here each
# window is cut out along its own rounded edge, keeping only its hairline.
set -eu

out=${1:?usage: site/build.sh <output directory>}
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")

mkdir -p "$out/images"
cp "$here/index.html" "$here/style.css" "$here/og.png" "$out/"
cp "$root/design/icon/rounded.png" "$out/icon.png"
# The installer, at https://shohei81.github.io/miniphant/install.sh.
cp "$root/packaging/install.sh" "$out/install.sh"
# A QR code for the APK, from its address on the page.
apk=$(sed -n 's/.*href="\(https:[^"]*\.apk\)".*/\1/p' "$here/index.html" | head -n 1)
qrencode -t SVG -m 2 --svg-path -o "$out/apk-qr.svg" "$apk"
: >"$out/.nojekyll"

# cut <name> <crop geometry> <rounded rectangle>…: keeps what lies inside the
# rectangles (x0,y0 x1,y1 radius, in the picture's pixels) and crops to them.
cut() {
  name=$1 crop=$2
  shift 2
  draw=
  for rect in "$@"; do
    draw="$draw roundrectangle $rect"
  done
  src="$root/docs/images/$name.webp"
  magick "$src" \
    \( +clone -alpha extract \
    \( +clone -fill black -colorize 100 -fill white -draw "$draw" \) \
    -compose multiply -composite \) \
    -alpha off -compose copy-opacity -composite \
    -crop "$crop" +repage -quality 90 "$out/images/$name.webp"
}

# A Mac window: 1440 × 900 at 1, 40 px in, so its hairline runs from 39 to
# 1481 across and 39 to 941 down.
for name in chat-light chat-dark inbox inbox-dark sessions sessions-dark settings settings-dark; do
  cut "$name" 1442x902+39+39 "39,39 1480,940 13,13"
done

# Four phones, 412 × 892 at 1, 40 px in and 60 px apart.
for name in phone phone-dark; do
  cut "$name" 1830x896+39+39 \
    "39,39 452,932 35,35" "511,39 924,932 35,35" \
    "983,39 1396,932 35,35" "1455,39 1868,932 35,35"
done
