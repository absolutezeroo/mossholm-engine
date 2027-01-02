"""The other sex and the young of the animals of `wilds.py`, drawn the same way. A young one has shapes of its own, as those of
`families.py`: a large round head, a short muzzle, long legs or none to speak of."""
import math

from beasts import COATS, Beast, across, bead, chance, eye, hair, leg_paint, plain, ragged, side
from families import without
from wilds import INK, caprine, gaze, jagged, moose, paws

for young, grown in {"bear_cub": "bear", "fox_cub": "fox", "arctic_fox_cub": "arctic_fox", "lynx_kitten": "lynx", "foal": "horse", "donkey_foal": "donkey", "kid": "goat",
                     "reindeer_calf": "reindeer"}.items():
    COATS[young] = COATS[grown]


# ------------------------------------------------------------------ the other sex
def moose_cow():
    a = without(moose(), "beam", "crown", "tine", "bell")
    a.name = "moose_cow"
    a.ramps.update(coat="#6d5342", deep="#48362d")
    return a


def ibex_doe():
    return caprine("ibex_doe", {"coat": "#a08768", "deep": "#6b5544", "belly": "#d8c8ac", "amber": "#d0a050"}, 0.96, [(2.2, 6), (2, 26)], 1.3, False)


# ------------------------------------------------------------------ on long legs
def leggy(name, ramps, leg, trunk, neck, skull, snout, ear, coat, head, muzzle, sock=None, grain=None):
    """`trunk`: half its width, its height, its length; `neck`: half its width, how long, how far it leans; `skull` and `snout`:
    width, height, depth; `ear`: length, tilt."""
    a = Beast(name, {**INK, **ramps}, grain or hair(0.055, 2))
    half, high, long = trunk
    low, back, front = leg - 1, leg - 1 + high, -long / 2
    thin, tall, lean = neck
    root = (0, back - 2, front + 1.2)
    top = (0, root[1] + (tall - 2.4) * math.cos(math.radians(lean)), root[2] - (tall - 2.4) * math.sin(math.radians(lean)))
    a.bone("body", "root", (0, leg + 1, 0)), a.bone("neck", "body", root), a.bone("head", "neck", top), a.bone("tail", "body", (0, back - 1, long / 2))
    a.box("trunk", "body", (-half, half, low, back, front, long / 2), lambda t: coat(t, low, back))
    a.box("throat", "neck", (-thin, thin, root[1] - 2, root[1] - 2 + tall, root[2] - 1.5, root[2] + 1.5), lambda t: coat(t, low - 9, 99), tilt=(-lean, 0, 0), about=root)
    w, h, d = skull
    y, z = top[1] - 1.4, top[2] + 1.6
    a.box("face", "head", (-w / 2, w / 2, y, y + h, z - d, z), head)
    sw, sh, sd = snout
    a.box("muzzle", "head", (-sw / 2, sw / 2, y + 0.1, y + 0.1 + sh, z - d - sd, z - d), muzzle)
    size, tilt = ear
    a.pair("ear", "head", (w / 2 - 1.6, w / 2 + 0.4, y + h - 0.6, y + h - 0.6 + size, z - 2.2, z - 1.2),
           lambda t: ("pink", 0.55) if t.face == "north" and t.row and 0 < t.fcol < t.fw - 1 else ("deep" if t.row == 0 else "coat", 0.57), tilt=(0, 0, -tilt), about=(w / 2 - 0.8, y + h - 0.4, z - 1.7))
    p = leg_paint("coat", sock, "hoof", 0.4, 1)
    x = half - 1.2
    a.leg("front", x, front + 1.7, leg, leg * 0.5, p, w=2, d=2), a.leg("hind", x, long / 2 - 1.8, leg, leg * 0.55, p, w=2, d=2, back=True)
    a.gait = dict(walk=27, run=48, bob=0.8)
    a.at = dict(root=root, back=back, tail=long / 2, brow=(y + h, z - d), lean=lean, tall=tall, thin=thin, chin=(y, z - d - sd))
    return a


