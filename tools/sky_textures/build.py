"""Paints the pictures the sky shows, at the world's own 32 pixels: `sun.png` (32 x 32), `moon.png` (eight images of 32 x 32 side by side, from full to full), and what falls, 4 blocks
a side each: `streaks.png` and `flakes.png` (128 x 128). Our own pictures, no third-party pixels.

Run from the repository root: `python tools/sky_textures/build.py [folder]`.
"""

import math
import random
import sys
from pathlib import Path

from PIL import Image

SIZE = 32
FALL = 128
OUT = Path("content/mossholm_survival/assets/textures/sky")
CLEAR = (0, 0, 0, 0)


def drawn(paint, size=SIZE):
    """The picture whose pixels `paint(x, y)` gives, in pixels from its middle."""
    image = Image.new("RGBA", (size, size), CLEAR)
    for y in range(size):
        for x in range(size):
            image.putpixel((x, y), paint(x - (size - 1) / 2, y - (size - 1) / 2))
    return image


def colour(code, alpha=255):
    return (int(code[1:3], 16), int(code[3:5], 16), int(code[5:7], 16), alpha)


# ---- the sun ---------------------------------------------------------------------------------------
SUN = ("#fffdf0", "#fff4c2", "#ffe78a", "#ffd257", "#f9b233")
# Nearly white: gold laid over the blue of the sky would be grey.
HALO = "#fff8dc"


def sun(rays=True):
    """A pale heart, gold at its rim, and rays of two lengths in turn, which fade."""

    def paint(x, y):
        far = math.hypot(x, y)
        if far < 9.6:
            # Lit from within: the heart a little high and to the left, as all that we draw.
            deep = math.hypot(x + 1.2, y + 1.2)
            return colour(SUN[0 if deep < 4.6 else 1 if deep < 7.4 else 2 if far < 8.7 else 3])
        if far < 10.7:
            return colour(SUN[4])
        if rays:
            # Four upright and level, four between them, a little shorter: each a wedge.
            a, b = abs(x), abs(y)
            along, across, end = (max(a, b), min(a, b), 15.6) if min(a, b) < 0.42 * max(a, b) else ((a + b) / 1.4142, abs(a - b) / 1.4142, 15.2)
            if 11.8 < along < end and across < 3.0 * (end - along) / (end - 11.8) + 0.3:
                return colour(SUN[3 if along < 13.4 else 2])
            return CLEAR
        for reach, alpha in ((12.2, 135), (13.8, 80), (15.6, 36)):
            if far < reach:
                return colour(HALO, alpha)
        return CLEAR

    return drawn(paint)


def square_sun():
    """The same light on a block: its corners cut, a rim of gold, a halo in two steps."""

    def paint(x, y):
        side, cut = max(abs(x), abs(y)), abs(x) + abs(y)
        if side < 10 and cut < 17.5:
            deep = max(abs(x + 1), abs(y + 1))
            return colour(SUN[0 if deep < 4.6 else 1 if deep < 7.6 else 2])
        if side < 11 and cut < 19.5:
            return colour(SUN[4])
        if side < 13 and cut < 22.5:
            return colour(HALO, 120)
        if side < 15 and cut < 25.5:
            return colour(HALO, 55)
        return CLEAR

    return drawn(paint)


# ---- the moon --------------------------------------------------------------------------------------
MOON = ("#8f9cc0", "#a9b4d2", "#c3cbe1", "#dbe0ee", "#eef0f7", "#ffffff")
NIGHT = ("#131a31", "#182039", "#1d2642")
# Its seas, (x, y, half width, half height), and its craters, (x, y, across): placed by hand, the same side always towards us.
SEAS = ((-4.5, -4.5, 4.6, 3.8), (1.5, -6.5, 3.2, 2.4), (-6.5, 1.5, 3.0, 4.2), (4.5, -1.5, 3.4, 2.8), (-1.5, 1.0, 3.0, 2.0))
CRATERS = ((1.5, 8.5, 2.3), (6.5, 5.5, 1.6), (-4.5, 8.0, 1.4), (8.5, 0.5, 1.2), (3.5, 3.5, 1.2), (-9.5, -2.5, 1.2), (6.5, -7.5, 1.3))
RADIUS = 13.2


