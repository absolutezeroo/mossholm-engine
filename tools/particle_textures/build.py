"""Paints the pictures of the particles, each image a square, several side by side: `leaf.png` (four
grey leaves of 8 x 8, which take the tint of their block), `needle.png` (four of them, for conifers),
`petal.png` (four, pink), `smoke.png` (eight images of 16 x 16, from a puff to nothing), `glow.png`
(16 x 16, a soft light), `bubble.png` (8 x 8) and `heart.png` (16 x 16). Our own pictures, no third-party pixels.

Run from the repository root: `python tools/particle_textures/build.py`.
"""

import math
import random
from pathlib import Path

from PIL import Image

OUT = Path("content/mossholm_survival/assets/textures/particles")
CLEAR = (0, 0, 0, 0)

# `#` the light side, `+` the dark one, `-` the vein.
LEAVES = [
    ["........", "...##...", "..###+..", ".###-++.", ".##-+++.", "..-+++..", ".-.++...", "........"],
    ["........", ".....##.", "...###+.", "..##-++.", ".##-++..", ".#-++...", ".-+.....", "-......."],
    ["........", "........", ".####...", ".###-##.", "..--+++-", "..++++..", "...++...", "........"],
    ["....-...", "...#+...", "..##-+..", "..##-+..", ".###-++.", "..##-+..", "...#+...", "........"],
]
NEEDLES = [
    ["........", "......#.", ".....#..", "....#...", "...+....", "..+.....", ".+......", "........"],
    ["........", "........", "........", ".####...", "....+++.", "........", "........", "........"],
    ["...#....", "...#....", "...#....", "...+....", "....+...", "....+...", "........", "........"],
    ["........", ".#......", "..#.....", "..##....", "....+...", ".....+..", "........", "........"],
]
PETALS = [
    ["........", "........", "..###...", ".####+..", ".###++..", "..#++...", "...-....", "........"],
    ["........", "...##...", "..####..", "..###+..", "...#++..", "....-...", "........", "........"],
    ["........", "........", "........", ".#####..", "..###++.", "....+-..", "........", "........"],
    ["........", "....#...", "...##+..", "...##+..", "...#++..", "....-...", "........", "........"],
]


def strip(shapes, light, dark, vein):
    colors = {".": CLEAR, "#": light, "+": dark, "-": vein}
    image = Image.new("RGBA", (8 * len(shapes), 8), CLEAR)
    for at, rows in enumerate(shapes):
        for y, row in enumerate(rows):
            for x, dot in enumerate(row):
                image.putpixel((at * 8 + x, y), colors[dot])
    return image


def grey(level):
    return (level, level, level, 255)


def smoke():
    """A puff that opens and wears away, dot after dot."""
    rng = random.Random(7)
    worn = [[rng.random() for _ in range(16)] for _ in range(16)]
    image = Image.new("RGBA", (16 * 8, 16), CLEAR)
    for frame in range(8):
        age = frame / 7
        radius = 4.5 + 3 * age
        for y in range(16):
            for x in range(16):
                far = math.hypot(x - 7.5, y - 7.5) / radius
                if far > 1 or worn[y][x] < age * 0.9:
                    continue
                level = 235 - int(45 * worn[x][y])
                alpha = int(200 * (1 - far * 0.5) * (1 - age * 0.6))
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


def bubble():
    rows = ["..####..", ".#....#.", "#.@@...#", "#.@....#", "#......#", "#......#", ".#....#.", "..####.."]
    colors = {".": (190, 220, 255, 40), "#": (205, 230, 255, 200), "@": (255, 255, 255, 240)}
    image = Image.new("RGBA", (8, 8), CLEAR)
    for y, row in enumerate(rows):
        for x, dot in enumerate(row):
            corner = math.hypot(x - 3.5, y - 3.5) > 4.2
            image.putpixel((x, y), CLEAR if corner else colors[dot])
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
    OUT.mkdir(parents=True, exist_ok=True)
    pink = ((255, 205, 226, 255), (240, 160, 196, 255), (206, 112, 156, 255))
    for name, image in [
        ("leaf", strip(LEAVES, grey(225), grey(170), grey(125))),
        ("needle", strip(NEEDLES, grey(205), grey(150), grey(150))),
        ("petal", strip(PETALS, *pink)),
        ("smoke", smoke()),
        ("glow", glow()),
        ("bubble", bubble()),
        ("heart", heart()),
    ]:
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
