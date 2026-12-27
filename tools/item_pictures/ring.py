"""The picture of the ring of the pack `examples`, 32 x 32: `assets/textures/items/ring.png`, a band seen from
above and a stone on it.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/ring.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/examples/assets/textures/items/ring.png"
SIDE = 32
OUTLINE, DARK, MID, LIGHT = "#4a2a14", "#8a5323", "#b97a35", "#e3b064"
STONE_DARK, STONE, STONE_LIGHT = "#1f5e63", "#36a09b", "#a5eadb"


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def region(x, y):
    """What the pixel (from the upper left) is of: the stone, a lozenge at the top, or the band under it."""
    if abs(2 * x - 31) + abs(2 * y - 15) <= 11:
        return "stone"
    from_middle = ((2 * x - 31) / 19) ** 2 + ((2 * y - 37) / 17) ** 2
    hole = ((2 * x - 31) / 12) ** 2 + ((2 * y - 37) / 10) ** 2
    return "band" if from_middle <= 1 and hole > 1 else None


def shade(x, y):
    part = region(x, y)
    around = [region(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))]
    if None in around:
        return STONE_DARK if part == "stone" else OUTLINE
    if part == "stone":
        return STONE_LIGHT if x + y < 22 else STONE
    return LIGHT if x < 10 else (DARK if x > 20 or y > 25 else MID)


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
