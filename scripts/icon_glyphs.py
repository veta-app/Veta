#!/usr/bin/env python3
"""Adds Veta's own icons, drawn in Phosphor's style, to the icon subset.

Run by scripts/icons.sh after subsetting. Each icon is a list of strokes on
Phosphor's 256x256 grid (stroke width 16, round caps), with or without one of
Phosphor's own icons moved, scaled or mirrored under them, and gets a
private-use codepoint Phosphor leaves free. Needs fonttools.
    scripts/icon_glyphs.py crates/veta-gui/assets/phosphor-subset.ttf \
        path/to/Phosphor.ttf
"""

import math
import sys

from fontTools.pens.areaPen import AreaPen
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.recordingPen import DecomposingRecordingPen, RecordingPen
from fontTools.pens.reverseContourPen import ReverseContourPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

ARROW_DOWN = [(76, 44, 76, 212), (40, 176, 76, 212), (112, 176, 76, 212)]


def letter_a(top):
    return [
        (144, top + 68, 176, top),
        (208, top + 68, 176, top),
        (154, top + 47, 198, top + 47),
    ]


def letter_z(top):
    return [
        (150, top, 202, top),
        (202, top, 150, top + 68),
        (150, top + 68, 202, top + 68),
    ]


def box(x1, y1, x2, y2):
    return [(x1, y1, x2, y1), (x2, y1, x2, y2), (x2, y2, x1, y2), (x1, y2, x1, y1)]


def solid(x1, y1, x2, y2):
    """A box filled in, as strokes side by side."""
    fill = [(x, y1, x, y2) for x in range(x1, x2, 12)]
    return box(x1, y1, x2, y2) + fill


def flip(strokes):
    """Columns to rows: x and y swapped."""
    return [(y1, x1, y2, x2) for x1, y1, x2, y2 in strokes]


def moved(strokes, dx, dy):
    return [(x1 + dx, y1 + dy, x2 + dx, y2 + dy) for x1, y1, x2, y2 in strokes]


# Phosphor's have two bars and look like a pause and an equals sign.
BARS = [(32, 72), (108, 148), (184, 224)]
COLUMNS = [side for a, b in BARS for side in box(a, 36, b, 220)]
# The middle one picked, to be kept (tick) or removed (cross); the mark goes
# under it, or beside it for rows.
PICKED = (
    box(32, 24, 72, 136) + solid(108, 24, 148, 136) + box(184, 24, 224, 136)
)
TICK = [(-38, 2, -10, 30), (-10, 30, 40, -26)]
CROSS = [(-32, -32, 32, 32), (-32, 32, 32, -32)]


# name: (codepoint, Phosphor icon under the strokes as (codepoint, x scale,
# y scale, x offset, y offset) or None, strokes as (x1, y1, x2, y2))
ICONS = {
    # A second disk behind the first (floppy-disk).
    "veta-save-as": (
        0xF000,
        (0xE248, 0.86, 0.86, 36, -8),
        [(28, 84, 28, 228), (28, 228, 172, 228)],
    ),
    "veta-sort-a-z": (0xF002, None, ARROW_DOWN + letter_a(44) + letter_z(144)),
    "veta-sort-z-a": (0xF003, None, ARROW_DOWN + letter_z(44) + letter_a(144)),
    # sidebar-simple, mirrored
    "veta-panel-right": (0xF004, (0xEC24, -1, 1, 256, 0), []),
    "veta-columns": (0xF005, None, COLUMNS),
    "veta-rows": (0xF006, None, flip(COLUMNS)),
    "veta-columns-keep": (0xF007, None, PICKED + moved(TICK, 128, 202)),
    "veta-columns-remove": (0xF008, None, PICKED + moved(CROSS, 128, 202)),
    "veta-rows-keep": (0xF009, None, flip(PICKED) + moved(TICK, 202, 128)),
    "veta-rows-remove": (0xF00A, None, flip(PICKED) + moved(CROSS, 202, 128)),
}

# The font's own name, which icon.rs asks for. Not "Phosphor": a font with that
# name may be installed, and it would be used instead (#388).
FAMILY = "Veta Icons"

GRID = 256
EM = 1024
ASCENT = 960
RADIUS = 8.0
KAPPA = 0.5523


def point(x, y):
    """Grid coordinates (y down) to font units (y up)."""
    return (round(x * EM / GRID, 2), round(ASCENT - y * EM / GRID, 2))


def capsule(pen, x1, y1, x2, y2, r=RADIUS):
    """A stroke with round caps as one closed contour."""
    length = math.hypot(x2 - x1, y2 - y1)
    dx, dy = (x2 - x1) / length * r, (y2 - y1) / length * r
    nx, ny = -dy, dx
    k = KAPPA

    def arc(cx, cy, ax, ay, bx, by):
        # Quarter circle around (cx, cy) from offset a to offset b.
        pen.curveTo(
            point(cx + ax + bx * k, cy + ay + by * k),
            point(cx + bx + ax * k, cy + by + ay * k),
            point(cx + bx, cy + by),
        )

    pen.moveTo(point(x1 + nx, y1 + ny))
    pen.lineTo(point(x2 + nx, y2 + ny))
    arc(x2, y2, nx, ny, dx, dy)
    arc(x2, y2, dx, dy, -nx, -ny)
    pen.lineTo(point(x1 - nx, y1 - ny))
    arc(x1, y1, -nx, -ny, -dx, -dy)
    arc(x1, y1, -dx, -dy, nx, ny)
    pen.closePath()


def clockwise(recording, pen):
    """TrueType fills clockwise shapes; keep every one clockwise so that
    overlapping ones don't cancel out."""
    area = AreaPen()
    recording.replay(area)
    recording.replay(ReverseContourPen(pen) if area.value > 0 else pen)


def glyph(base, strokes, full):
    tt = TTGlyphPen(None)
    if base:
        code, sx, sy, dx, dy = base
        scale = EM / GRID
        # Grid coordinates turn upside down around ASCENT.
        move = (sx, 0, 0, sy, dx * scale, ASCENT * (1 - sy) - dy * scale)
        glyphs = full.getGlyphSet()
        rec = DecomposingRecordingPen(glyphs)
        glyphs[full.getBestCmap()[code]].draw(TransformPen(rec, move))
        clockwise(rec, tt)
    pen = Cu2QuPen(tt, max_err=0.5, reverse_direction=False)
    for stroke in strokes:
        rec = RecordingPen()
        capsule(rec, *stroke)
        clockwise(rec, pen)
    return tt.glyph()


def main(path, full_path):
    font = TTFont(path)
    full = TTFont(full_path)
    order = font.getGlyphOrder()
    for name, (code, base, strokes) in ICONS.items():
        assert code not in full.getBestCmap(), hex(code)
        if name not in order:
            order = order + [name]
            font.setGlyphOrder(order)
        g = glyph(base, strokes, full)
        g.recalcBounds(font["glyf"])
        font["glyf"][name] = g
        font["hmtx"][name] = (EM, g.xMin)
        for table in font["cmap"].tables:
            if table.isUnicode():
                table.cmap[code] = name
    # Family, unique, full and PostScript names (no spaces in the last).
    for name_id in (1, 3, 4, 6):
        text = FAMILY.replace(" ", "") if name_id == 6 else FAMILY
        font["name"].setName(text, name_id, 3, 1, 0x409)
    font.save(path)


if __name__ == "__main__":
    main(*sys.argv[1:])