def over(belly, spine="deep", border=1.6):
    """A coat with a paler belly and a darker back."""
    def coat(t, low, back):
        if belly and (t.face == "down" or t.face != "up" and t.y < low + border + ragged(t, 1.6)):
            return belly, 0.54
        return (spine if t.face == "up" and abs(t.x) < 0.9 else "coat"), 0.57
    return coat


def looks_aside(row=1, col=1, blaze=None, lid="dark"):
    def head(t):
        if side(t) and (found := eye(t, col, row, lid)):
            return found
        if blaze and t.face in ("north", "up") and abs(t.x) < 0.9:
            return blaze, 0.62
        return "coat", 0.6
    return head


def nosed(tip, bridge="coat", deep=1.0):
    """A muzzle: two nostrils, `tip` around them, `bridge` behind."""
    def muzzle(t):
        # One texel each: larger, they would look like eyes.
        if t.face == "north" and t.frow == 2 and t.fcol in (1, t.fw - 2):
            return "nose", 0.4
        front = t.box.b[4]
        return (tip if t.face in ("north", "down") or t.z < front + deep + jagged(t, 1) else bridge), 0.62
    return muzzle


HOOF = {"hoof": "#33291f", "pink": "#c79a88"}


def foal():
    a = leggy("foal", {**HOOF, "coat": "#9a6440", "deep": "#6d4530", "mane": "#3a2d29", "sock": "#4a3a34", "blaze": "#efe6d6", "muzzle": "#5a4a44"}, 13.4, (2.7, 6.6, 11.6),
              (1.6, 9.6, 34), (4.6, 5, 4.8), (3.4, 3.2, 3.4), (2.6, 10), over(None), looks_aside(blaze="blaze"), nosed("muzzle"), "sock")
    at = a.at
    y, z = at["root"][1], at["root"][2]
    # Its mane stands up, its tail is a tuft.
    a.box("mane", "neck", (-0.6, 0.6, y, y + at["tall"] - 1, z + 1.3, z + 2.5), lambda t: ("mane", 0.5 + 0.14 * (t.frow % 3 == 0)), tilt=(-at["lean"], 0, 0), about=at["root"])
    a.box("tuft", "tail", (-0.9, 0.9, at["back"] - 6, at["back"] - 0.4, at["tail"] - 0.3, at["tail"] + 1.4), lambda t: ("mane", 0.5 + 0.12 * (t.fcol % 2)), tilt=(-12, 0, 0))
    return a


def donkey_foal():
    a = leggy("donkey_foal", {**HOOF, "coat": "#978d82", "deep": "#6c645c", "mane": "#473e3a", "white": "#e6decf"}, 10.6, (2.4, 5.6, 9.6), (1.5, 7, 34), (4.4, 4.6, 4.4), (3.2, 2.8, 2.6),
              (5.2, 16), over("white", "mane"), looks_aside(), nosed("white"), "white", hair(0.09, 2))
    at = a.at
    y, z = at["root"][1], at["root"][2]
    a.box("mane", "neck", (-0.6, 0.6, y, y + at["tall"] - 1, z + 1.3, z + 2.4), plain("mane", 0.5), tilt=(-at["lean"], 0, 0), about=at["root"])
    a.box("whip", "tail", (-0.5, 0.5, at["back"] - 6, at["back"] - 0.6, at["tail"] - 0.3, at["tail"] + 0.7), lambda t: ("mane" if t.y < at["back"] - 4 else "coat", 0.54), tilt=(-10, 0, 0))
    return a


def moose_calf():
    a = leggy("moose_calf", {**HOOF, "coat": "#a06a43", "deep": "#6f4830", "pale": "#c9a57d"}, 14, (2.8, 7.4, 11.4), (1.8, 6.6, 30), (4.6, 4.8, 4.8), (3.8, 3.6, 4), (4.2, 52), over(None),
              looks_aside(), nosed("deep", deep=1.4), "pale")
    a.box("scut", "tail", (-0.8, 0.8, a.at["back"] - 3, a.at["back"] - 0.4, a.at["tail"] - 0.2, a.at["tail"] + 0.9), plain("deep"), tilt=(-10, 0, 0))
    return a


