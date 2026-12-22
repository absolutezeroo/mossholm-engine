"""Paints `obsidian.png` (32 x 32, seamless): our own texture, no third-party pixels.

Soft violet-black facets: a few seamless noise octaves cut into five close shades, with a thin
sheen along some facet edges. Run from the repository root: `python tools/obsidian_texture/build.py`.
"""

import math
import random
from pathlib import Path

from PIL import Image

SIZE = 32
SHADES = [(17, 14, 27), (21, 17, 34), (26, 21, 42), (32, 26, 52), (39, 32, 62)]
SHEEN = (58, 48, 88)
OUT = Path("content/mossholm_survival/assets/textures/blocks/obsidian.png")


def cells(rng, count):
    """Feature points with a height each: the facets of a wrapped Voronoi diagram."""
    return [(rng.uniform(0, SIZE), rng.uniform(0, SIZE), rng.random()) for _ in range(count)]


def nearest(points, x, y):
    """The nearest point's height, and how close the pixel is to the edge with the second."""
    found = []
    for px, py, height in points:
        dx = abs(x - px)
        dy = abs(y - py)
        # Facets slant: distances are stretched along a diagonal.
        dx, dy = min(dx, SIZE - dx), min(dy, SIZE - dy)
        found.append((math.hypot(dx * 1.25, dy * 0.85), height))
    found.sort()
    return found[0][1], found[1][0] - found[0][0]


def main():
    rng = random.Random(47)
    large, small = cells(rng, 11), cells(rng, 34)
    image = Image.new("RGB", (SIZE, SIZE))
    for y in range(SIZE):
        for x in range(SIZE):
            big, edge = nearest(large, x + 0.5, y + 0.5)
            fine, _ = nearest(small, x + 0.5, y + 0.5)
            shade = min(len(SHADES) - 1, int((big * 0.65 + fine * 0.35) * len(SHADES)))
            color = SHEEN if edge < 0.55 and big > 0.55 else SHADES[shade]
            image.putpixel((x, y), color)
    image.save(OUT)


if __name__ == "__main__":
    main()
