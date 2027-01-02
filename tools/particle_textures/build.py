"""Paints the pictures of the particles, each image a square, several side by side: `leaf.png` (four
leaves of 8 x 8, which take the tint of their block), `needle.png` (four of them, for conifers),
`petal.png` (four, pink), `smoke.png` (eight images of 16 x 16, from a puff to nothing), `glow.png`
(16 x 16, a soft light), `bubble.png` (8 x 8) and `heart.png` (16 x 16). Our own pictures, no third-party pixels.

Run from the repository root: `python tools/particle_textures/build.py [folder]`.
"""

import math
import random
import sys
from pathlib import Path

from PIL import Image

OUT = Path("content/mossholm_survival/assets/textures/particles")
CLEAR = (0, 0, 0, 0)

# What a figure is, dark to light. Leaves are multiplied by the green of their block: cold in the shade, warm in the light.
LEAFY = ("#4c6268", "#6c877c", "#8aa086", "#acba94", "#e0dfb4")
NEEDLE = ("#6a5444", "#8a7a66", "#84988a", "#a8b69c", "#dcdfba")
PINK = ("#b8587f", "#e08cb0", "#f4b0cc", "#ffcfe2", "#fff0f6")

LEAVES = [
    ["     443", "   44413", "  444132", " 4441322", " 441322 ", " 41322  ", " 1222   ", "0       "],
    ["      43", "    4431", "   4431 ", "  4431  ", " 4431   ", " 431    ", " 11     ", "0       "],
    ["        ", "  4443  ", " 444433 ", "44443332", "31111110", " 333222 ", "  3222  ", "        "],
    ["   43   ", "  4413  ", " 444132 ", " 444132 ", " 444122 ", "  4412  ", "   41   ", "    0   "],
]
NEEDLES = [
    ["  4   4 ", "  4  43 ", "  3  3  ", "   33   ", "   32   ", "   1    ", "  0     ", "        "],
    ["        ", "   4444 ", " 133    ", "0122    ", "  33333 ", "     444", "        ", "        "],
    ["   4    ", "   4 4  ", "   3 4  ", "   3 3  ", "   33   ", "    1   ", "    0   ", "        "],
    ["4       ", " 43   4 ", "  3344  ", "   233  ", "    21  ", "     1  ", "      0 ", "        "],
]
PETALS = [
    ["        ", "  44 43 ", " 444432 ", " 443332 ", "  33321 ", "  2221  ", "   10   ", "        "],
    ["   4 4  ", "  4443  ", "  4433  ", "  4332  ", "  332   ", "   21   ", "   0    ", "        "],
    ["        ", "        ", "  4444  ", " 444333 ", "44333221", " 3322 10", "        ", "        "],
    ["        ", "    4   ", "   443  ", "  4432  ", "  4332  ", "  3321  ", "   21   ", "   0    "],
]


def rgba(code, alpha=255):
    return (int(code[1:3], 16), int(code[3:5], 16), int(code[5:7], 16), alpha)


def strip(shapes, tones):
    image = Image.new("RGBA", (8 * len(shapes), 8), CLEAR)
    for at, rows in enumerate(shapes):
        for y, row in enumerate(rows):
            for x, dot in enumerate(row):
                if dot != " ":
                    image.putpixel((at * 8 + x, y), rgba(tones[int(dot)]))
    return image


# The lobes of a puff: where each goes as it opens, and how large it is at first.
LOBES = ((-0.5, -0.9, 2.9), (1.0, -0.3, 2.6), (-1.0, 0.5, 2.5), (0.6, 0.9, 2.4), (0.1, -0.1, 2.6))


