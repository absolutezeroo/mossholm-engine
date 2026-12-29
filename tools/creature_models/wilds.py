"""The animals of the woods, the plains, the mountains and the cold, drawn as those of `beasts.py` are."""
import math

from beasts import (COATS, FINE, Beast, across, bead, chance, eye, hair, leg_paint, plain, ragged, shell_grain, side)

COATS.update({
    "bear": {"black": {"coat": "#4a403c", "deep": "#2c2625", "pale": "#6b5a4e"}, "cinnamon": {"coat": "#9c6840", "deep": "#6d4429", "pale": "#c69a68"}},
    "fox": {"dark": {"coat": "#6b5a50", "deep": "#3a302d", "white": "#b9ab9c"}},
    "arctic_fox": {"summer": {"coat": "#8d7f70", "deep": "#5f5349", "white": "#cfc3ae"}, "blue": {"coat": "#6f7580", "deep": "#4b505b", "white": "#8f959e"}},
    "lynx": {"grey": {"coat": "#a59d90", "deep": "#6f665c"}},
    "horse": {"black": {"coat": "#3b3433", "deep": "#241f20", "mane": "#1f1b1d", "sock": "#2a2526"}, "chestnut": {"coat": "#a4592f", "deep": "#7a3e22", "mane": "#8f4a28", "sock": "#e6dccb"},
              "palomino": {"coat": "#cf9f58", "deep": "#a87c3f", "mane": "#efe3c6", "sock": "#e9dcc0"},
              "grey": {"coat": "#a9a6a2", "deep": "#7d7a78", "mane": "#5d5a5b", "sock": "#5a5656"}},
    "donkey": {"brown": {"coat": "#7d6350", "deep": "#4f3d32"}},
    "goat": {"brown": {"coat": "#96694a", "deep": "#5d3f2d", "belly": "#d9c4a4"}, "black": {"coat": "#4b4443", "deep": "#2b2627", "belly": "#8a7d74"}},
    "mouse": {"grey": {"coat": "#8b8782", "deep": "#625e5a"}},
    "rat": {"black": {"coat": "#4d4745", "deep": "#302b2a", "belly": "#7d736b"}},
    "reindeer": {"pale": {"coat": "#b0a08c", "deep": "#83735f"}},
})

INK = {"eye": "#17110f", "glint": "#f6eee0", "nose": "#211a19", "dark": "#332925"}


def gaze(t, row, iris=None):
    """The eye of one that looks ahead: at the edge of the front of its head, and round the corner by its dark rim, so that
    it is one eye from anywhere. Two texels wide, or three with an `iris`, its pupil a slit in the middle."""
    r = t.frow - FINE * row
    if not 0 <= r < FINE:
        return None
    if side(t):
        return ("eye", 0.25) if t.ffront == 0 else None
    f = min(t.fcol, t.fw - 1 - t.fcol)
    if t.face != "north" or f >= (3 if iris else 2):
        return None
    if (r, f) == (0, 0):
        return "glint", 0.9
    return (iris, 0.62) if iris and f != 1 else ("eye", 0.25)