def reindeer_calf():
    a = leggy("reindeer_calf", {**HOOF, "coat": "#96795f", "deep": "#6b5443", "pale": "#ddd0ba", "antler": "#6b5443"}, 10.8, (2.4, 6, 9.8), (1.5, 6.4, 30), (4.2, 4.4, 4.4), (3, 2.8, 2.6), (3, 58),
              over("pale"), looks_aside(), nosed("pale"), "pale", hair(0.08, 2))
    y, z = a.at["brow"]
    # Two buds: they will be antlers.
    a.pair("bud", "head", (0.5, 1.5, y - 0.3, y + 1.6, z + 1.4, z + 2.4), plain("antler", 0.5), tilt=(12, 0, -14), about=(1, y, z + 1.9))
    a.box("scut", "tail", (-0.8, 0.8, a.at["back"] - 3, a.at["back"] - 0.4, a.at["tail"] - 0.2, a.at["tail"] + 0.9), plain("pale"), tilt=(-10, 0, 0))
    return a


def capers(name, ramps, leg, belly, sock):
    a = leggy(name, {**HOOF, "horn": "#b7a78c", **ramps}, leg, (2.5, 5, 8), (1.4, 5.6, 26), (4.2, 4.2, 4), (2.8, 2.6, 2.2), (3, 74), over(belly), looks_aside(), nosed(belly), sock, hair(0.07, 2))
    y, z = a.at["brow"]
    a.pair("bud", "head", (0.4, 1.4, y - 0.3, y + 1.4, z + 1.6, z + 2.6), lambda t: ("horn", 0.6 - 0.1 * t.row), tilt=(20, 0, -8), about=(0.9, y, z + 2.1))
    a.box("scut", "tail", (-0.7, 0.7, a.at["back"] - 1.4, a.at["back"] + 1, a.at["tail"] - 0.4, a.at["tail"] + 0.7), plain("coat"), tilt=(24, 0, 0))
    a.gait.update(bob=1.1)
    return a


def kid():
    return capers("kid", {"coat": "#ece4d4", "deep": "#c9bda6", "belly": "#f6f1e6"}, 7.6, "belly", "belly")


def ibex_kid():
    return capers("ibex_kid", {"coat": "#a98e6e", "deep": "#6f5846", "belly": "#e0d1b6"}, 8.2, "belly", "deep")


# ------------------------------------------------------------------ on short ones
def round_one(name, ramps, leg, trunk, skull, snout, ear, coat, head, muzzle, sock, tail=None, legs=2, grain=None, **gait):
    """`trunk`: half its width, its height, its length; `ear`: width, height, its colours outside and inside; `tail`: half its width, how
    long, how far it hangs, its painter."""
    a = Beast(name, {**INK, **ramps}, grain or hair(0.09, 2))
    half, high, long = trunk
    low, back, front = leg - 1, leg - 1 + high, -long / 2
    a.bone("body", "root", (0, leg + 0.5, 0)), a.bone("head", "body", (0, back - 1.4, front + 0.6)), a.bone("tail", "body", (0, back - 1.6, long / 2 - 0.2))
    a.box("trunk", "body", (-half, half, low, back, front, long / 2), lambda t: coat(t, low, back))
    w, h, d = skull
    y, z = back - 0.45 * h, front + 0.8
    a.box("face", "head", (-w / 2, w / 2, y, y + h, z - d, z), head)
    sw, sh, sd = snout
    a.box("muzzle", "head", (-sw / 2, sw / 2, y + 0.15, y + 0.15 + sh, z - d - sd, z - d), muzzle)
    ew, eh, out, within = ear
    a.pair("ear", "head", (w / 2 - ew + 0.2, w / 2 + 0.2, y + h - 0.7, y + h - 0.7 + eh, z - d * 0.5 - 0.5, z - d * 0.5 + 0.5),
           lambda t: (within, 0.5) if t.face == "north" and t.row and 0 < t.fcol < t.fw - 1 else (out, 0.6), tilt=(0, 0, -14), about=(w / 2 - ew / 2, y + h - 0.4, z - d * 0.5))
    if tail:
        th, tl, hang, paint = tail
        a.box("brush", "tail", (-th, th, back - 1.6 - th, back - 1.6 + th, long / 2 - 0.4, long / 2 - 0.4 + tl), paint, tilt=(hang, 0, 0))
    p = paws("coat" if sock is None else sock[0], "coat" if sock is None else sock[1], 0.6)
    x = half - legs / 2 - 0.25
    a.leg("front", x, front + legs / 2 + 0.5, leg, leg * 0.5, p, w=legs, d=legs), a.leg("hind", x, long / 2 - legs / 2 - 0.4, leg, leg * 0.5, p, w=legs, d=legs, back=True)
    a.gait = dict(walk=30, run=46, bob=0.6, **gait)
    a.at = dict(ear=(w / 2, y + h, z - d * 0.5))
    return a