def smoke():
    """A puff of round lobes, lit from the high left, that open, part, then are eaten from their edges."""
    rng = random.Random(4)
    # Smooth, so that it parts in rags and not in dots.
    rough = [[rng.random() for _ in range(6)] for _ in range(6)]

    def worn(x, y):
        x, y = x / 3.4, y / 3.4
        i, j = int(x), int(y)
        fx, fy = x - i, y - j
        above = rough[j][i] * (1 - fx) + rough[j][i + 1] * fx
        under = rough[j + 1][i] * (1 - fx) + rough[j + 1][i + 1] * fx
        return above * (1 - fy) + under * fy

    image = Image.new("RGBA", (16 * 8, 16), CLEAR)
    for frame in range(8):
        age = frame / 7
        for y in range(16):
            for x in range(16):
                best = None
                for way_x, way_y, radius in LOBES:
                    cx, cy = 7.5 + way_x * (1.4 + 2.4 * age), 7.5 + way_y * (1.4 + 2.2 * age)
                    dx, dy = (x - cx) / (radius + 1.0 * age), (y - cy) / (radius + 1.0 * age)
                    far = math.hypot(dx, dy)
                    if far < 1 and (best is None or far < best[0]):
                        best = (far, dx, dy)
                if best is None:
                    continue
                far, dx, dy = best
                if age > 0.25 and worn(x, y) < (age - 0.25) * 0.82 + 0.18 * far * age:
                    continue
                tone = 3 if dx + dy < -0.55 else 2 if dx + dy < 0.25 else 1 if dx + dy < 0.85 else 0
                level = (168, 196, 224, 250)[tone]
                alpha = int((215 if far < 0.72 else 165) * (1 - 0.62 * age))
                image.putpixel((frame * 16 + x, y), (level, level, level, alpha))
    return image


def glow():
    image = Image.new("RGBA", (16, 16), CLEAR)
    for y in range(16):
        for x in range(16):
            near = max(0.0, 1 - math.hypot(x - 7.5, y - 7.5) / 8)
            alpha = 255 if near > 0.75 else int(170 * near * near)
            image.putpixel((x, y), (255, 255, 255, alpha))
    return image


# `w` and `s` its two reflections, `l` the rim in the light, `d` the rim in the shade, `.` the water seen through it.
BUBBLE = ["  llll  ", " l....l ", "l.ww...d", "l.w....d", "l......d", "l....s.d", " l..s.d ", "  dddd  "]


def bubble():
    colors = {
        " ": CLEAR, ".": (190, 224, 255, 38), "l": (232, 246, 255, 225), "d": (138, 180, 226, 200),
        "w": (255, 255, 255, 250), "s": (206, 232, 255, 150),
    }  # fmt: skip
    image = Image.new("RGBA", (8, 8), CLEAR)
    for y, row in enumerate(BUBBLE):
        for x, dot in enumerate(row):
            image.putpixel((x, y), colors[dot])
    return image


HEART = [
    "................",
    "..dddd....dddd..",
    ".dllmmd..dmmmmd.",
    "dlwwmmmddmmmmmmd",
    "dlwlmmmmmmmmmmsd",
    "dlmmmmmmmmmmmmsd",
    "dmmmmmmmmmmmmmsd",
    "dmmmmmmmmmmmmssd",
    ".dmmmmmmmmmmssd.",
    "..dmmmmmmmmssd..",
    "...dmmmmmmssd...",
    "....dmmmmssd....",
    ".....dmmssd.....",
    "......dssd......",
    ".......dd.......",
    "................",
]


def heart():
    colors = {".": CLEAR, "d": (134, 24, 48, 255), "l": (255, 138, 150, 255), "w": (255, 232, 232, 255), "m": (232, 58, 84, 255), "s": (190, 36, 64, 255)}
    image = Image.new("RGBA", (16, 16), CLEAR)
    for y, row in enumerate(HEART):
        for x, dot in enumerate(row):
            image.putpixel((x, y), colors[dot])
    return image


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else OUT
    out.mkdir(parents=True, exist_ok=True)
    for name, image in [
        ("leaf", strip(LEAVES, LEAFY)),
        ("needle", strip(NEEDLES, NEEDLE)),
        ("petal", strip(PETALS, PINK)),
        ("smoke", smoke()),
        ("glow", glow()),
        ("bubble", bubble()),
        ("heart", heart()),
    ]:
        image.save(out / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
