"""The creature of an example pack (`content/examples_creatures`), drawn as those of `beasts.py` are: a porter of mossy stone
with a chest of planks on its back, whose lid opens as it loads.
"""
import math

from beasts import Beast, across, chance, side, soft


def rock(t):
    """Dressed stone: a few wide patches, each of one tone; planks and iron: next to nothing."""
    a, b, face = across(t)
    if t.box.name.startswith(("crate", "lid", "lock")):
        return 0.05 * (chance(a // 4, b // 2, face) - 0.5)
    return 0.03 * round(1.4 * soft(a, b, face, 8)) + 0.02 * (chance(a // 2, b // 2, face) - 0.5)


def cut(t, base="stone"):
    """A stone with its edges cut: light along its top and its front, dark along its foot, a dark line round it."""
    left, right, low = t.fcol, t.fw - 1 - t.fcol, t.fh - 1 - t.frow
    if t.face == "down":
        return "deep", 0.46
    if t.face == "up":
        return base, 0.70 if min(left, right, t.frow, low) == 0 else 0.60
    if low == 0:
        return "deep", 0.44
    if t.frow == 0:
        return base, 0.76
    return base, 0.66 if left == 0 else 0.46 if right == 0 or low == 1 else 0.56


# How far the moss hangs from an edge, in texels, two of them at a time.
HEM = (2, 3, 5, 4, 2, 1, 1, 2, 4, 3, 1, 0, 0, 1, 3, 2)


def mossed(t, shift=0, covers=1.0):
    """The same with moss on it: a cushion over its top, its hem hanging down its sides, dark where it ends."""
    a, _, face = across(t)
    if t.face == "up":
        # Bare in a corner or two, by whole patches.
        inside = min(t.fcol, t.fw - 1 - t.fcol, t.frow, t.fh - 1 - t.frow)
        if soft(a, math.floor(2 * t.z), 1, 9) < 2 * covers - 1.35:
            return "moss", (0.70 if (a // 2 + math.floor(2 * t.z) // 2 + shift) % 5 == 0 else 0.60) if inside else 0.54
        return cut(t)
    if t.face != "down":
        hem = HEM[(a // 2 + 5 * face + shift) % len(HEM)] * covers
        if t.frow < hem:
            return "moss", 0.40 if t.frow >= hem - 1 else 0.58
    return cut(t)


def porter():
    a = Beast("porter", {"eye": "#26211f", "iris": "#ffb53a", "glint": "#fff1b8", "stone": "#9b988e", "deep": "#6a675f", "moss": "#769a3f",
                         "plank": "#b07f4a", "dark": "#7a5230", "iron": "#565b63", "brass": "#dcab48"}, rock)
    a.bone("body", "root", (0, 6, 0)), a.bone("head", "body", (0, 9, -6.5)), a.bone("lid", "body", (0, 15, 6.5))

    # One long stone between four that stand out from it, over its legs.
    a.box("trunk", "body", (-4, 4, 5.5, 11, -5.7, 6.8), lambda t: mossed(t, 3))

    def shoulder(t):
        # A sign cut in it, that glows as its eyes do.
        if side(t) and t.box.name.startswith("shoulder"):
            col, row = t.ffront - (t.fw - 6) // 2, t.frow - 5
            if (col, row) in {(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (0, 1), (5, 1), (0, 2), (2, 2), (3, 2), (5, 2), (2, 3), (3, 3)}:
                return "iris", 0.6
        return mossed(t, 7 if t.x > 0 else 1)
    a.pair("shoulder", "body", (3, 6, 5, 12, -6.5, -1.5), shoulder)
    a.pair("hip", "body", (3, 6, 5, 11.5, 2.5, 7.5), shoulder)

    def crate(t):
        if t.face == "up":
            # Open: dark inside its rim.
            rim = min(t.fcol, t.fw - 1 - t.fcol, t.frow, t.fh - 1 - t.frow)
            return ("plank", 0.62) if rim < 2 else ("dark", 0.14 if rim < 4 else 0.06)
        if min(t.fcol, t.fw - 1 - t.fcol) < 2:
            return "iron", 0.62 if t.fcol in (0, t.fw - 2) else 0.52
        return ("dark", 0.42) if t.frow % 4 == 3 else ("plank", 0.66 if t.frow % 4 == 0 else 0.57)
    a.box("crate", "body", (-4, 4, 11, 15, -3.5, 6.5), crate)

    def lid(t):
        edge = min(t.fcol, t.fw - 1 - t.fcol)
        if t.face == "up":
            if edge < 2 and min(t.frow, t.fh - 1 - t.frow) < 5 or min(t.frow, t.fh - 1 - t.frow) < 2 and edge < 5:
                return "iron", 0.62
            return ("dark", 0.46) if t.fcol % 4 == 1 else ("plank", 0.62)
        if edge < 2:
            return "iron", 0.60
        return ("dark", 0.44) if t.frow == t.fh - 1 else ("plank", 0.72 if t.frow == 0 else 0.60)
    a.box("lid_top", "lid", (-4.5, 4.5, 15, 17, -4, 7), lid)
    a.box("lock", "lid", (-1, 1, 14, 16, -4.6, -3.6), lambda t: ("eye", 0.5) if t.face == "north" and t.fcol in (1, 2) and t.frow in (1, 2) else ("brass", 0.72 if t.frow == 0 else 0.56))

    # Its head on a short dark neck, so that it stands apart from its body.
    a.box("neck", "body", (-2, 2, 6.5, 10, -8.2, -5.2), lambda t: ("deep", 0.36))

    def face(t):
        if t.face == "north" and 3 <= t.frow <= 7 and 1 <= t.fcol <= t.fw - 2:
            f = min(t.fcol, t.fw - 1 - t.fcol)
            if 2 <= f <= 4 and 4 <= t.frow <= 6:
                return ("glint", 0.6) if f == 3 and t.frow == 4 else ("iris", 0.6)
            return "eye", 0.5
        if t.face == "north" and t.frow == 11 and 4 <= t.fcol <= t.fw - 5:
            # Its mouth: one straight line.
            return "deep", 0.34
        return cut(t)
    a.box("face", "head", (-3.5, 3.5, 5, 12, -13, -7.5), face)
    a.box("brow", "head", (-4, 4, 11, 13, -13.5, -8.5), lambda t: mossed(t, 10))

    def foot(t):
        # A groove, and the block it stands on.
        if t.face not in ("up", "down"):
            high = t.fh - 1 - t.frow
            if high == 4:
                return "deep", 0.34
            if high < 4:
                return "stone", (0.42, 0.50, 0.54, 0.68)[high]
        return cut(t)
    a.leg("front", 3.8, -4, 5.6, 2.8, foot, w=4, d=4), a.leg("hind", 3.8, 5, 5.6, 2.8, foot, w=4, d=4, back=True)
    a.gait = dict(walk=26, run=38, bob=0.35)
    a.more = loads
    return a


def loads(a, wave):
    """It kneels a little, lifts its lid, and shuts it: once in the 2.4 seconds of the clip."""
    def share(u, begins, ends):
        at = min(1.0, max(0.0, (u / (2 * math.pi) - begins) / (ends - begins)))
        return at * at * (3 - 2 * at)
    opened = lambda u: share(u, 0.08, 0.30) - share(u, 0.70, 0.88)
    low = lambda u: share(u, 0.0, 0.22) - share(u, 0.78, 1.0)
    length, steps = 2.4, 48
    tracks = {"lid": {"rotation": wave(length, lambda u: (72 * opened(u), 0, 0), steps)},
              "body": {"position": wave(length, lambda u: (0, -0.6 * low(u), 0), steps)},
              "head": {"rotation": wave(length, lambda u: (-10 * low(u), 0, 0), steps)}}
    # Its feet stay where they are: the knees give.
    for name, top, knee, back in a.legs:
        bends = lambda u: 26.8 * math.sqrt(low(u))
        sign = -1 if back else 1
        for s in "rl":
            tracks[f"{name}_{s}"] = {"rotation": wave(length, lambda u, k=sign: (k * bends(u), 0, 0), steps)}
            tracks[f"{name}_low_{s}"] = {"rotation": wave(length, lambda u, k=sign: (-2 * k * bends(u), 0, 0), steps)}
            tracks[f"{name}_bend_{s}"] = {"rotation": wave(length, lambda u, k=sign: (-k * bends(u), 0, 0), steps)}
    return [("load", length, True, tracks)]


def all_golems():
    porter_ = porter()
    porter_.pack = "examples_creatures"
    return [porter_]