def button(mask="pale", bridge="pale", nose=1.1):
    """A short muzzle, its nose at the tip."""
    def muzzle(t):
        middle = abs(t.fcol - (t.fw - 1) / 2) < nose
        if t.row == 0 and middle and (t.face == "north" or t.face == "up"):
            return "nose", 0.5
        return (bridge if t.face == "up" else mask), 0.62
    return muzzle


def cub(name, ramps, k=0.0):
    def head(t):
        if found := gaze(t, 2):
            return found
        return ("pale" if t.face == "north" and t.row > 2 and 0 < t.col < t.w - 1 else "coat"), 0.6
    return round_one(name, {"claw": "#cdbb99", "ear": "#5d4030", **ramps}, 4.4 + k, (3.4 + k * 0.4, 7 + k, 9.4 + k), (6.4, 5.8, 5), (3, 2.5, 1.7), (2.2, 2.2, "coat", "ear"), over("deep"), head, button(),
                     ("coat", "deep"), (0.8, 1.2, 0, plain("deep")), 3, rears=60)


def bear_cub():
    return cub("bear_cub", {"coat": "#80573b", "deep": "#553a2a", "pale": "#b48c62"})


def polar_cub():
    return cub("polar_cub", {"coat": "#f1eadb", "deep": "#d5c9ae", "pale": "#f8f4ea", "ear": "#8d8176"}, 0.5)


def vulpine_cub(name, ramps, short, socks):
    def head(t):
        if found := gaze(t, 1, "iris"):
            return found
        if t.face == "north" and t.row > 1 and (t.col in (0, t.w - 1) or t.row > 2) or side(t) and t.row > 2 or t.face == "down":
            return "white", 0.62
        return "coat", 0.62
    brush = lambda t: ("white", 0.62) if t.z > t.box.b[5] - 1.2 - jagged(t, 0.8) else ("coat", 0.57)
    return round_one(name, {"iris": "#7f8fa0", **ramps}, 3.8, (2.35, 4.6, 7.4), (4.8, 4.2, 3.8), (2, 1.7, 1.7), (1.9, 1.9 if short else 2.9, "coat" if short else "dark", "ear"), over("white"), head,
                     button("white", "coat"), ("coat", socks), (1.1, 4.4, 24, brush), 2)


def fox_cub():
    return vulpine_cub("fox_cub", {"coat": "#c0713d", "deep": "#8d4a28", "white": "#efe5d4", "dark": "#3a2c28", "ear": "#6d5044"}, False, "dark")


def arctic_fox_cub():
    return vulpine_cub("arctic_fox_cub", {"coat": "#d9d3c6", "deep": "#aca495", "white": "#f4f0e6", "dark": "#6a625c", "ear": "#a89c8e"}, True, "coat")


