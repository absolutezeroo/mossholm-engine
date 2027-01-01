"""The pictures of the bow and the arrow of the pack `mossholm_survival`, 32 x 32 each, and those of the bow as it is
pulled: `assets/textures/items/{bow,bow_pulled_1,bow_pulled_2,bow_pulled_3,arrow}.png`.

As every picture held in a hand, up is towards the upper right corner and ahead towards the upper left one: the bow
stands on that diagonal, its string behind it, and is held by its middle (`assets/items/bow.ron` says so).

Ours, drawn pixel by pixel from the rules below with palettes of our own; nothing is copied.
Usage: python tools/item_pictures/bow.py
"""
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/mossholm_survival/assets/textures/items"
SIDE = 32
WOOD = ("#3f2a18", "#7a5230", "#9c6d42")
GRIP = ("#3a2415", "#5c3e2c", "#8a6a48")
STEEL = ("#2b3138", "#7f8b96", "#b9c4cc")
FEATHER = ("#8a8f98", "#d9dde2", "#f4f6f8")
STRING = ("#d8d2c0",) * 3
# Along the diagonal: the middle of the bow and how far its tips are from it.
MIDDLE, REACH = 15.5, 13
# Across it, in halves of a pixel, ahead below 0: the tips, and how far ahead of them the grip is.
TIPS, BULGE = 1, 11


def color(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


def along(x, y):
    """How far the pixel (from the upper left) is along the diagonal from the lower left, 0 to 31, and how far it is
    across it, in halves of a pixel, below 0 towards the upper left."""
    return (x + SIDE - 1 - y) / 2, x - (SIDE - 1 - y)


def bow(pull):
    """Pulled by `pull` halves of a pixel, with an arrow on its string when it is."""
    # The limbs bend as the string comes back.
    tips, reach = TIPS + pull * 0.25, REACH - pull * 0.08

    def of(x, y):
        far, side = along(x, y)
        out = (far - MIDDLE) / reach
        if abs(out) <= 1:
            wood = tips - (BULGE + pull * 0.25) * (1 - out * out)
            if abs(side - wood) <= (2.5 if abs(out) > 0.24 else 3.2):
                return (WOOD if abs(out) > 0.24 else GRIP), wood - side
        if pull and abs(far - MIDDLE) <= 0.5 and -21 <= side <= tips + pull:
            if side <= -17:
                return STEEL, 0
            return (FEATHER if side >= tips + pull - 5 else WOOD), 2
        if pull and side <= -17 and side >= -21 and abs(far - MIDDLE) <= (side + 22) / 2.5:
            return STEEL, 0
        if abs(out) <= 1 and abs(side - (tips + pull * (1 - abs(out)))) <= (1 if pull else 0.5):
            return STRING, 0
        return None
    return of


def arrow(x, y):
    """A shaft, its head at the upper right and three feathers at the other end."""
    far, side = along(x, y)
    if 24 <= far <= 29 and abs(side) <= (29.5 - far) * 1.4:
        return STEEL, -side
    if 3 <= far <= 9 and 1 < abs(side) <= min(4, (far - 2) * 2, (10 - far) * 1.5):
        return FEATHER, -side
    if 2.5 <= far < 24 and abs(side) <= 1:
        return WOOD, 2 if side < 0 else 0
    return None


ITEMS = {"bow": bow(0), "bow_pulled_1": bow(5), "bow_pulled_2": bow(10), "bow_pulled_3": bow(15), "arrow": arrow}


def picture(of):
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    for y in range(SIDE):
        for x in range(SIDE):
            here = of(x, y)
            if here is None:
                continue
            (dark, plain, light), lit = here
            # The side away from the light is dark: what is one pixel wide keeps its colour.
            behind = [of(x + 1, y), of(x, y + 1)]
            before = [of(x - 1, y), of(x, y - 1)]
            thin = None in before and None in behind
            tone = light if lit > 1 else plain if thin or None not in behind else dark
            image.putpixel((x, y), color(tone))
    return image


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, of in ITEMS.items():
        picture(of).save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
