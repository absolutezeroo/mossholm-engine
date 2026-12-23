"""Turns Faithful 32x's piston textures into those of our blocks that push.

Our looks name one image a face and never turn it, so the side of the body, painted with its front
up, is written once for each of the four sides of a block's own frame, and so is the arm: the plate's
edge over its rod. The others are only converted to RGBA.

    python tools/piston_textures/build.py <folder of Faithful's block textures>

Run from the repository root; needs Pillow. The pack's CREDITS.md names what comes from where.
"""

import sys
from pathlib import Path

from PIL import Image

SIDE = 32
# How deep the plate is, and where the rod is across it.
PLATE = 8
ROD = (12, 20)
OUT = Path("content/mossholm_survival/assets/textures/blocks")
# Where the front is in the image of each side of the block (`game_voxel`'s `FACES`).
TURNS = {
    "": None,
    "_down": Image.Transpose.ROTATE_180,
    "_left": Image.Transpose.ROTATE_90,
    "_right": Image.Transpose.ROTATE_270,
}


def arm(side: Image.Image) -> Image.Image:
    """The plate's edge at the front, then the rod, as wide as it is drawn; the rest is never seen."""
    image = side.copy()
    grain = side.crop((0, 0, SIDE, PLATE)).transpose(Image.Transpose.ROTATE_270)
    rod = grain.crop((0, PLATE, PLATE, SIDE))
    for left in range(ROD[0] % PLATE - PLATE, SIDE, PLATE):
        image.paste(rod, (left, PLATE))
    return image


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])

    def read(name: str) -> Image.Image:
        image = Image.open(folder / f"{name}.png").convert("RGBA")
        if image.size != (SIDE, SIDE):
            sys.exit(f"{name}.png is {image.width}x{image.height}, not {SIDE}x{SIDE}")
        return image

    images = {
        name: read(name)
        for name in ("piston_bottom", "piston_inner", "piston_top", "piston_top_sticky")
    }
    side = read("piston_side")
    for name, image in (("piston_side", side), ("piston_arm", arm(side))):
        for suffix, turn in TURNS.items():
            images[name + suffix] = image if turn is None else image.transpose(turn)
    for name, image in images.items():
        image.save(OUT / f"{name}.png", optimize=True)
    print(f"{len(images)} textures in {OUT}")


if __name__ == "__main__":
    main()
