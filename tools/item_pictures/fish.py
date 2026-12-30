"""The pictures of the fish that are eaten, raw and cooked (`assets/textures/items/` of the game pack): ours, drawn here pixel by
pixel in the colours of their models (`tools/creature_models/waters.py`).

Usage: python tools/item_pictures/fish.py
"""
import math
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/mossholm_survival/assets/textures/items"
SIZE = 32
# Its length and its height in pixels, then its back, its side, its belly, its fins, its spots, and its stripe if it has one.
FISH = {
    "salmon": (35, 11.5, "#41586a", "#b4bfc6", "#efece4", "#66747c", "#2a3038", None),
    "trout": (32, 11.0, "#5f6a38", "#a89a5c", "#efdcae", "#94733c", "#c8452f", "#c98a72"),
    "sardine": (27, 8.0, "#2c5f78", "#c3d0d6", "#f1f0ea", "#8ea2aa", "#29404d", None),
}
# What the fire makes of any colour, and how much of it.
ROASTED, SHARE = (176, 98, 44), 0.62


def rgb(text):
    return tuple(int(text[i:i + 2], 16) for i in (1, 3, 5))


def lit(colour, share):
    """Lighter over 1, darker and a little bluer under it."""
    r, g, b = colour
    return tuple(max(0, min(255, round(c * share + (0 if share >= 1 else (1 - share) * k)))) for c, k in ((r, 18), (g, 20), (b, 34)))


def chance(*of):
    seed = 2166136261
    for n in of:
        seed = (seed ^ (n & 0xFFFF)) * 0x9E3779B1 & 0xFFFFFFFF
        seed ^= seed >> 15
    return (seed * 0x85EBCA6B >> 9 & 0xFFFF) / 65536


def fish(long, high, back, side, belly, fin, spot, stripe, cooked):
    colours = {name: rgb(c) for name, c in dict(back=back, side=side, belly=belly, fin=fin, spot=spot, stripe=stripe or side).items()}
    if cooked:
        colours = {n: tuple(round(a + (b - a) * SHARE) for a, b in zip(c, ROASTED)) for n, c in colours.items()}
    # Up to the right, its head there.
    c, s = math.cos(math.radians(40)), math.sin(math.radians(40))
    body = 0.78 * long
    def at(x, y):
        """(colour, shade) of a pixel; `u` along it from its tail to its mouth, `v` up from its middle."""
        dx, dy = x + 0.5 - SIZE / 2, SIZE / 2 - (y + 0.5)
        u, v = dx * c + dy * s + long / 2, -dx * s + dy * c
        k = (u - (long - body)) / body
        if 0 <= k <= 1:
            # Blunt before, thin behind.
            half = high / 2 * (0.24 + 0.76 * math.sin(math.pi / 2 * k / 0.62) if k < 0.62 else math.sqrt(1 - 0.9 * ((k - 0.62) / 0.38) ** 2))
            if abs(v) <= half:
                up = v / half
                if abs(u - (long - 0.17 * body)) < 1.05 and abs(v - 0.12 * high) < 1.05:
                    return ((232, 236, 240) if v - 0.12 * high > 0 and u > long - 0.17 * body else (18, 20, 26)), 1
                if abs(k - 0.70) < 0.022 and abs(up) < 0.7:
                    return colours["side"], 0.72
                if stripe and abs(up - 0.05) < 0.17:
                    return colours["stripe"], 1.02
                if 0.12 < k < 0.68 and up > 0.05 and chance(x // 2, y // 2, 7) > 0.84:
                    return colours["spot"], 1
                name = "back" if up > 0.38 else "side" if up > -0.42 else "belly"
                scale = 0.05 if (x + y) % 2 else -0.02
                if cooked and k < 0.72 and (round(u) % 5 == 0) and up < 0.75:
                    return colours[name], 0.7
                return colours[name], 1.0 + 0.10 * up + scale
            if 0.36 < k < 0.60 and half < v <= half + 2.4 - 6 * abs(k - 0.46):
                return colours["fin"], 0.95 if round(u) % 2 else 0.8
            if 0.22 < k < 0.36 and -half - 1.8 <= v < -half:
                return colours["fin"], 0.85
        tail = long - body
        if -0.6 <= u < tail + 1.2 and abs(v) <= 0.9 + (tail + 1.2 - u) * 0.62 and not (abs(v) < 1.3 and u < tail * 0.32):
            return colours["fin"], 1.0 if round(u + abs(v)) % 2 else 0.84
        return None

    image = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    said = {(x, y): found for x in range(SIZE) for y in range(SIZE) if (found := at(x, y))}
    for (x, y), (colour, shade) in said.items():
        # Its edge is darker, more of it below.
        edge = any((x + i, y + j) not in said for i, j in ((1, 0), (-1, 0), (0, 1), (0, -1)))
        below = (x, y + 1) not in said or (x + 1, y) not in said
        image.putpixel((x, y), (*lit(colour, shade * (0.5 if edge and below else 0.62 if edge else 1)), 255))
    return image


def main():
    for name, says in FISH.items():
        fish(*says, cooked=False).save(OUT / f"{name}.png", optimize=True)
        fish(*says, cooked=True).save(OUT / f"cooked_{name}.png", optimize=True)


if __name__ == "__main__":
    main()