def blobs(t, size, wide, seed=0):
    """Whether the texel is in one of the round spots strewn on the coat, one about every `size` texels, `wide` across."""
    a, b, face = across(t)
    for i in (a // size - 1, a // size, a // size + 1):
        for j in (b // size - 1, b // size, b // size + 1):
            x, y = (i + 0.2 + 0.6 * chance(i, j, face, seed)) * size, (j + 0.2 + 0.6 * chance(i, j, face, seed + 1)) * size
            if (a - x) ** 2 + (b - y) ** 2 < (wide * (0.6 + 0.6 * chance(i, j, face, seed + 2)) / 2) ** 2:
                return True
    return False


def arc(a, name, bone, start, parts, wide, paint, out=0):
    """A horn of a few boxes one after the other from `start`: `parts` are how long each is and how far it leans back, in degrees."""
    x, y, z = start
    for k, (long, back) in enumerate(parts):
        w = max(wide - 0.12 * k, 1) / 2
        a.pair(f"{name}{k}", bone, (x - w, x + w, y - 0.2, y + long, z - w, z + w), paint, tilt=(back, 0, -out), about=(x, y, z))
        u, v = math.radians(back), math.radians(out)
        x, y, z = x + long * math.cos(u) * math.sin(v), y + long * math.cos(u) * math.cos(v), z + long * math.sin(u)
    return x, y, z


def jagged(t, deep=2.0):
    """As `ragged`, for a border that goes up and down the animal: it changes from one lock to the one under it."""
    row = math.floor(-t.y * FINE) if t.face not in ("up", "down") else math.floor(t.x * FINE)
    return deep * (0.4 * chance(row, 9) + 0.6 * chance(row // 3, 11))


def paws(coat, sock, sock_to=0.5, claw=None):
    def paint(t):
        if claw and t.y < 1 and t.face == "north" and t.fcol % 2:
            return claw, 0.6
        if t.y < sock_to * t.box.h - ragged(t):
            return sock, 0.52
        return coat, 0.44 if t.face == "south" else 0.53
    return paint


# ------------------------------------------------------------------ bears
def bear():
    a = Beast("bear", {**INK, "coat": "#7b5338", "deep": "#4c3325", "pale": "#ac8459", "claw": "#cdbb99", "ear": "#5d4030"}, hair(0.09, 3))
    a.bone("body", "root", (0, 13, 0)), a.bone("neck", "body", (0, 16, -9)), a.bone("head", "neck", (0, 17, -13)), a.bone("tail", "body", (0, 16, 12))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 10.5 + ragged(t, 2):
            return "deep", 0.6
        if t.face == "up" and abs(t.x) < 2.4 - ragged(t, 1) or side(t) and t.z < -7.5 + jagged(t, 5) and t.y < 17.5 - ragged(t, 3):
            return "deep", 0.76
        return ("pale" if side(t) and t.y > 17.6 + ragged(t, 2) else "coat"), 0.55
    a.box("chest", "body", (-6, 6, 8, 20, -11, 1), coat)
    a.box("rump", "body", (-6.5, 6.5, 8.5, 19, 1, 12), coat)
    a.box("hump", "body", (-5, 5, 19.6, 21.6, -10, -0.5), lambda t: ("pale" if t.face != "up" else "coat", 0.56))
    a.box("nape", "neck", (-3.7, 3.7, 10.5, 19.4, -14.5, -9.5), lambda t: ("deep" if t.y < 13 + ragged(t, 2) else "coat", 0.62), tilt=(-6, 0, 0))

    def head(t):
        if found := gaze(t, 3):
            return found
        if t.face == "north" and t.row > 3 or t.face == "up" and abs(t.x) < 1.5:
            return "pale", 0.5
        return ("deep" if side(t) and t.front > 4 - ragged(t, 1.6) else "coat"), 0.6
    a.box("face", "head", (-4, 4, 12, 20, -20, -13), head)

    def muzzle(t):
        if t.face == "north" and t.row < 2 and 0 < t.col < t.w - 1 or t.face == "up" and t.row == 0:
            return "nose", 0.6 if t.row == 0 else 0.4
        if t.face == "north" and t.row == 3 or side(t) and t.row == 3:
            return "deep", 0.4
        return "pale", 0.6
    a.box("muzzle", "head", (-2, 2, 12, 16, -24, -20), muzzle)
    a.pair("ear", "head", (2.2, 4.7, 19.2, 21.9, -17.4, -15.9), lambda t: ("ear", 0.42) if t.face == "north" and t.row and 0 < t.col < t.w - 1 else ("coat", 0.6),
           tilt=(0, 0, -10), about=(3.5, 19, -16))
    a.box("stub", "tail", (-1.5, 1.5, 13.5, 16.5, 11.8, 13.3), plain("deep"))
    p = paws("coat", "deep", 0.75, "claw")
    a.leg("front", 3.4, -7, 10, 5, p, w=5, d=5), a.leg("hind", 3.7, 7.6, 10, 5, p, w=5, d=5, back=True)
    a.gait = dict(walk=22, run=36, bob=0.6, rears=62)
    return a


def polar_bear():
    a = Beast("polar_bear", {**INK, "coat": "#ece4d0", "deep": "#c9bb9b", "pale": "#f7f2e6", "claw": "#3a3433", "ear": "#8d8176"}, hair(0.055, 3))
    a.bone("body", "root", (0, 14, 0)), a.bone("neck", "body", (0, 18, -11)), a.bone("head", "neck", (0, 21, -17)), a.bone("tail", "body", (0, 17, 13))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 11 + ragged(t, 2.4):
            return "deep", 0.62
        return ("pale" if t.face == "up" else "coat"), 0.57
    a.box("chest", "body", (-6, 6, 9, 21, -12, 1), coat)
    a.box("rump", "body", (-6.8, 6.8, 9.5, 22, 1, 13), coat)
    a.box("nape", "neck", (-3.5, 3.5, 13, 22, -19, -11), lambda t: ("deep" if t.face == "down" or t.y < 14 + ragged(t, 1.4) else "coat", 0.6), tilt=(12, 0, 0), about=(0, 17, -11))

    def head(t):
        if found := gaze(t, 2):
            return found
        return ("deep" if side(t) and t.row > 4 else "coat"), 0.62
    a.box("face", "head", (-3.3, 3.3, 17.5, 24, -24, -18), head)

    def muzzle(t):
        if t.face == "north" and t.row < 2 and 0 < t.col < t.w - 1 or t.face == "up" and t.row == 0:
            return "nose", 0.6 if t.row == 0 else 0.4
        if side(t) and t.row == 2 or t.face == "north" and t.row == 2:
            return "ear", 0.5
        return "coat", 0.6
    a.box("muzzle", "head", (-2, 2, 17.5, 21, -29, -24), muzzle)
    a.pair("ear", "head", (2.2, 4.2, 23.2, 25.2, -20.5, -19.3), lambda t: ("ear", 0.55) if t.face == "north" and t.row else ("coat", 0.6), tilt=(0, 0, -14), about=(3, 23.5, -20))
    a.box("stub", "tail", (-1.5, 1.5, 15, 18, 12.8, 14.3), plain("coat"))
    p = paws("coat", "coat", 0.5, "claw")
    a.leg("front", 3.3, -7.6, 11, 5.5, p, w=5, d=5), a.leg("hind", 3.9, 8.4, 11, 5.5, p, w=5, d=6, back=True)
    a.gait = dict(walk=21, run=36, bob=0.6, rears=60)
    return a


# ------------------------------------------------------------------ small hunters
def raccoon():
    a = Beast("raccoon", {**INK, "coat": "#8a8178", "deep": "#514a46", "white": "#e6dfd0", "mask": "#2b2526", "iris": "#b9854a", "ear": "#5b504a"}, hair(0.10, 2))
    a.bone("body", "root", (0, 6, 0)), a.bone("head", "body", (0, 8, -4)), a.bone("tail", "body", (0, 7, 6.5)), a.bone("tail_end", "tail", (0, 6.5, 11.5))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 4.6 + ragged(t, 1.6):
            return "white", 0.36
        return ("deep" if t.face == "up" and abs(t.x) < 2 or side(t) and t.y > 9.4 - ragged(t, 1.4) else "coat"), 0.58
    a.box("chest", "body", (-3.2, 3.2, 3, 9.5, -4.5, 0.5), coat)
    a.box("rump", "body", (-4, 4, 3, 11, 0.5, 6.8), coat)

    def head(t):
        # White brows, the mask from one cheek to the other, white cheeks.
        if found := gaze(t, 2, "iris"):
            return found
        if t.face == "north":
            return ("deep", 0.7) if t.row == 0 else ("mask", 0.5) if t.row in (2, 3) else ("white", 0.62)
        if side(t):
            if t.row in (2, 3) and t.front < 3.4 - jagged(t, 1) - (t.row == 2):
                return "mask", 0.5
            return ("white" if t.row > 1 and t.front < 4 else "coat"), 0.6
        return ("deep" if abs(t.x) < 1 else "coat"), 0.62
    a.box("face", "head", (-3.5, 3.5, 5.5, 10.8, -8.8, -4.3), head)

    def muzzle(t):
        if t.face == "north" and t.row == 0 and t.col == 1 or t.face == "up" and t.row == 0 and t.col == 1:
            return "nose", 0.5
        return ("mask" if t.face == "up" and t.col == 1 else "white"), 0.6
    a.box("muzzle", "head", (-1.5, 1.5, 5.6, 7.9, -11.2, -8.8), muzzle)
    a.pair("ear", "head", (1.7, 3.9, 10, 12.6, -6.9, -5.8), lambda t: ("ear", 0.5) if t.face == "north" and t.row and 0 < t.col < t.w else ("white", 0.6),
           tilt=(0, 0, -16), about=(2.7, 10.4, -6.3))
    ring = lambda t: ("mask" if math.floor((t.z - 6.5) / 1.7) % 2 else "coat", 0.56)
    a.box("brush", "tail", (-1.6, 1.6, 5.2, 8.4, 6.4, 12.4), ring, tilt=(20, 0, 0), about=(0, 7, 6.5))
    a.box("brush_end", "tail_end", (-1.2, 1.2, 4.1, 6.5, 11.6, 16), lambda t: ("mask", 0.5) if t.z > 14.4 else ring(t), tilt=(8, 0, 0), about=(0, 5.3, 11.6))
    p = paws("deep", "mask", 0.55)
    a.leg("front", 2, -2.8, 4, 2, p, w=2, d=2), a.leg("hind", 2.6, 4.6, 4, 2, p, w=2, d=3, back=True)
    a.gait = dict(walk=28, run=44, bob=0.6, rears=62)
    return a


def vulpine(name, ramps, leg, round_, socks):
    """A small one of the dogs' kind. `round_`: thick fur, a short muzzle, small ears."""
    a = Beast(name, {**INK, "iris": "#d99434", **ramps}, hair(0.08, 3))
    y, r = leg - 7, 1 if round_ else 0
    a.bone("body", "root", (0, 9 + y, 0)), a.bone("neck", "body", (0, 11 + y, -4.5)), a.bone("head", "neck", (0, 12.5 + y, -7))
    a.bone("tail", "body", (0, 11 + y, 6.4)), a.bone("tail_end", "tail", (0, 9.5 + y, 12))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 7 + y + ragged(t, 1.6):
            return "white", 0.52
        return ("deep" if t.face == "up" and abs(t.x) < 1.6 - ragged(t, 0.6) else "coat"), 0.58
    a.box("chest", "body", (-2.6 - r * 0.6, 2.6 + r * 0.6, 5.8 + y, 12.2 + y + r * 0.6, -5.5, 1), coat)
    a.box("loins", "body", (-2.2 - r * 0.6, 2.2 + r * 0.6, 6.2 + y, 11.7 + y + r * 0.6, 1, 6.6), coat)
    a.box("ruff", "neck", (-2.9 - r * 0.3, 2.9 + r * 0.3, 7 + y, 13.4 + y, -7.8, -4.4),
          lambda t: ("white" if t.face == "north" or t.y < 9 + y + ragged(t, 1.8) else "coat", 0.6), tilt=(-10, 0, 0))

    def head(t):
        if found := gaze(t, 2, "iris"):
            return found
        if t.face == "north":
            return ("white", 0.62) if t.row > 2 and t.col not in (2, 3) or t.row > 1 and t.col in (0, 5) else ("coat", 0.66)
        if side(t):
            return ("white" if t.row > 2 + (t.front > 2) else "coat"), 0.6
        return ("white" if t.face == "down" else "coat"), 0.63
    a.box("face", "head", (-3, 3, 10.5 + y, 15.6 + y, -11.4, -7), head)
    tip = -15.4 + r * 1.2

    def muzzle(t):
        if t.face == "north" and t.row == 0 or t.face == "up" and t.frow < 2:
            return "nose", 0.55
        return ("coat" if t.face == "up" or side(t) and t.row == 0 else "white"), 0.63
    a.box("muzzle", "head", (-1.1 - r * 0.3, 1.1 + r * 0.3, 10.6 + y, 12.8 + y, tip, -11.4), muzzle)
    up = 15 + y
    a.pair("ear", "head", (1, 3.2, up, up + (2.4 if round_ else 3.9), -9.2, -8.1),
           lambda t: ("white" if round_ else "ear", 0.5) if t.face == "north" and t.row and 0 < t.col < t.w else ("dark" if not round_ and t.y > up + 1.6 else "coat", 0.6),
           tilt=(0, 0, -10), about=(2, up, -8.6))
    a.box("brush", "tail", (-2 - r * 0.3, 2 + r * 0.3, 9 + y, 13 + y, 6.2, 12.4), lambda t: ("coat" if t.face != "down" else "deep", 0.57), tilt=(30, 0, 0), about=(0, 11 + y, 6.4))
    a.box("brush_end", "tail_end", (-1.5 - r * 0.3, 1.5 + r * 0.3, 6.2 + y, 9.2 + y, 11.4, 16.6), lambda t: ("white", 0.62) if t.z > 14.4 - jagged(t, 1.8) else ("coat", 0.57),
          tilt=(16, 0, 0), about=(0, 8 + y, 11.6))
    p = paws("coat", socks, 0.62)
    a.leg("front", 1.5 + r * 0.4, -4, leg, leg * 0.5, p, w=2, d=2), a.leg("hind", 1.4 + r * 0.5, 5, leg, leg * 0.55, p, w=2, d=2, back=True)
    a.gait = dict(walk=28, run=50, bob=0.5)
    return a


def fox():
    return vulpine("fox", {"coat": "#c8662c", "deep": "#93431f", "white": "#f0e6d4", "dark": "#2c2322", "ear": "#5b4238"}, 7, False, "dark")


def arctic_fox():
    return vulpine("arctic_fox", {"coat": "#eeebe2", "deep": "#cbc6ba", "white": "#faf8f2", "dark": "#6a625c", "ear": "#b9aea2", "iris": "#c79340"}, 5.6, True, "coat")


def badger():
    a = Beast("badger", {**INK, "coat": "#8f8a83", "deep": "#5c5753", "black": "#292425", "white": "#efe9dc", "claw": "#cbbd9f"}, hair(0.12, 3))
    a.bone("body", "root", (0, 5, 0)), a.bone("head", "body", (0, 6.2, -5)), a.bone("tail", "body", (0, 6.5, 7.6))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 4.2 + ragged(t, 1.8):
            return "black", 0.5
        return ("deep" if t.face == "up" and abs(t.x) < 2 - ragged(t, 1) else "coat"), 0.58
    a.box("chest", "body", (-4.3, 4.3, 2.4, 8.8, -5.4, 1), coat)
    a.box("rump", "body", (-5, 5, 2.4, 9.6, 1, 7.8), coat)

    def head(t):
        # Two black bands from the nose over the eyes to the nape, on white.
        band = 0.8 <= abs(t.x) < 2.1
        if side(t):
            if found := bead(t, 1, 1):
                return found
            return ("black" if t.row in (0, 1) and t.front > 0 or t.row > 3 else "white"), 0.6
        if t.face == "down":
            return "black", 0.5
        return ("black" if band and (t.face != "north" or t.row < 3) else "white"), 0.6
    a.box("face", "head", (-2.6, 2.6, 3.4, 8, -10, -5), head)

    def muzzle(t):
        if t.face == "north" and t.row == 0 or t.face == "up" and t.frow == 0:
            return "nose", 0.55
        return "white", 0.6
    a.box("muzzle", "head", (-1.2, 1.2, 3.5, 5.8, -12.8, -10), muzzle)
    a.pair("ear", "head", (1.6, 3.1, 7.5, 9.1, -6.8, -5.8), lambda t: ("white", 0.62) if t.row == 0 or t.face == "up" else ("black", 0.5), tilt=(0, 0, -12), about=(2.4, 7.6, -6.3))
    a.box("brush", "tail", (-1.5, 1.5, 4.8, 7.4, 7.4, 10.8), lambda t: ("white" if t.z > 9.8 - jagged(t, 1.4) else "coat", 0.56), tilt=(18, 0, 0))
    p = paws("black", "black", 0.5, "claw")
    a.leg("front", 2.6, -3.2, 3.6, 1.8, p, w=3, d=3), a.leg("hind", 3.2, 5, 3.6, 1.8, p, w=3, d=3, back=True)
    a.gait = dict(walk=28, run=42, bob=0.4)
    return a


def quills(t):
    """Spines that lie back, their tips light, dark between them."""
    if t.box.name.startswith(("face", "snout", "ear", "front", "hind")):
        return hair(0.05, 2)(t)
    a, b, face = across(t)
    at = (b + 2 * (a % 3) + int(2 * chance(a, face))) % 4
    return (0.24, 0.10, -0.06, -0.20)[at] + 0.06 * (chance(a, b, face) - 0.5)


def hedgehog():
    a = Beast("hedgehog", {**INK, "spine": "#8b6f54", "coat": "#c7a681", "deep": "#8d6e52", "tip": "#e3d2b0"}, quills)
    a.bone("body", "root", (0, 2.4, 0)), a.bone("head", "body", (0, 2.8, -2))
    a.box("trunk", "body", (-3, 3, 1.2, 6, -2.4, 4.2), lambda t: ("coat" if t.face == "down" or t.face != "up" and t.y < 2.2 else "spine", 0.52))
    a.box("dome", "body", (-2.3, 2.3, 5.9, 7.2, -1.6, 3.3), plain("spine", 0.6))
    # Those that stand out, in rows.
    for k, (x, y, z, back) in enumerate(((1.3, 6.6, -1.1, 40), (0.6, 6.7, 0.7, 48), (1.8, 6.6, 1.3, 52), (0.9, 6.6, 2.7, 62), (2.5, 5.4, -1.2, 46), (2.6, 5.2, 0.9, 54),
                                         (2.5, 5, 3.1, 66), (0.7, 5.2, 4, 74), (1.8, 3.8, 4, 82))):
        a.pair(f"spine{k}", "body", (x - 0.5, x + 0.5, y - 0.6, y + 1, z - 0.5, z + 0.5), lambda t: ("tip", 0.46) if t.face == "up" or t.frow == 0 else ("spine", 0.55),
               tilt=(back, 0, -22), about=(x, y, z))

    def head(t):
        if side(t):
            if found := bead(t, 1, 1):
                return found
        return ("deep" if t.face == "up" else "coat"), 0.6
    a.box("face", "head", (-2, 2, 1.3, 4.6, -4.8, -2), head)
    a.box("snout", "head", (-0.8, 0.8, 1.5, 3, -6.6, -4.8), lambda t: ("nose", 0.5) if t.z < -6 and t.y > 2 or t.face == "north" and t.row == 0 else ("coat", 0.62))
    a.pair("ear", "head", (1.1, 2.3, 4, 5.4, -3.6, -2.6), lambda t: ("deep", 0.5), tilt=(0, 0, -18), about=(1.6, 4.2, -3))
    p = lambda t: ("deep", 0.5)
    a.leg("front", 1.7, -1.4, 1.6, 0.8, p, w=1, d=1), a.leg("hind", 1.9, 2.8, 1.6, 0.8, p, w=1, d=2, back=True)
    a.gait = dict(walk=32, run=46, bob=0.3, curls=True)
    return a


def lynx():
    a = Beast("lynx", {**INK, "coat": "#c09a6c", "deep": "#86633f", "spot": "#4f3a2b", "white": "#efe5d2", "iris": "#d8b04a", "ear": "#cdb291"}, hair(0.06, 2))
    a.bone("body", "root", (0, 12, 0)), a.bone("neck", "body", (0, 14.5, -5.5)), a.bone("head", "neck", (0, 17, -8)), a.bone("tail", "body", (0, 16, 8))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 10.6 + ragged(t, 1.8):
            return "white", 0.52
        if blobs(t, 5, 2.6):
            return "spot", 0.62
        return ("deep" if t.face == "up" and abs(t.x) < 1.4 else "coat"), 0.58
    a.box("chest", "body", (-3, 3, 9, 16.6, -6.5, 1), coat)
    a.box("loins", "body", (-2.6, 2.6, 9.6, 17.4, 1, 8.4), coat)
    a.box("nape", "neck", (-2.4, 2.4, 10.6, 18, -8.8, -5), lambda t: ("white" if t.face == "north" or t.y < 12.5 else "coat", 0.57), tilt=(-12, 0, 0))

    def head(t):
        if found := gaze(t, 2, "iris"):
            return found
        if t.face == "north":
            if t.row < 2 and t.col in (2, 4):
                return "spot", 0.66
            return ("white", 0.62) if t.row > 3 or t.row == 3 and t.col != 3 else ("coat", 0.62)
        if side(t):
            if t.row == 3 and t.front in (1, 2, 3):
                return "spot", 0.62
            return ("white" if t.row > 3 else "coat"), 0.6
        return ("spot" if t.face == "up" and t.frow % 4 == 1 and abs(t.x) < 2.5 else "coat"), 0.62
    a.box("face", "head", (-3.4, 3.4, 14.8, 20.8, -12.6, -7.8), head)
    a.box("muzzle", "head", (-1.6, 1.6, 14.9, 17.4, -14.3, -12.6), lambda t: ("nose", 0.6) if t.row == 0 and t.col == 1 and t.face == "north" else
          ("spot", 0.5) if side(t) and t.row == 1 else ("white", 0.62))
    # The beard of its cheeks, dark at its points.
    a.pair("cheek", "head", (2.8, 4.6, 13.2, 17.8, -11.4, -9.4), lambda t: ("spot", 0.6) if t.y < 13.8 else ("white" if t.face == "north" else "coat", 0.6), tilt=(0, 0, 8), about=(3.4, 17, -10.3))
    ear = dict(tilt=(0, 0, -14), about=(2.4, 20.5, -9.6))
    a.pair("ear", "head", (1.3, 3.6, 20.4, 22.9, -10.2, -9.1), lambda t: ("ear", 0.5) if t.face == "north" and t.row and 0 < t.col < t.w else ("spot" if t.row == 0 else "deep", 0.6), **ear)
    a.pair("ear_tuft", "head", (1.95, 2.95, 22.7, 24.5, -10.1, -9.1), plain("spot", 0.4), **ear)
    a.box("bob", "tail", (-1.1, 1.1, 13.6, 16.2, 7.8, 11.4), lambda t: ("spot" if t.z > 10 else "coat", 0.56), tilt=(24, 0, 0))
    p = lambda t: ("spot", 0.6) if t.y > 4 and blobs(t, 5, 2.4) else paws("coat", "white", 0.3)(t)
    a.leg("front", 1.9, -4.6, 10, 5, p, w=3, d=3), a.leg("hind", 1.7, 6.3, 10.5, 5.8, p, w=3, d=3, back=True)
    a.gait = dict(walk=25, run=48, bob=0.4)
    return a


# ------------------------------------------------------------------ hoofs
def moose():
    a = Beast("moose", {**INK, "coat": "#5f473a", "deep": "#3b2c26", "pale": "#a5937d", "hoof": "#26201e", "antler": "#a58963", "tip": "#e0cfa9", "ear": "#8d7462"}, hair(0.08, 3))
    a.bone("body", "root", (0, 25, 0)), a.bone("neck", "body", (0, 28, -10)), a.bone("head", "neck", (0, 30, -15)), a.bone("tail", "body", (0, 29, 12.4))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 20.5 + ragged(t, 2.4):
            return "deep", 0.6
        return ("pale" if t.face == "up" and t.box.name == "hump" else "deep" if side(t) and t.z < -8.5 + jagged(t, 4) else "coat"), 0.56
    a.box("chest", "body", (-5, 5, 18, 32, -11.5, 0.5), coat)
    a.box("flank", "body", (-4.6, 4.6, 19.5, 30, 0.5, 12.6), coat)
    a.box("hump", "body", (-3, 3, 31.6, 34, -9.5, -1.5), coat)
    a.box("throat", "neck", (-3.2, 3.2, 22, 31.6, -15.5, -10), lambda t: ("deep" if t.y < 25 + ragged(t, 2) else "coat", 0.6), tilt=(-8, 0, 0))

    def head(t):
        if side(t) and (found := eye(t, 2, 1)):
            return found
        return ("deep" if t.face == "up" else "coat"), 0.6
    a.box("face", "head", (-2.8, 2.8, 25.4, 31.6, -21, -14.6), head)

    def nose(t):
        if t.face == "north":
            return ("nose", 0.5) if t.row in (1, 2) and t.col in (0, 4) else ("ear", 0.6)
        if side(t) and t.row == 4 and t.front < 5:
            return "deep", 0.4
        return ("ear" if t.z < -26.6 + jagged(t, 2) else "coat"), 0.58
    # A long nose that hangs over its mouth.
    a.box("muzzle", "head", (-2.5, 2.5, 24.6, 30.2, -29, -20.6), nose, tilt=(-14, 0, 0), about=(0, 29, -20.6))
    a.box("bell", "head", (-1, 1, 19.5, 25.6, -20, -17), plain("deep", 0.5), tilt=(-8, 0, 0))
    a.pair("ear", "head", (2.6, 6.8, 29.6, 31.8, -16.4, -15.3), lambda t: ("ear", 0.5) if t.face == "north" and t.row else ("coat", 0.6), tilt=(0, 0, 8), about=(2.8, 30.4, -15.8))
    horn = lambda t: ("tip", 0.62) if t.box.name.startswith("tine") and t.row < 1 else ("antler", 0.5 + 0.10 * (chance(*across(t)) - 0.5))
    lean = dict(tilt=(0, 0, 26), about=(2, 31, -17.6))
    # A short beam to the side, then the wide palm, its points around it.
    a.pair("beam", "head", (1.6, 7.4, 30.8, 32.6, -18.6, -16.8), horn, **lean)
    a.pair("crown", "head", (7, 14.4, 31.2, 32.7, -22.4, -12.2), horn, **lean)
    for k, (x, z) in enumerate(((13.7, -21.6), (14, -18.6), (14, -15.6), (13.5, -12.8), (9.6, -22))):
        a.pair(f"tine{k}", "head", (x - 0.6, x + 0.6, 31.6, 36 - 0.4 * abs(k - 1), z - 0.6, z + 0.6), horn, **lean)
    a.box("scut", "tail", (-1, 1, 26, 29.6, 12.3, 13.6), plain("deep"))
    p = leg_paint("deep", "pale", "hoof", 0.72)
    a.leg("front", 3, -7.4, 20, 10, p, w=3, d=3), a.leg("hind", 2.9, 9.4, 20.5, 11, p, w=3, d=3, back=True)
    # Its neck is too short for its legs: it eats what stands, not the grass.
    a.gait = dict(walk=22, run=38, bob=0.6, bows=-62, dips=-48)
    return a


def equine(name, ramps, k, ear, long_mane):
    """A horse or one like it, `k` times as large as the horse."""
    a = Beast(name, {**INK, "hoof": "#3a302c", "muzzle": "#4a3d3a", **ramps}, hair(0.045, 3))
    s = lambda *at: tuple(v * k for v in at)
    a.bone("body", "root", s(0, 21, 0)), a.bone("neck", "body", s(0, 24, -8.6)), a.bone("head", "neck", s(0, 33, -15))
    a.bone("tail", "body", s(0, 26, 11))
    fine = name == "horse"

    def coat(t):
        y, z = t.y / k, t.z / k
        if t.face == "down" or not fine and t.face != "up" and y < 17.6 + ragged(t, 2):
            return ("deep" if fine else "white"), 0.6
        if not fine and t.face == "up" and abs(t.x) < 0.8 or not fine and side(t) and -6.5 < z < -5 and y > 19.5:
            return "mane", 0.6
        if fine and t.face != "up" and y < 18 + ragged(t, 2):
            return "deep", 0.72
        return "coat", 0.57
    a.box("chest", "body", s(-4.4, 4.4, 16, 27, -10, 1), coat)
    a.box("rump", "body", s(-4.8, 4.8, 16.5, 27.6, 1, 11), coat)
    lean = dict(tilt=(-34, 0, 0), about=s(0, 24, -8.6))
    a.box("throat", "neck", s(-2.2, 2.2, 20, 35, -12.4, -6), lambda t: ("deep" if t.face == "north" else "coat", 0.62 if t.face == "north" else 0.57), **lean)
    lock = lambda t: ("mane", 0.5 + 0.12 * (t.fcol % 3 == 0) - 0.1 * (t.frow % 5 == 0))
    if long_mane:
        a.box("mane", "neck", s(-0.8, 0.8, 21.5, 36.4, -6.2, -4.6), lock, **lean)
        a.box("mane_side", "neck", s(1.9, 2.9, 24, 35.6, -9, -5.2), lambda t: lock(t) if t.y / k > 24.6 + ragged(t, 2) else ("mane", 0.36), **lean)
    else:
        a.box("mane", "neck", s(-0.8, 0.8, 22.5, 36, -6.2, -4.4), lock, **lean)
    down = dict(tilt=(-34, 0, 0), about=s(0, 33, -15))

    def head(t):
        if side(t) and (found := eye(t, 1 if k < 1 else 2, 1)):
            return found
        if t.face in ("up", "north") and abs(t.x) < 0.9 * k and fine:
            return "blaze", 0.62
        return "coat", 0.6
    a.box("face", "head", s(-2.6, 2.6, 29.4, 35.8, -21, -13.6), head, **down)

    def muzzle(t):
        if t.face == "north" and t.row == 1 and t.col in (0, t.w - 1):
            return "nose", 0.45
        if side(t) and t.row == t.h - 2 and t.front < 3:
            return "nose", 0.5
        if t.face == "up" and abs(t.x) < 0.9 * k and fine and t.z / k > -25:
            return "blaze", 0.62
        return ("muzzle" if t.z / k < -25.2 + jagged(t, 2) else "coat"), 0.6
    a.box("muzzle", "head", s(-2.1, 2.1, 30, 34.8, -27.4, -21), muzzle, **down)
    a.pair("ear", "head", (0.8 * k, 0.8 * k + 1.4, 34.6 * k, 34.6 * k + ear, -15.6 * k, -15.6 * k + 1),
           lambda t: ("muzzle", 0.55) if t.face == "north" and t.row and t.row < t.h - 1 else ("coat" if t.row else "mane", 0.58),
           tilt=(4, 0, -10 if fine else -20), about=s(1.2, 34.6, -15.4))
    if long_mane:
        a.box("forelock", "head", s(-1, 1, 33.4, 37, -17.2, -15.9), lock, tilt=(18, 0, 0), about=s(0, 36, -16))
        a.box("dock", "tail", s(-1.4, 1.4, 11, 26.8, 10.6, 13.2), lock, tilt=(-9, 0, 0))
    else:
        a.box("dock", "tail", s(-0.7, 0.7, 16, 26.4, 10.8, 12.2), plain("coat", 0.5), tilt=(-9, 0, 0))
        a.box("tassel", "tail", s(-1.1, 1.1, 10, 16.4, 10.5, 12.6), lock, tilt=(-9, 0, 0), about=s(0, 26, 11))
    p = leg_paint("coat", "sock" if fine else "white", "hoof", 0.5 if fine else 0.3, 2)
    wide = 3 if fine else 2
    a.leg("front", 2.7 * k, -7 * k, 17 * k, 8.6 * k, p, w=wide, d=wide), a.leg("hind", 2.9 * k, 8.4 * k, 17.4 * k, 9.4 * k, p, w=wide, d=wide + 1, back=True)
    # Its head hangs already: it turns less to have its mouth down.
    a.gait = dict(walk=23, run=44, bob=0.6, dips=-32)
    return a


def horse():
    return equine("horse", {"coat": "#8b5231", "deep": "#613622", "mane": "#2b2220", "sock": "#332825", "blaze": "#efe6d6"}, 1.0, 3.4, True)


def donkey():
    return equine("donkey", {"coat": "#8d857c", "deep": "#625b55", "mane": "#3f3835", "white": "#e4dccb", "muzzle": "#ded5c4"}, 0.78, 6.6, False)


def caprine(name, ramps, k, horns, wide, beard):
    a = Beast(name, {**INK, "horn": "#8f7d62", "groove": "#5c4d3b", "tip": "#4a3d30", "hoof": "#2b2422", "ear": "#c99f8a", **ramps}, hair(0.075, 3))
    s = lambda *at: tuple(v * k for v in at)
    a.bone("body", "root", s(0, 13, 0)), a.bone("neck", "body", s(0, 15.4, -6.4)), a.bone("head", "neck", s(0, 21, -9.4)), a.bone("tail", "body", s(0, 17, 8))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < (10.6 + ragged(t, 1.8)) * k:
            return "belly", 0.52
        if t.face == "up" and abs(t.x) < 1.2 * k or side(t) and t.y > 16.6 * k - ragged(t, 1.6):
            return "deep", 0.7
        return "coat", 0.57
    a.box("chest", "body", s(-3.6, 3.6, 9.4, 17.8, -7.6, 1), coat)
    a.box("rump", "body", s(-3.2, 3.2, 9.8, 17.4, 1, 8), coat)
    a.box("throat", "neck", s(-1.9, 1.9, 13, 23, -9, -4.8), lambda t: ("belly" if t.face == "north" and beard else "coat", 0.56), tilt=(-24, 0, 0), about=s(0, 15.4, -6.4))

    def head(t):
        if side(t):
            if found := eye(t, 1, 1, "deep", "amber"):
                return found
            if t.row == 3 and t.front < 3:
                return "belly", 0.6
        return ("deep" if t.face == "up" else "coat"), 0.62
    a.box("face", "head", s(-2.4, 2.4, 19.6, 24.6, -14.2, -9), head)
    a.box("muzzle", "head", s(-1.7, 1.7, 19.4, 22.6, -17.4, -14.2), lambda t: ("nose", 0.55) if t.face == "north" and t.row < 1 or t.face == "up" and t.frow < 2 else
          ("deep", 0.45) if side(t) and t.row == t.h - 1 else ("belly", 0.6))
    if beard:
        a.box("beard", "head", s(-0.8, 0.8, 15.4, 19.7, -15.8, -14), lambda t: ("belly", 0.6 - 0.05 * t.row))
    a.pair("ear", "head", s(2.2, 5.6, 21.8, 23.6, -11, -9.9), lambda t: ("ear", 0.55) if t.face == "north" and t.row else ("coat", 0.58), tilt=(0, 0, -14 if name.startswith("ibex") else 16), about=s(2.4, 22.6, -10.4))
    ring = lambda t: ("groove" if t.frow % 4 == 0 and t.face != "south" else "horn", 0.62 if t.face == "north" else 0.52)
    arc(a, "horn", "head", s(1.4, 24.2, -11.4), horns, wide, ring, 9)
    a.box("scut", "tail", s(-0.9, 0.9, 16.4, 19.4, 7.6, 9), lambda t: ("deep" if t.face != "south" else "belly", 0.58), tilt=(26, 0, 0))
    p = leg_paint("coat", "deep" if name.startswith("ibex") else "belly", "hoof", 0.55, 1.5)
    a.leg("front", 2.1 * k, -5.2 * k, 10 * k, 5 * k, p, w=2, d=2), a.leg("hind", 1.9 * k, 6 * k, 10.4 * k, 5.6 * k, p, w=2, d=2, back=True)
    a.gait = dict(walk=25, run=44, bob=0.5)
    return a


def goat():
    return caprine("goat", {"coat": "#e2d9c6", "deep": "#b9ab92", "belly": "#f3eee2", "amber": "#c99a4a"}, 0.95, [(2.6, 14), (2.4, 38), (2.2, 60)], 1.6, True)


def ibex():
    return caprine("ibex", {"coat": "#8b745c", "deep": "#54443a", "belly": "#cdbca0", "amber": "#d0a050"}, 1.08, [(3.6, -6), (3.6, 16), (3.6, 40), (3.4, 64), (3, 90)], 2.3, True)


def reindeer():
    a = Beast("reindeer", {**INK, "coat": "#7f6b59", "deep": "#54453a", "pale": "#ddd3c1", "hoof": "#2a2321", "antler": "#8a6f52", "tip": "#d9c6a0", "ear": "#b9a690"}, hair(0.07, 3))
    a.bone("body", "root", (0, 17, 0)), a.bone("neck", "body", (0, 19, -8)), a.bone("head", "neck", (0, 24, -13)), a.bone("tail", "body", (0, 21, 10))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 14 + ragged(t, 2):
            return "pale", 0.5
        if side(t) and t.y < 16 + ragged(t, 1.6) or t.face == "up" and abs(t.x) < 1.4:
            return "deep", 0.66
        if side(t) and t.z < -7.6 + jagged(t, 3.4) or t.face == "south" and abs(t.x) < 2.4:
            return "pale", 0.52
        return "coat", 0.57
    a.box("chest", "body", (-4.2, 4.2, 12.6, 22.6, -9, 1), coat)
    a.box("flank", "body", (-3.8, 3.8, 13.2, 22, 1, 10), coat)
    a.box("throat", "neck", (-2.4, 2.4, 14.6, 25.4, -12, -6.6), lambda t: ("pale", 0.56 if t.y > 17 else 0.5), tilt=(-26, 0, 0), about=(0, 19, -8))
    a.box("ruff", "neck", (-1.4, 1.4, 11.6, 20.4, -13.6, -11), lambda t: ("pale", 0.62 - 0.02 * t.row), tilt=(-10, 0, 0))

    def head(t):
        if side(t) and (found := eye(t, 1, 1)):
            return found
        return ("deep" if t.face != "down" else "pale"), 0.74
    a.box("face", "head", (-2.5, 2.5, 22, 27.2, -18.4, -13), head)
    a.box("muzzle", "head", (-1.9, 1.9, 22, 25.6, -22.6, -18.4), lambda t: ("nose", 0.5) if t.face == "north" and t.row == 0 and t.col in (0, t.w - 1) else ("pale" if t.z < -20.8 + jagged(t, 1.4) or t.row > 2 else "deep", 0.66))
    a.pair("ear", "head", (2.2, 5.6, 24.8, 26.6, -14.6, -13.5), lambda t: ("ear", 0.55) if t.face == "north" and t.row else ("deep", 0.66), tilt=(0, 0, 12), about=(2.4, 25.6, -14))
    horn = lambda t: ("tip", 0.6) if t.box.name.startswith("tine") and t.row < 1 or t.box.name.startswith("crown") and t.row < 1 else ("antler", 0.54)
    # Each goes back and out, then bends up and forward; one point over the brow.
    x, y, z = arc(a, "beam", "head", (1.3, 26.8, -15.4), [(4.4, 34), (4.6, 20)], 1.3, horn, 24)
    ex, ey, ez = arc(a, "crown", "head", (x, y, z), [(4.6, -14), (4, -34)], 1.1, horn, 10)
    a.pair("tine", "head", (0.8, 1.8, 27, 31, -16.6, -15.6), horn, tilt=(-52, 0, 0), about=(1.3, 27.2, -16.1))
    a.pair("tine_back", "head", (x - 0.5, x + 0.5, y - 0.4, y + 3, z - 0.5, z + 0.5), horn, tilt=(62, 0, -14), about=(x, y, z))
    a.pair("tine_top", "head", (ex - 0.5, ex + 0.5, ey - 3.4, ey + 0.4, ez + 0.6, ez + 1.6), horn, tilt=(24, 0, -20), about=(ex, ey - 3.2, ez + 1.1))
    a.box("scut", "tail", (-1, 1, 18, 21.6, 9.8, 11), lambda t: ("deep" if t.row == 0 else "pale", 0.62), tilt=(-10, 0, 0))
    p = leg_paint("deep", "pale", "hoof", 0.22)
    a.leg("front", 2.6, -6.2, 13.6, 6.6, p, w=2, d=3), a.leg("hind", 2.4, 7.8, 14, 7.6, p, w=2, d=3, back=True)
    a.gait = dict(walk=24, run=44, bob=0.6)
    return a


# ------------------------------------------------------------------ the small
def rodent(name, ramps, k, ear, tail, long):
    a = Beast(name, {**INK, "pink": "#d9988c", **ramps}, hair(0.06, 2))
    s = lambda *at: tuple(v * k for v in at)
    a.bone("body", "root", s(0, 1.6, 0)), a.bone("head", "body", s(0, 2.4, -1.6)), a.bone("tail", "body", s(0, 1.5, long))
    a.bone("tail_end", "tail", (0, 1.2 * k, long * k + tail / 2))

    def coat(t):
        return ("belly" if t.face == "down" or t.face != "up" and t.y < 1.1 * k + ragged(t, 0.6) else "deep" if t.face == "up" and abs(t.x) < 0.6 * k else "coat"), 0.58
    a.box("rump", "body", s(-1.6, 1.6, 0.6, 3.8, 0, long), coat)
    a.box("chest", "body", s(-1.3, 1.3, 0.6, 3.3, -1.9, 0), coat)

    def head(t):
        if side(t) and (found := bead(t, 1 if k > 1 else 0, 1 if k > 1 else 0)):
            return found
        return ("belly" if t.face == "down" or t.row > 1 and k < 1.2 else "coat"), 0.62
    a.box("face", "head", s(-1.2, 1.2, 0.9, 3.4, -4.1, -1.7), head)
    a.box("snout", "head", (-0.6 * k, 0.6 * k, 1 * k, 1 * k + 1.1 * k, -4.1 * k - 1.2 * k, -4.1 * k), lambda t: ("pink", 0.6) if t.z < -4.1 * k - 0.7 * k else ("coat", 0.66))
    a.pair("ear", "head", (0.5 * k, 0.5 * k + ear, 2.9 * k, 2.9 * k + ear, -2.6 * k, -2.6 * k + 1), lambda t: ("pink", 0.56) if t.face == "north" and 0 < t.fcol < t.fw - 1 and t.frow else ("coat", 0.58),
           tilt=(0, 0, -20), about=s(0.9, 3, -2.2))
    a.box("whip", "tail", (-0.5, 0.5, 0.9 * k, 0.9 * k + 1, long * k - 0.3, long * k + tail / 2), plain("pink", 0.52), tilt=(6, 0, 0))
    a.box("whip_end", "tail_end", (-0.4, 0.6, 0.6 * k, 0.6 * k + 1, long * k + tail / 2 - 0.4, long * k + tail), plain("pink", 0.46), tilt=(-6, 0, 0))
    p = lambda t: ("pink", 0.55)
    a.leg("front", 0.9 * k, -1.1 * k, 1 * k, 0.5 * k, p, w=1, d=1), a.leg("hind", 1.2 * k, 1.9 * k, 1 * k, 0.5 * k, p, w=1, d=max(1, round(1.4 * k)), back=True)
    a.gait = dict(walk=34, run=50, bob=0.25, rears=58)
    return a


def mouse():
    return rodent("mouse", {"coat": "#a07f5f", "deep": "#755a43", "belly": "#ece2d1"}, 1.0, 1.7, 6, 2.7)


def rat():
    return rodent("rat", {"coat": "#7b6a5b", "deep": "#53463c", "belly": "#b3a491", "pink": "#c98b7f"}, 1.55, 1.6, 9, 3.6)


def marmot():
    a = Beast("marmot", {**INK, "coat": "#a67f52", "deep": "#6d4f36", "pale": "#d6b98a", "black": "#3a2d28", "tooth": "#f0e2bd"}, hair(0.10, 2))
    a.bone("body", "root", (0, 5, 0)), a.bone("head", "body", (0, 8, -4)), a.bone("tail", "body", (0, 5, 6.6))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 3.8 + ragged(t, 1.6):
            return "pale", 0.5
        return ("deep" if t.face == "up" or t.y > 8.6 - ragged(t, 1.6) else "coat"), 0.62
    a.box("chest", "body", (-3.6, 3.6, 2, 9.4, -4.4, 1.2), coat)
    a.box("rump", "body", (-4.4, 4.4, 1.8, 10, 1.2, 7), coat)

    def head(t):
        if side(t):
            if found := eye(t, 1, 1, "black"):
                return found
            return ("pale" if t.row > 2 else "black" if t.row == 0 else "coat"), 0.62
        if t.face == "north":
            return ("black" if t.row == 0 else "pale" if t.row > 2 else "coat"), 0.6
        return ("black" if t.face == "up" else "coat"), 0.62
    a.box("face", "head", (-3, 3, 5.8, 10.8, -9, -4.2), head)

    def muzzle(t):
        if t.face == "north" and t.row == 0 and t.col == 1 or t.face == "up" and t.row == 0 and t.col == 1:
            return "nose", 0.5
        if t.face == "north" and t.row == 1 and t.fcol in (2, 3) and t.frow == 3:
            return "tooth", 0.7
        return "pale", 0.62
    a.box("muzzle", "head", (-1.6, 1.6, 6, 8.4, -10.8, -9), muzzle)
    a.pair("ear", "head", (2, 3.5, 9.8, 11.5, -6, -4.9), plain("deep", 0.55), tilt=(0, 0, -16), about=(2.6, 10, -5.4))
    a.box("brush", "tail", (-1.5, 1.5, 3.4, 6.2, 6.7, 12), lambda t: ("black" if t.z > 10.4 - jagged(t, 1.6) else "deep", 0.58), tilt=(12, 0, 0))
    p = paws("coat", "deep", 0.6)
    a.leg("front", 2.3, -2.8, 3, 1.5, p, w=2, d=2), a.leg("hind", 2.8, 4.4, 3, 1.5, p, w=2, d=3, back=True)
    a.gait = dict(walk=30, run=44, bob=0.5, rears=70)
    return a


def salamander():
    a = Beast("salamander", {**INK, "coat": "#2e2a2c", "deep": "#1c191b", "spot": "#efb42e", "belly": "#4f4744"}, shell_grain)
    a.bone("body", "root", (0, 1.6, 0)), a.bone("head", "body", (0, 1.9, -3.6)), a.bone("tail", "body", (0, 1.8, 3.6)), a.bone("tail_end", "tail", (0, 1.6, 7.6))

    def coat(t):
        if t.face == "down":
            return "belly", 0.5
        return ("spot", 0.62) if blobs(t, 5, 3.6, 40) else ("coat", 0.62)
    a.box("trunk", "body", (-1.9, 1.9, 0.6, 3.1, -4, 4), coat)

    def head(t):
        if side(t) and (found := bead(t, 1, 0)):
            return found
        # A yellow patch over each eye.
        if t.face == "up" and abs(t.x) > 1 and -6.6 < t.z < -4:
            return "spot", 0.64
        return ("belly" if t.face == "down" or t.face == "north" and t.row else "coat"), 0.6
    a.box("face", "head", (-2.2, 2.2, 0.8, 2.9, -7.4, -4), head)
    a.box("whip", "tail", (-1.1, 1.1, 0.8, 2.8, 4, 8), coat)
    a.box("whip_end", "tail_end", (-0.6, 0.6, 0.9, 2.2, 8, 12), coat)
    p = lambda t: ("spot" if t.y > 0.9 and chance(*across(t)) > 0.6 else "coat", 0.56)
    a.leg("front", 2.2, -2.6, 1.7, 0.8, p, w=1, d=1), a.leg("hind", 2.2, 2.8, 1.7, 0.8, p, w=1, d=1, back=True)
    a.gait = dict(walk=36, run=46, bob=0.1)
    return a


def all_wilds():
    return [bear(), polar_bear(), moose(), reindeer(), horse(), donkey(), ibex(), goat(), lynx(), fox(), arctic_fox(), raccoon(), badger(), marmot(), hedgehog(), rat(), mouse(), salamander()]
