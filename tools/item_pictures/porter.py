"""The pictures of the two items of the pack `examples_creatures`, 32 x 32: a porter's heart, a mossy stone with two eyes that
glow, and its bell.

Ours, drawn pixel by pixel from the rules below with a palette of our own; nothing is copied.
Usage: python tools/item_pictures/porter.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/examples_creatures/assets/textures/items"
SIDE = 32
STONE = ("#3b3a38", "#5f5e5a", "#807f79", "#a3a19a")
MOSS = ("#46602a", "#668739", "#8bab4d")
EYE, GLOW, GLINT = "#1f1a18", "#ffb53a", "#fff1b8"
BRASS = ("#5a3c12", "#9a6b22", "#cd9a3b", "#f0cf7c")
WOOD = ("#4a2f1b", "#8a5f38")


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def heart(x, y):
    """A stone with its corners off: 5 to 26 across, 5 to 27 down."""
    left, up = min(x - 5, 26 - x), min(y - 5, 27 - y)
    if left < 0 or up < 0 or left + up < 3:
        return None
    if 14 <= y <= 19 and 8 <= x <= 23:
        from_eye = min(x - 10, 21 - x)
        if 0 <= from_eye <= 2 and 15 <= y <= 18:
            return GLINT if from_eye == 1 and y == 15 else GLOW
        return EYE
    if left == 0 or up == 0 or left + up == 3:
        return MOSS[0] if y < 12 else STONE[0]
    hangs = 9 + (0, 2, 1, 3, 1, 0, 2, 4, 1, 2)[x // 2 % 10]
    if y <= hangs:
        return MOSS[2] if y < 8 else MOSS[1]
    if y == 23 and 12 <= x <= 19:
        # Its mouth.
        return STONE[0]
    return STONE[3] if x < 8 or y == 20 else STONE[1] if x > 23 or y > 25 else STONE[2]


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
    for name, paint in (("porter_heart", heart), ("porter_bell", bell)):
        image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
        for y in range(SIDE):
            for x in range(SIDE):
                if said := paint(x, y):
                    image.putpixel((x, y), color(said))
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
