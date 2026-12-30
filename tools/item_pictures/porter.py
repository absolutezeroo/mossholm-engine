"""The pictures of the two items of the pack `examples_creatures`, 32 x 32: the saddle that makes a
porter of a donkey, a blanket and two baskets, and the bell it listens to.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/porter.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/examples_creatures/assets/textures/items"
SIDE = 32
WICKER = ("#4f3719", "#7c5a33", "#a87f49", "#cda468")
STRAW = ("#d9b85c", "#b9963f", "#ecd27f")
WOOL, CREAM = ("#5c2a20", "#a5503c", "#bd6750"), "#e6d6b4"
BRASS = ("#5a3c12", "#9a6b22", "#cd9a3b", "#f0cf7c")
WOOD = ("#4a2f1b", "#8a5f38")


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def saddle(x, y):
    """Two baskets seen from the front, under a blanket that joins them."""
    off = abs(2 * x - 31)
    if 14 <= y <= 27 and 11 <= off <= 27 - (y > 25) * 2:
        edge = off in (11, 27) or y == 27 or y > 25 and off == 25
        if y <= 15:
            return WICKER[3] if (x + y) % 3 else WICKER[1]
        if edge:
            return WICKER[0]
        return WICKER[1] if (x + 2 * (y // 2 % 2)) % 4 == 0 else WICKER[2 + (y % 2 == 0)]
    if 12 <= y <= 13 and 13 <= off <= 25:
        return STRAW[(x * 3 + y) % 3]
    # The blanket: over the back, and down as far as the baskets.
    if 5 <= y <= 11 and off <= 13 + 2 * min(y - 5, 2):
        if y == 5 or off >= 13 + 2 * min(y - 5, 2) - 1:
            return WOOL[0]
        return CREAM if y in (8, 9) else WOOL[2 if y < 8 else 1]
    if 12 <= y <= 19 and off <= 9:
        return WOOL[0] if off == 9 else CREAM if y == 19 and x % 2 else WOOL[1] if y > 12 else WOOL[0]
    return None


def bell(x, y):
    """A handle over a mouth that widens, and the clapper under it."""
    off = abs(2 * x - 31)
    if 3 <= y <= 11 and off <= 5:
        return WOOD[0] if off == 5 or y == 3 else WOOD[1]
    if 12 <= y <= 25:
        half = 9 + (y - 12) * 3 // 4 + (4 if y >= 23 else 0)
        if off > half:
            return None
        if off > half - 2 or y == 12 or y == 25:
            return BRASS[0]
        return BRASS[3] if 10 <= x <= 12 else BRASS[1] if x > 19 or y >= 23 else BRASS[2]
    if 26 <= y <= 28 and off <= 5:
        return BRASS[0] if y == 28 or off == 5 else BRASS[2]
    return None


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, paint in (("pack_saddle", saddle), ("porter_bell", bell)):
        image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
        for y in range(SIDE):
            for x in range(SIDE):
                if said := paint(x, y):
                    image.putpixel((x, y), color(said))
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
