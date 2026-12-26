"""Paints the pictures the sky shows: `sun.png` (32 x 32), `moon.png` (eight 32 x 32 images side by
side, from full to full), and what falls, 4 blocks a side each: `streaks.png` and `flakes.png` (64 x
64). Our own pictures, no third-party pixels.

Run from the repository root: `python tools/sky_textures/build.py`.
"""

import math
import random
from pathlib import Path

from PIL import Image

SIZE = 32
OUT = Path("content/mossholm_survival/assets/textures/sky")
# Drawn on a grid of 16, each dot two pixels a side: as coarse as the world's own pictures.
DOTS = 16


def blocky(paint):
    """The picture of 32 a side whose dots `paint(x, y)` gives, from the middle, -1 to 1."""
    image = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    for y in range(SIZE):
        for x in range(SIZE):
            dot_x, dot_y = x * DOTS // SIZE, y * DOTS // SIZE
            middle = (DOTS - 1) / 2
            image.putpixel((x, y), paint((dot_x - middle) / 8, (dot_y - middle) / 8))
    return image


def sun():
    def paint(x, y):
        # A square with its corners cut, pale in the middle, and a glow of one dot around it.
        side = max(abs(x), abs(y))
        cut = abs(x) + abs(y)
        if side < 0.45:
            return (255, 252, 224, 255)
        if side < 0.72 and cut < 1.25:
            return (255, 238, 160, 255)
        if side < 0.86 and cut < 1.4:
            return (255, 214, 120, 130)
        return (255, 214, 120, 0)

    return blocky(paint)


def moon():
    rng = random.Random(12)
    seas = [(rng.uniform(-0.5, 0.5), rng.uniform(-0.5, 0.5), rng.uniform(0.12, 0.3)) for _ in range(5)]
    strip = Image.new("RGBA", (SIZE * 8, SIZE))
    for phase in range(8):
        # The line between light and dark goes across the disc: 1 at full, -1 at new.
        light = math.cos(phase / 8 * math.tau)

        def paint(x, y):
            if math.hypot(x, y) > 0.8:
                return (0, 0, 0, 0)
            half = math.sqrt(max(0.0, 0.64 - y * y))
            lit = x > -half * light if phase < 4 else x < half * light
            if phase == 4:
                lit = False
            if not lit:
                # Hides the stars behind it.
                return (22, 28, 50, 255)
            shade = any(math.hypot(x - sx, y - sy) < reach for sx, sy, reach in seas)
            return (188, 196, 216, 255) if shade else (228, 232, 244, 255)

        strip.paste(blocky(paint), (SIZE * phase, 0))
    return strip


def falling(count, seed, paint):
    """A picture of 64 a side, repeated on every side, with `count` things apart from each other."""
    rng = random.Random(seed)
    image = Image.new("RGBA", (64, 64), (0, 0, 0, 0))
    # As many in each part of the picture: chance alone leaves holes that are seen going by.
    side = math.ceil(math.sqrt(count))
    for index in rng.sample(range(side * side), count):
        cell = 64 / side
        x = int((index % side + rng.random()) * cell)
        y = int((index // side + rng.random()) * cell)
        for dx, dy, color in paint(rng):
            image.putpixel(((x + dx) % 64, (y + dy) % 64), color)
    return image


def streaks():
    def paint(rng):
        length = rng.randint(7, 13)
        # Faint above, where it comes from.
        return [
            (0, step, (178, 200, 232, int(40 + 130 * step / length))) for step in range(length)
        ]

    return falling(44, 5, paint)


def flakes():
    def paint(rng):
        color = (250, 252, 255, rng.randint(190, 245))
        size = rng.choice([1, 2, 2])
        return [(dx, dy, color) for dx in range(size) for dy in range(size)]

    return falling(52, 9, paint)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, image in [
        ("sun", sun()),
        ("moon", moon()),
        ("streaks", streaks()),
        ("flakes", flakes()),
    ]:
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
