"""The creature of an example pack (`content/examples_creatures`): the donkey of `wilds.py` under a load, a woven blanket, two
baskets of wicker with what they hold, a roll of canvas over its back, and a halter.
"""
import math

from beasts import COATS, chance, across, side
from wilds import donkey

COATS["pack_donkey"] = COATS["donkey"]
LOAD = ("cloth", "girth", "basket", "rim", "hay", "sack", "roll", "tie")


def pack_donkey():
    a = donkey()
    a.name = "pack_donkey"
    a.ramps = {**a.ramps, "wool": "#a5503c", "cream": "#e6d6b4", "blue": "#4f6878", "wicker": "#b98d55", "shade": "#7c5a33", "straw": "#d9b85c", "linen": "#d8c9a8",
               "leather": "#6b4429"}
    hair = a.grain
    # Its load has no hair: its own weave says it all.
    a.grain = lambda t: 0.05 * (chance(*across(t)) - 0.5) if t.box.name.startswith(LOAD) else hair(t)

    def cloth(t):
        # Bands along its back, and a fringe where it ends.
        low = t.fh - 1 - t.frow
        if side(t) and low < 2:
            return ("cream" if t.ffront % 2 else "wool"), 0.62 - 0.16 * (low == 0)
        at = t.ffront if side(t) else t.frow if t.face == "up" else t.fcol
        band = min(at, (t.fw if side(t) else t.fh if t.face == "up" else t.fw) - 1 - at)
        weave = 0.03 * ((t.fcol + t.frow) % 2)
        if band in (2, 3):
            return "cream", 0.60 + weave
        if band == 5:
            return "blue", 0.56 + weave
        return "wool", 0.54 + weave
    a.box("cloth", "body", (-4.05, 4.05, 15.6, 21.95, -5.4, 5.6), cloth)
    a.box("girth", "body", (-3.95, 3.95, 12.3, 20, -1.1, 0.4), lambda t: ("leather", 0.56 if t.frow % 2 else 0.5))

    def wicker(t):
        # One strand over an upright and under the next, the other way in the row below.
        if t.face in ("up", "down"):
            return "shade", 0.34
        row, col = t.frow // 2, (t.fcol + 3 * (t.frow // 2 % 2)) % 6
        if col in (0, 1):
            return "shade", 0.62 - 0.12 * col
        return "wicker", (0.66, 0.70, 0.62, 0.52)[col - 2] - 0.09 * (t.frow % 2) - 0.02 * (row % 3)
    tip = dict(tilt=(0, 0, 5), about=(4, 19, 0))
    a.pair("basket", "body", (3.9, 6.9, 12.4, 18.9, -4, 3.6), wicker, **tip)
    # Its rim is a plait.
    a.pair("rim", "body", (3.6, 7.3, 18.3, 19.4, -4.4, 4), lambda t: ("wicker", (0.74, 0.62, 0.5)[(t.fcol + t.frow) % 3]) if t.face not in ("up", "down") or min(t.fcol, t.fw - 1 - t.fcol, t.frow, t.fh - 1 - t.frow) < 1
           else ("shade", 0.2), **tip)
    a.box("hay", "body", (4.3, 6.6, 18.9, 20.9, -3.6, 3.2), lambda t: ("straw", 0.44 + 0.34 * chance(t.fcol // 2 + 5 * t.frow, t.frow // 2, 3)), **tip)
    back = dict(tilt=(0, 0, -5), about=(-4, 19, 0))

    def sack(t):
        # Two bags, their mouths tied.
        if t.face != "up" and t.frow == 1:
            return "leather", 0.5
        return "linen", 0.66 - 0.07 * (min(t.fcol, t.fw - 1 - t.fcol) < 1) - 0.05 * (t.fcol % 4 == 2)
    a.box("sack", "body", (-6.7, -4.3, 18.9, 21.4, -3.5, -0.4), sack, **back)
    a.box("sack_small", "body", (-6.4, -4.4, 18.9, 20.7, 0.3, 3.1), sack, **back)

    def roll(t):
        if side(t):
            # The end of the roll: one ring in the other.
            ring = min(t.fcol, t.fw - 1 - t.fcol, t.frow, t.fh - 1 - t.frow)
            return "linen", 0.40 if ring % 2 else 0.64
        return "linen", (0.70 if t.frow < 2 else 0.60) - 0.05 * (t.fcol % 5 == 0)
    a.box("roll", "body", (-4.8, 4.8, 21.7, 24.2, 1.6, 4.4), roll)
    a.pair("tie", "body", (2, 3, 21.5, 24.45, 1.35, 4.65), lambda t: ("leather", 0.56))

    # A halter: over its nose and up its cheek.
    for box in a.boxes:
        if box.name in ("face", "muzzle"):
            box.paint = halter(box.paint, box.name)
    a.more = loads
    return a


def halter(paint, name):
    def painted(t):
        said = paint(t)
        if said[0] in ("eye", "glint", "iris"):
            return said
        if name == "muzzle" and t.face != "north" and (t.fw - 1 - t.ffront if side(t) else t.fh - 1 - t.frow if t.face == "up" else t.frow) in (1, 2):
            return "leather", 0.58
        if name == "face" and side(t) and t.frow == t.fh - 3:
            return "leather", 0.54
        return said
    return painted


def loads(a, wave):
    """It stands still and looks back at its load, first on one side; its ears and its tail go on. 3 seconds."""
    def share(u, begins, ends):
        at = min(1.0, max(0.0, (u / (2 * math.pi) - begins) / (ends - begins)))
        return at * at * (3 - 2 * at)
    back = lambda u: share(u, 0.05, 0.3) - share(u, 0.68, 0.95)
    length, steps = 3.0, 48
    return [("load", length, True, {
        "neck": {"rotation": wave(length, lambda u: (-6 * back(u), 34 * back(u), 0), steps)},
        "head": {"rotation": wave(length, lambda u: (4 * math.sin(3 * u) * back(u), 38 * back(u), 0), steps)},
        "body": {"position": wave(length, lambda u: (0, -0.25 * math.sin(2 * u) ** 2 * back(u), 0), steps)},
        "tail": {"rotation": wave(length, lambda u: (0, 14 * math.sin(2 * u), 0), steps)}})]


def all_packed():
    one = pack_donkey()
    one.pack = "examples_creatures"
    return [one]
