"""The picture of the quiver of the pack `examples_worn`, 32 x 32: `assets/textures/items/quiver.png`, a leather case
along the diagonal with the feathers of three arrows out of it.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/quiver.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/examples_worn/assets/textures/items/quiver.png"
SIDE = 32
LEATHER = ("#3a2415", "#8a5a33", "#a87345")
RIM = ("#5c4312", "#b98a2e", "#ecca74")
SHAFT = ("#3f2a18", "#7a5230", "#9c6d42")
FEATHER = ("#8a8f98", "#d9dde2", "#f4f6f8")


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def of(x, y):
    far, side = (x + SIDE - 1 - y) / 2, x - (SIDE - 1 - y)
    if 3 <= far <= 20 and abs(side) <= min(9, 5 + (far - 3) * 1.5):
        return (RIM if far > 18 or far < 5 else LEATHER), -side
    for middle, long in ((-6, 26), (0, 29), (6, 27)):
        if 20 < far <= long and abs(side - middle) <= (2.5 if far > long - 5 else 1):
            return (FEATHER if far > long - 5 else SHAFT), middle - side
    return None


def main():
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    for y in range(SIDE):
        for x in range(SIDE):
            here = of(x, y)
            if here is None:
                continue
            (dark, plain, light), lit = here
            around = [of(x + dx, y + dy) for dx, dy in ((1, 0), (0, 1))]
            tone = dark if None in around else light if lit > 3 else plain
            image.putpixel((x, y), color(tone))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    image.save(OUT, optimize=True)


if __name__ == "__main__":
    main()