def ground(x, y):
    """How pale the moon is there, 0 to 5."""
    tone = 4.0
    edge = 0.5 * math.sin(1.7 * x + 0.6 * y) + 0.5 * math.sin(1.3 * y - 0.8 * x)
    for sx, sy, wide, high in SEAS:
        if math.hypot((x - sx) / wide, (y - sy) / high) < 1 + 0.13 * edge:
            tone = 2.4
    for cx, cy, across in CRATERS:
        far = math.hypot(x - cx, y - cy)
        if far < across:
            # A hollow: its wall on the light's side is in the shade.
            tone = 1.6 if (x - cx) + (y - cy) < 0 else 3.0
        elif far < across + 1.0:
            tone = max(tone, 5.0 if (x - cx) + (y - cy) > 0 else tone)
    far = math.hypot(x, y)
    if far > RADIUS - 1.3:
        tone -= 1.0  # It turns away.
    elif (x + y) > RADIUS * 0.95:
        tone -= 0.5
    return tone


def moon():
    strip = Image.new("RGBA", (SIZE * 8, SIZE), CLEAR)
    for phase in range(8):
        # The line between light and dark goes across the disc: 1 at full, -1 at new.
        light = math.cos(phase / 8 * math.tau)

        def paint(x, y):
            if math.hypot(x, y) > RADIUS:
                return CLEAR
            half = math.sqrt(max(0.0, RADIUS**2 - y * y))
            # How far in the light it is, in pixels.
            lit = x + half * light if phase < 4 else half * light - x
            tone = ground(x, y)
            if phase == 4 or (phase and lit <= 0):
                # Hides the stars behind it, and its seas are guessed.
                return colour(NIGHT[max(0, min(2, round(tone - 2.4)))])
            if phase and lit < 2.2:
                tone -= 1.6 if lit < 1.1 else 0.8
            return colour(MOON[max(0, min(5, round(tone)))])

        strip.paste(drawn(paint), (SIZE * phase, 0))
    return strip


# ---- what falls --------------------------------------------------------------------------------------
def falling(count, seed, paint):
    """A picture repeated on every side, with `count` things apart from each other."""
    rng = random.Random(seed)
    image = Image.new("RGBA", (FALL, FALL), CLEAR)
    # As many in each part of the picture: chance alone leaves holes that are seen going by.
    side = math.ceil(math.sqrt(count))
    for index in rng.sample(range(side * side), count):
        cell = FALL / side
        x = int((index % side + rng.random()) * cell)
        y = int((index // side + rng.random()) * cell)
        for dx, dy, color in paint(rng):
            image.putpixel(((x + dx) % FALL, (y + dy) % FALL), color)
    return image


def streaks():
    def paint(rng):
        near = rng.random() < 0.55
        length = rng.randint(15, 25) if near else rng.randint(8, 14)
        most = 205 if near else 105
        out = []
        for step in range(length):
            t = step / (length - 1)
            # Faint above, where it comes from; the drop itself is its end, paler.
            color = (232, 242, 255) if step >= length - 2 and near else (170, 196, 232)
            out.append((0, step, (*color, int(24 + (most - 24) * t**1.3))))
        if near:
            # The drop has a body: one pixel beside it, in its shade.
            out += [(1, length - k, (132, 164, 212, 120)) for k in (2, 3, 4)]
        return out

    return falling(70, 5, paint)


# Each flake by its rows: `#` white, `+` its shade. The small ones are the many.
FLAKES = (
    (("#",), 3),
    (("##", "#+"), 7),
    ((" # ", "###", " # "), 4),
    ((" ##", "###", "##+"), 4),
    (("# # #", " ### ", "#####", " ### ", "# # #"), 1),
)


def flakes():
    def paint(rng):
        rows = rng.choices([rows for rows, _ in FLAKES], [many for _, many in FLAKES])[0]
        alpha = rng.randint(200, 250)
        tones = {"#": (255, 255, 255, alpha), "+": (206, 220, 242, alpha)}
        return [(x, y, tones[dot]) for y, row in enumerate(rows) for x, dot in enumerate(row) if dot != " "]

    return falling(84, 9, paint)


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else OUT
    out.mkdir(parents=True, exist_ok=True)
    for name, image in [("sun", sun(rays=False)), ("moon", moon()), ("streaks", streaks()), ("flakes", flakes())]:
        image.save(out / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