def lynx_kitten():
    spots = lambda t: chance(*(v // 2 for v in across(t)[:2]), across(t)[2], 60) > 0.86

    def coat(t, low, back):
        if t.face == "down" or t.face != "up" and t.y < low + 1.2 + ragged(t, 1.4):
            return "white", 0.54
        return ("spot", 0.62) if spots(t) else ("coat", 0.58)

    def head(t):
        if found := gaze(t, 1, "iris"):
            return found
        if t.face == "north" and t.row > 1 or side(t) and t.row > 2 or t.face == "down":
            return "white", 0.62
        return ("spot" if t.face == "up" and t.frow % 4 == 1 or t.face == "north" and t.row == 0 and t.col in (1, t.w - 2) else "coat"), 0.62
    a = round_one("lynx_kitten", {"coat": "#c7a47a", "deep": "#8e6a47", "spot": "#5d4533", "white": "#f1e8d8", "iris": "#8fa3b0", "ear": "#d3b99c"}, 4.6, (2.4, 4.9, 8), (4.9, 4.5, 4), (2.2, 1.8, 1),
                  (1.9, 2.2, "deep", "ear"), coat, head, button("white", "white"), ("coat", "white"), (0.8, 1.8, 10, lambda t: ("spot" if t.z > t.box.b[5] - 0.8 else "coat", 0.56)), 2, hair(0.06, 2))
    x, y, z = a.at["ear"]
    a.pair("ear_tuft", "head", (x - 1.3, x - 0.3, y + 1.2, y + 2.4, z - 0.45, z + 0.45), plain("spot", 0.4), tilt=(0, 0, -14), about=(x - 0.95, y - 0.4, z))
    return a


def raccoon_kit():
    def head(t):
        if found := gaze(t, 1, "iris"):
            return found
        if t.face == "north":
            return ("deep", 0.7) if t.row == 0 else ("mask", 0.5) if t.row in (1, 2) and t.col != 2 else ("white", 0.62)
        if side(t):
            return ("mask", 0.5) if t.row in (1, 2) and t.front < 2 else ("white" if t.row > 2 else "coat", 0.6)
        return "coat", 0.62
    ring = lambda t: ("mask" if math.floor((t.z - t.box.b[4]) / 1.1) % 2 else "coat", 0.56)
    return round_one("raccoon_kit", {"coat": "#968c82", "deep": "#625953", "white": "#e8e1d3", "mask": "#352d2d", "ear": "#5b504a", "iris": "#b9854a"}, 2.6, (2.4, 4.6, 6.6), (4.9, 4, 3.6), (2, 1.6, 1.4),
                     (1.8, 1.8, "white", "ear"), over(None), head, button("white", "mask"), ("deep", "mask"), (1, 4.8, 20, ring), 2, rears=60)


def badger_cub():
    def head(t):
        band = 0.7 <= abs(t.x) < 1.7
        if side(t):
            return bead(t, 0, 1) or (("black" if t.row in (0, 1) else "white"), 0.6)
        return ("black" if t.face == "down" or band and (t.face == "up" or t.row < 3) else "white"), 0.6
    return round_one("badger_cub", {"coat": "#9b958d", "deep": "#6b655f", "black": "#332d2d", "white": "#efe9dc"}, 2.3, (2.5, 4.4, 7), (4.2, 3.8, 3.8), (1.9, 1.7, 1.6), (1.3, 1.4, "white", "black"),
                     over("black"), head, button("white", "white"), ("black", "black"), (0.9, 1.8, 14, plain("white")), 2, hair(0.11, 2))


def marmot_pup():
    def head(t):
        if side(t):
            return bead(t, 1, 1) or (("black" if t.row == 0 else "pale" if t.row > 2 else "coat"), 0.6)
        if t.face == "north":
            return ("black" if t.row == 0 else "pale" if t.row > 1 else "coat"), 0.6
        return ("black" if t.face == "up" else "coat"), 0.62
    return round_one("marmot_pup", {"coat": "#b48e62", "deep": "#7f5f43", "pale": "#dcc49a", "black": "#4a3a32"}, 2.2, (2.4, 4.6, 6), (4.2, 3.8, 3.4), (2, 1.7, 1.1), (1.2, 1.2, "deep", "deep"),
                     over("pale"), head, button("pale", "pale"), ("coat", "deep"), (0.8, 2.8, 14, lambda t: ("black" if t.z > t.box.b[5] - 1.2 else "deep", 0.58)), 2, hair(0.10, 2), rears=66)


def all_litters():
    return [moose_cow(), ibex_doe(), bear_cub(), polar_cub(), moose_calf(), reindeer_calf(), foal(), donkey_foal(), kid(), ibex_kid(), lynx_kitten(), fox_cub(), arctic_fox_cub(), raccoon_kit(),
            badger_cub(), marmot_pup()]
