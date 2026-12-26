"""Prepares the book of the menus and the inventory from the "Complete UI Book Styles Pack"
(Crusenho Agus Hennihuno, <https://crusenho.itch.io/complete-ui-book-styles-pack>), its
`01_TravelBook` style: credited in the pack's `CREDITS.md`, which says what is changed.

Run from the repository root: `python tools/travel_book/build.py <folder of 01_TravelBook>`.
"""

import sys
from pathlib import Path

from PIL import Image

OUT = Path("content/mossholm_survival/assets/textures/gui")

# Menus are laid out in logical pixels, so one pixel of their art is a square of this side; a
# screen's look is scaled by the client, so its art keeps its size.
MENU_SCALE = 3


def main():
    sprites = Path(sys.argv[1]) / "Sprites"

    def sprite(name):
        return Image.open(sprites / f"UI_TravelBook_{name}.png").convert("RGBA")

    # One page with both its outer edges, from the two facing ones: a column of buttons would
    # sit on the fold.
    left, right = sprite("BookPageLeft01a"), sprite("BookPageRight01a")
    half = left.width // 2
    page = Image.new("RGBA", (2 * half, left.height))
    page.paste(left.crop((0, 0, half, left.height)), (0, 0))
    page.paste(right.crop((right.width - half, 0, right.width, right.height)), (half, 0))

    images = {"cover": sprite("BookCover01a"), "banner": sprite("Banner01a"), "page": page}
    for name, image in images.items():
        size = (image.width * MENU_SCALE, image.height * MENU_SCALE)
        large = image.resize(size, Image.Resampling.NEAREST)
        large.save(OUT / f"book_{name}_menu.png", optimize=True)
        if name != "banner":
            image.save(OUT / f"book_{name}.png", optimize=True)


if __name__ == "__main__":
    main()
