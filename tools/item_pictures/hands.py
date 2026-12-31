"""The pictures of the items of the pack `examples_hands`, 32 x 32 each: `assets/textures/items/<name>.png`. As every
picture held in a hand, each has its grip at the lower left and its head at the upper right.

Ours, drawn pixel by pixel from the rules below with palettes of our own; nothing is copied.
Usage: python tools/item_pictures/hands.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/examples_hands/assets/textures/items"
SIDE = 32
WOOD = ("#3f2a18", "#7a5230", "#9c6d42")
STEEL = ("#2b3138", "#7f8b96", "#b9c4cc")
BRASS = ("#5c4312", "#b98a2e", "#ecca74")


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def along(x, y):
    """How far the pixel (from the upper left) is along the diagonal from the grip to the head, 0 to 31, and how far
    it is to its upper left side, in halves of a pixel."""
    return (x + SIDE - 1 - y) / 2, x - (SIDE - 1 - y)


def auger(x, y):
    """A handle across, a shaft, and a bit whose thread turns around it."""
    far, side = along(x, y)
    if 3 <= far <= 6 and abs(side) <= 12:
        return WOOD, -side
    if 5 < far <= 17 and abs(side) <= 2:
        return STEEL, -side
    if 17 < far <= 29:
        wide = 7 if int(far) % 4 < 2 else 3
        if abs(side) <= min(wide, (30 - far) * 2):
            return (BRASS if wide == 7 else STEEL), -side
    return None


def stake(x, y):
    """A squared stick with its point up and a band under it."""
    far, side = along(x, y)
    if 3 <= far <= 28 and abs(side) <= min(4, (29 - far) * 1.5):
        return (STEEL if 18 <= far <= 20 else WOOD), -side
    return None


ITEMS = {"auger": auger, "stake": stake}


def picture(of):
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    for y in range(SIDE):
        for x in range(SIDE):
            here = of(x, y)
            if here is None:
                continue
            (dark, plain, light), lit = here
            around = [of(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))]
            tone = dark if None in around else light if lit > 1 else plain
            image.putpixel((x, y), color(tone))
    return image


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, of in ITEMS.items():
        picture(of).save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
