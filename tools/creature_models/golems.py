"""The creature of an example pack (`content/examples_creatures`), drawn as those of `beasts.py` are: a porter of mossy stone
with a chest of planks on its back, whose lid opens as it loads.
"""
import math

from beasts import Beast, across, chance, side, soft


def rock(t):
    """Stone: grains and wide patches, with a crack here and there; planks: their fibres along them."""
    a, b, face = across(t)
    if t.box.name.startswith(("crate", "lid", "strap", "lock")):
        return 0.10 * (chance(a // 5, b, face) - 0.5) + 0.05 * (chance(a, b, face) - 0.5)
    crack = abs(soft(a, b, face, 7)) < 0.045
    return 0.13 * (chance(a, b, face) - 0.5) + 0.14 * soft(a, b, face, 6) - (0.20 if crack else 0.0)


def mossy(t, least=0.62):
    """Whether moss is on the texel: on what looks up, and hanging from its edges."""
    a, b, face = across(t)
    patch = 0.5 + 0.5 * soft(a, b, face, 5) + 0.18 * (chance(a, b, face, 3) - 0.5)
    if t.face == "up":
        return patch > least - 0.12
    if t.face == "down":
        return False
    return t.frow < 5 * chance(a // 2, face, 9) * patch + (1 if patch > 0.7 else 0) and patch > 0.42


def porter():
    a = Beast("porter", {"eye": "#2a2320", "iris": "#ffb53a", "glint": "#fff1b8", "stone": "#8b8a84", "deep": "#5a5955", "moss": "#6f8f3e",
                         "plank": "#a87a49", "dark": "#6d4a2b", "iron": "#4b5058", "brass": "#d5a645"}, rock)
    a.bone("body", "root", (0, 6, 0)), a.bone("head", "body", (0, 8.5, -6)), a.bone("lid", "body", (0, 14.5, 6.5))

    def stone(t):
        if mossy(t):
            return "moss", 0.55
        return ("deep" if t.face == "down" or t.face != "up" and t.y < 5.4 else "stone"), 0.56
    a.box("trunk", "body", (-5, 5, 4, 10.5, -6, 7), stone)
    a.pair("shoulder", "body", (4, 6, 6, 11, -5.5, -1.5), stone, grow=-0.1)
    a.pair("hip", "body", (4, 6, 5.5, 10, 2.5, 6.5), stone, grow=-0.1)

    def crate(t):
        # Open: dark inside its rim. Planks between two hoops of iron.
        if t.face == "up":
            rim = min(t.fcol, t.fw - 1 - t.fcol, t.frow, t.fh - 1 - t.frow)
            return ("plank", 0.6) if rim < 2 else ("dark", 0.16 if rim < 4 else 0.08)
        if t.face != "up" and (t.frow in (0, t.fh - 1) or not side(t) and t.fcol in (0, t.fw - 1)):
            return "dark", 0.5
        if side(t) and t.ffront in (3, 4, t.fw - 5, t.fw - 4):
            return "iron", 0.56
        return ("dark" if t.frow % 4 == 3 else "plank"), 0.58
    a.box("crate", "body", (-4, 4, 10.5, 14.5, -3.5, 6.5), crate)

    def lid(t):
        if side(t) and t.ffront in (3, 4, t.fw - 5, t.fw - 4) or t.face == "up" and t.frow in (3, 4, t.fh - 5, t.fh - 4):
            return "iron", 0.62
        edge = t.face == "up" and (t.fcol in (0, t.fw - 1) or t.frow in (0, t.fh - 1))
        return ("dark" if edge or t.face == "up" and t.fcol % 4 == 3 else "plank"), 0.66
    a.box("lid_top", "lid", (-4.5, 4.5, 14.5, 16.5, -4, 7), lid)
    a.box("lock", "lid", (-1, 1, 13.3, 15.3, -4.8, -3.8), lambda t: (("eye", 0.5) if t.face == "north" and t.fcol in (1, 2) and t.frow == 2 else ("brass", 0.62)))

    def face(t):
        # Two eyes that glow in one deep slot.
        if t.face == "north" and 3 <= t.frow <= 6:
            f = min(t.fcol, t.fw - 1 - t.fcol)
            if 2 <= f <= 4 and t.frow in (4, 5):
                return ("glint", 0.6) if f == 3 and t.frow == 4 else ("iris", 0.6)
            return ("eye", 0.5) if f >= 1 else ("deep", 0.5)
        if mossy(t, 0.7):
            return "moss", 0.55
        return ("deep" if t.face == "down" else "stone"), 0.62
    a.box("face", "head", (-4, 4, 5.5, 12.5, -10.5, -5.5), face)
    a.box("brow", "head", (-4.5, 4.5, 10.8, 12.8, -11.3, -8.3), lambda t: ("moss", 0.58) if mossy(t, 0.5) else ("stone", 0.6))

    def foot(t):
        if t.y < 1.6:
            return "deep", 0.56
        return ("moss", 0.5) if mossy(t, 0.75) else ("stone", 0.54)
    a.leg("front", 3.6, -3.6, 5.6, 2.8, foot, w=4, d=4), a.leg("hind", 3.6, 4.6, 5.6, 2.8, foot, w=4, d=4, back=True)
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
    tracks = {"lid": {"rotation": wave(length, lambda u: (-72 * opened(u), 0, 0), steps)},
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
