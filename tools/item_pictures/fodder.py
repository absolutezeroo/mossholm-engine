"""The pictures of what animals eat from the hand, 32 x 32, for the game's pack: `assets/textures/items/hay.png`, a
sheaf of dry grass tied in the middle, and `seeds.png`, a pinch of seeds.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/fodder.py
"""
import random
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/mossholm_survival/assets/textures/items"
SIDE = 32
DRY = ["#7d6420", "#a98a2e", "#c9aa45", "#e2c968", "#f1e08f"]
GREEN = "#93a04a"
OUTLINE = "#4f3d14"
TIE, TIE_LIGHT = "#7a4424", "#a5653a"
SEED = ["#5b3d1c", "#8d6430", "#bd924f", "#e3c386"]


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def outlined(image, line):
    """The same with a border of `line` around what is drawn."""
    out = image.copy()
    for y in range(SIDE):
        for x in range(SIDE):
            if image.getpixel((x, y))[3]:
                continue
            around = [(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))]
            if any(0 <= a < SIDE and 0 <= b < SIDE and image.getpixel((a, b))[3] for a, b in around):
                out.putpixel((x, y), color(line))
    return out


def hay():
    draws = random.Random(7)
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    # Stalks along the diagonal, spread at both ends and held at the middle.
    stalks = sorted(range(-9, 10), key=lambda _: draws.random())
    for at in stalks:
        shade = color(GREEN if draws.random() < 0.12 else DRY[min(4, max(0, 2 + draws.choice((-2, -1, 0, 0, 1, 1, 2))))])
        low, high = -draws.randint(10, 13), draws.randint(11, 14)
        for step in range(low * 2, high * 2 + 1):
            along = step / 2
            spread = 0.34 + 0.62 * (abs(along) / 13) ** 1.4
            aside = at * spread * 0.72
            x, y = 15.5 + along * 0.72 + aside * 0.7, 16 - along * 0.72 + aside * 0.7
            if 1 <= x < 31 and 1 <= y < 31:
                image.putpixel((int(x), int(y)), shade)
    # The tie, across them.
    for step in range(-12, 13):
        aside = step / 3
        for thick in (0, 1):
            x, y = 15.5 + aside * 0.9 + thick * 0.8, 16 + aside * 0.9 - thick * 0.8
            image.putpixel((int(x), int(y)), color(TIE_LIGHT if step < -2 else TIE))
    return outlined(image, OUTLINE)


def seeds():
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    # Each a small drop, leaning its own way.
    places = [(9, 11, 1), (17, 8, -1), (23, 14, 1), (13, 18, -1), (20, 21, 1), (8, 22, -1), (15, 25, 1)]
    for left, top, lean in places:
        for y in range(5):
            for x in range(4):
                if (x, y) in ((0, 0), (3, 0), (0, 4), (3, 4)):
                    continue
                shift = (2 - y) // 2 * lean
                shade = 3 if (x, y) == (1, 1) else 2 if x < 2 and y < 3 else 1 if x < 3 else 0
                image.putpixel((left + x + shift - 1, top + y - 1), color(SEED[shade]))
    return outlined(image, "#3a2610")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, image in (("hay", hay()), ("seeds", seeds())):
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
