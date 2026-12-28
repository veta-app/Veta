#!/usr/bin/env bash
# Regenerates crates/veta-gui/assets/phosphor-subset.ttf from the full
# Phosphor font (@phosphor-icons/web package, src/regular/Phosphor.ttf) with
# every codepoint listed in crates/veta-gui/src/platform/icon.rs, then adds
# Veta's own icons (scripts/icon_glyphs.py). Needs fonttools (pyftsubset).
#   scripts/icons.sh path/to/Phosphor.ttf
set -euo pipefail
full=$(realpath "$1")
cd "$(dirname "$0")/.."
out=crates/veta-gui/assets/phosphor-subset.ttf
codes=$(grep -o 'Icon::[A-Za-z]* => 0x[0-9a-f]*' crates/veta-gui/src/platform/icon.rs | sed 's/.*0x/U+/' | sort -u | paste -sd, -)
# No ligatures: icons are written by codepoint.
pyftsubset "$full" --unicodes="$codes" --layout-features= --output-file="$out"
python3 scripts/icon_glyphs.py "$out" "$full"
ls -l "$out"
