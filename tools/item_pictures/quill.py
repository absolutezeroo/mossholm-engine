"""The picture of the quill of the pack `mossholm_survival`, 32 x 32: `assets/textures/items/quill.png`, in the colours of the animal that
throws it (`tools/creature_models/monsters.py`). Its point is at the upper right corner, as that of an arrow: it is drawn so as it flies.

Ours, drawn pixel by pixel from the rules below. Usage: python tools/item_pictures/quill.py
"""
from PIL import Image

from bow import OUT, SIDE, along, color

PALE, DARK = ("#a89b82", "#e6dbc4", "#f6efdf"), ("#1d1819", "#382f31", "#574b4c")
# Where the rings end along it, from its foot.
RINGS = ((4, DARK), (8, PALE), (13, DARK), (17, PALE), (24, DARK), (31, PALE))


def quill(x, y):
    far, side = along(x, y)
    # Thick in the middle, thin at both ends, its point long.
    wide = 1 if far < 4 or far > 25 else 2.5 if far < 7 or far > 20 else 3.4
    if not 2 <= far <= 30 or abs(side) > wide:
        return None
    ring = next(ramp for end, ramp in RINGS if far <= end)
    return ring, side


def main():
    image = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    for y in range(SIDE):
        for x in range(SIDE):
            if found := quill(x, y):
                (dark, plain, light), side = found
                image.putpixel((x, y), color(light if side <= -2 else dark if side >= 2 else plain))
    image.save(OUT / "quill.png", optimize=True)


if __name__ == "__main__":
    main()
