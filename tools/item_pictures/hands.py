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
RUBBER = ("#5a1f1f", "#a83a34", "#d9695c")
GLOW = ("#2a2f5c", "#6f7fd8", "#c3ccff")
GLOW_THREAD = ("#4a2a66", "#a974e0", "#e6ccff")
THREAD = ("#6f7280", "#c9ccd6", "#f2f3f7")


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


def auger_improved(x, y):
    """The same, of a brighter metal: what an auger that carries an improvement looks like."""
    here = auger(x, y)
    if here is None:
        return None
    of, lit = here
    return {STEEL: GLOW, BRASS: GLOW_THREAD}.get(of, of), lit


def stake(x, y):
    """A squared stick with its point up and a band under it."""
    far, side = along(x, y)
    if 3 <= far <= 28 and abs(side) <= min(4, (29 - far) * 1.5):
        return (STEEL if 18 <= far <= 20 else WOOD), -side
    return None


def javelin(x, y):
    """A long shaft with a band where it is held, and a narrow point."""
    far, side = along(x, y)
    if 23 <= far <= 30 and abs(side) <= min(3, (30.5 - far) * 1.2):
        return STEEL, -side
    if 1 <= far < 23 and abs(side) <= 1.5:
        return (BRASS if 6 <= far <= 9 else WOOD), 2 if side < 0 else 0
    return None


def bouncer(x, y):
    """A ball with a seam."""
    across, up = x - 15.5, 15.5 - y
    if across * across + up * up > 100:
        return None
    seam = abs(across - up * 0.5) <= 1.2
    return (STEEL if seam else RUBBER), 2 if up - across > 4 else 0


def buckler(x, y):
    """A round shield of planks, its rim and its boss."""
    across, up = x - 15.5, 15.5 - y
    far = across * across + up * up
    if far > 182:
        return None
    if far > 135 or far < 14:
        return STEEL, 2 if up - across > 3 else 0
    return WOOD, 2 if int(x) % 6 == 1 else 0


def snare_wand(x, y):
    """A stick with a coil of thread at its head."""
    far, side = along(x, y)
    if 21 <= far <= 28 and abs(side) <= 7 - abs(far - 24.5):
        return THREAD, 2 if int(far) % 2 else 0
    if 3 <= far < 24 and abs(side) <= 1.5:
        return WOOD, 2 if side < 0 else 0
    return None


ITEMS = {"auger": auger, "auger_improved": auger_improved, "stake": stake, "javelin": javelin,
         "bouncer": bouncer, "buckler": buckler, "snare_wand": snare_wand}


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
