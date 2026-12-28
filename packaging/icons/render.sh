#!/usr/bin/env bash
# Makes the icon files used by the builds from the PNGs that veta.lua draws in
# Aseprite (16, 24, 32, 48 and 128 pixels). Run after changing those; the
# outputs are committed so builds don't need these tools.
# Needs ImageMagick (convert) and python3.
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp veta-16.png "$tmp/16.png"
cp veta-24.png "$tmp/24.png"
cp veta-32.png "$tmp/32.png"
cp veta-48.png "$tmp/48.png"
cp veta-128.png "$tmp/128.png"
convert veta-128.png -filter box -resize 64x64 "png32:$tmp/64.png"
# Larger ones keep the pixels sharp.
for size in 256 512 1024; do
    convert veta-128.png -filter point -resize "${size}x$size" "png32:$tmp/$size.png"
done
cp "$tmp/256.png" veta-256.png
cp "$tmp/512.png" veta-512.png
# Windows icon with the usual sizes.
convert "$tmp"/{16,24,32,48,64,128,256}.png veta.ico
# Raw RGBA for the window icon (iced takes pixels, not PNG).
convert "$tmp/64.png" -depth 8 rgba:veta-64.rgba
# macOS icon: an ICNS container of PNGs.
python3 - "$tmp" <<'PY'
import struct, sys
tmp = sys.argv[1]
chunks = b""
# The second row: 16, 32, 128 and 256 points on Retina screens.
for kind, size in [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024),
                   (b"ic11", 32), (b"ic12", 64), (b"ic13", 256), (b"ic14", 512)]:
    data = open(f"{tmp}/{size}.png", "rb").read()
    chunks += kind + struct.pack(">I", len(data) + 8) + data
open("veta.icns", "wb").write(b"icns" + struct.pack(">I", len(chunks) + 8) + chunks)
PY
ls -l veta.ico veta.icns veta-256.png veta-512.png veta-64.rgba
