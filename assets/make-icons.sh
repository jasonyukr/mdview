#!/bin/sh
# Rebuilds the .icns files from the SVGs. Needs macOS and rsvg-convert (brew install librsvg).
set -e
cd "$(dirname "$0")"
for n in icon document; do
  d=$(mktemp -d)/$n.iconset; mkdir "$d"
  for s in 16 32 128 256 512; do
    rsvg-convert -w $s -h $s $n.svg -o "$d/icon_${s}x$s.png"
    rsvg-convert -w $((s*2)) -h $((s*2)) $n.svg -o "$d/icon_${s}x$s@2x.png"
  done
  iconutil -c icns "$d" -o $n.icns; rm -r "$(dirname "$d")"
done
