#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
icons=$(mktemp -d)/OCE.iconset
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    suffix=""
    if [ "$scale" = 2 ]; then suffix="@2x"; fi
    rsvg-convert -w "$((size*scale))" -h "$((size*scale))" assets/oce.svg -o "$icons/icon_${size}x${size}${suffix}.png"
  done
done
iconutil -c icns "$icons" -o assets/OCE.icns
rsvg-convert -w 192 -h 192 assets/oce.svg -o assets/oce.png
