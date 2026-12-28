"""The picture of the satchel of the pack `examples_worn`, 32 x 32: `assets/textures/items/satchel.png`, a leather
bag with its flap down, its strap over it.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/satchel.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/examples_worn/assets/textures/items/satchel.png"
SIDE = 32
OUTLINE = "#3a2415"
BAG_DARK, BAG, BAG_LIGHT = "#6b4426", "#8a5a33", "#a87345"
FLAP_DARK, FLAP, FLAP_LIGHT = "#7a4d2a", "#9c683b", "#c08a54"
STRAP, BUCKLE, BUCKLE_LIGHT = "#5a3820", "#c9a23f", "#f0d78a"


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def region(x, y):
    """What the pixel (from the upper left) is of."""
    if 14 <= x <= 17 and 19 <= y <= 23:
        return "buckle"
    if 5 <= x <= 26 and 11 <= y <= 27 and not (x in (5, 26) and y == 27):
        # The flap comes down lower in the middle.
        return "flap" if y <= 18 + min(x - 5, 26 - x) // 3 else "bag"
    ring = ((2 * x - 31) / 17) ** 2 + ((2 * y - 23) / 19) ** 2
    hole = ((2 * x - 31) / 12) ** 2 + ((2 * y - 23) / 14) ** 2
    return "strap" if y < 11 and ring <= 1 < hole else None


def shade(x, y):
    part = region(x, y)
    around = [region(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))]
    if part == "buckle":
        return BUCKLE_LIGHT if x + y < 35 else BUCKLE
    if part == "strap":
        return STRAP
    if None in around or (part == "flap" and region(x, y + 1) == "bag"):
        return OUTLINE
    if part == "flap":
        return FLAP_LIGHT if y <= 13 else (FLAP_DARK if x >= 23 else FLAP)
    return BAG_LIGHT if x <= 7 else (BAG_DARK if x >= 23 or y >= 25 else BAG)


def main():
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    for y in range(SIDE):
        for x in range(SIDE):
            if region(x, y):
                image.putpixel((x, y), color(shade(x, y)))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    image.save(OUT, optimize=True)


if __name__ == "__main__":
    main()
