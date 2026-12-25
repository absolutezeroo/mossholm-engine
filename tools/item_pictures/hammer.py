"""The picture of the wooden hammer, 32 x 32, drawn along the diagonal like the other tools' (grip at
the lower left, head at the upper right): `assets/textures/items/wooden_hammer.png` of the game pack.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/hammer.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/mossholm_survival/assets/textures/items/wooden_hammer.png"
SIDE = 32
OUTLINE, DARK, MID, LIGHT, PALE = "#2f200d", "#53390f", "#6d4b17", "#87621f", "#9c7429"
BAND_DARK, BAND = "#3f2c17", "#5a4326"


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def region(x, y):
    """What the pixel (from the lower left) is of: `along` the handle from the grip, `across` it (up
    left is positive), in pixels of the diagonal."""
    along, across = x + y, y - x
    if 34 <= along <= 48 and -14 <= across <= 14:
        return "head", along, across
    if 6 <= along <= 52 and -2 <= across <= 2:
        return "handle", along, across
    return None


def shade(x, y):
    part, along, across = region(x, y)
    around = [region(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))]
    if None in around:
        return OUTLINE
    if part == "handle":
        ring = (along // 4) % 3 == 0
        return DARK if across < 0 or ring else (LIGHT if across > 0 else MID)
    if 9 <= abs(across) <= 11:  # the bands round the two ends of the head
        return BAND if along > 41 else BAND_DARK
    grain = (across * 3 + along * 5) % 11 in (0, 4)
    if along >= 45:
        return LIGHT if grain else PALE
    if along <= 37:
        return DARK
    return DARK if grain else (MID if along < 41 else LIGHT)


def main():
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    for y in range(SIDE):
        for x in range(SIDE):
            if region(x, y):
                image.putpixel((x, SIDE - 1 - y), color(shade(x, y)))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    image.save(OUT, optimize=True)


if __name__ == "__main__":
    main()
