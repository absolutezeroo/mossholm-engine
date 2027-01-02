"""The plate of the packs `examples`, `examples_bank` and `examples_realms`, 32 x 32: `assets/textures/blocks/painted_plate.png`, light
and grey, that each of their blocks paints in its own colour (`tint` of its look).

Ours, drawn pixel by pixel from the rules below; nothing is copied.
Usage: python tools/example_textures/plate.py
"""
from pathlib import Path

from PIL import Image

CONTENT = Path(__file__).parents[2] / "content"
PACKS = ("examples", "examples_bank", "examples_realms")
SIDE = 32
EDGE, LIGHT, DARK, FACE = 150, 255, 190, 226
# Unevenly painted: a few steps of grey, over patches of four pixels.
PATCHES = (0, 4, -5, 2, -3, 6, -2, 3)


def grey(x, y):
    from_edge = min(x, y, SIDE - 1 - x, SIDE - 1 - y)
    if from_edge == 0:
        return EDGE
    if from_edge == 1:
        # Lit from above, on the left.
        return LIGHT if min(x, y) == 1 else DARK
    return FACE + PATCHES[(x // 4 * 5 + y // 4 * 3) % len(PATCHES)]


def main():
    image = Image.new("RGB", (SIDE, SIDE))
    for y in range(SIDE):
        for x in range(SIDE):
            image.putpixel((x, y), (grey(x, y),) * 3)
    for pack in PACKS:
        out = CONTENT / pack / "assets/textures/blocks/painted_plate.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        image.save(out, optimize=True)


if __name__ == "__main__":
    main()
