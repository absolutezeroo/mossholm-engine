"""The pictures of the antler and of the bow that is made of two of them, of the pack `mossholm_survival`, 32 x 32 each:
`assets/textures/items/{antler,antler_bow,antler_bow_pulled_1,antler_bow_pulled_2,antler_bow_pulled_3}.png`, in the colours of the beast that
bears them (`tools/creature_models/monsters.py`).

Ours, drawn pixel by pixel from the rules below. Usage: python tools/item_pictures/antler.py
"""
import bow
from bow import OUT, along, picture

HORN = ("#57422f", "#8b7152", "#ad9370")
TIP = ("#a8946e", "#dccba6", "#efe3c8")
# The beam as it bends, from its root at the lower left, then each tine: where it leaves it, and where it ends, in pixels from the upper left.
BEAM = ((6, 29), (9, 23), (15, 18), (20, 12), (21, 5))
TINES = (((9, 23), (3, 18)), ((13, 19.5), (9, 11)), ((18, 14.5), (15, 6)), ((20, 11), (28, 7)), ((18, 15), (26, 15)))
# Where a tine stands out of each half of the bow, along the diagonal, and how long it is, in halves of a pixel.
SPURS = ((5.5, 7), (9, 9), (22, 9), (25.5, 7))


def near(x, y, a, b):
    """How far the pixel is from the line between two points, how far along it, from 0 to 1, and on which side."""
    (ax, ay), (bx, by) = a, b
    dx, dy = bx - ax, by - ay
    t = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)))
    ox, oy = x - ax - t * dx, y - ay - t * dy
    return (ox * ox + oy * oy) ** 0.5, t, ox + oy


def antler(x, y):
    for k, (a, b) in enumerate(zip(BEAM, BEAM[1:])):
        far, t, side = near(x, y, a, b)
        along_it = (k + t) / (len(BEAM) - 1)
        if far <= 2.3 - 1.2 * along_it:
            return TIP if along_it > 0.86 else HORN, -2 * side
    for a, b in TINES:
        far, t, side = near(x, y, a, b)
        if far <= 1.35 - 0.7 * t:
            return TIP if t > 0.62 else HORN, -2 * side
    return None


def of_horn(pull):
    """The bow of wood, its limbs of horn, with what stands out of them."""
    wooden = bow.bow(pull)

    def of(x, y):
        found = wooden(x, y)
        if found:
            ramp, lit = found
            # An arrow on it stays of wood: it is straight, in the middle.
            far, _ = along(x, y)
            if ramp is bow.WOOD and abs(far - bow.MIDDLE) > 0.5:
                return TIP if abs(far - bow.MIDDLE) > 10.5 else HORN, lit
            return found
        far, side = along(x, y)
        for at, long in SPURS:
            out = (at - bow.MIDDLE) / (bow.REACH - pull * 0.08)
            limb = bow.TIPS + pull * 0.25 - (bow.BULGE + pull * 0.25) * (1 - out * out)
            if 0 < limb - side <= long and abs(far - at) <= 0.5:
                return TIP if limb - side > long - 4 else HORN, 0
        return None
    return of


ITEMS = {"antler": antler, **{f"antler_bow{name}": of_horn(pull) for name, pull in (("", 0), ("_pulled_1", 5), ("_pulled_2", 10), ("_pulled_3", 15))}}


if __name__ == "__main__":
    for name, of in ITEMS.items():
        picture(of).save(OUT / f"{name}.png", optimize=True)
