"""The other sex and the young of the animals of `beasts.py`, drawn the same way.

A young one has shapes of its own: a large round head, a short muzzle, thick knees on long thin legs or none to speak of,
and the coat of its age (stripes, spots, down). It is never its parent made small.
"""
import math

from beasts import (COATS, Beast, bead, boar, chance, across, cow, curls, deer, eye, feathers, hair, hen, leg_paint, pig, plain,
                    ragged, sheep, side, skin)

COATS.update({
    "bull": {"brown": {"coat": "#6e4630", "deep": "#472b1f"}, "dun": {"coat": "#a98a60", "deep": "#7a5f3c"}},
    "ram": COATS["sheep"], "lamb": COATS["sheep"], "piglet": COATS["pig"],
    "calf": COATS["cow"],
    "rooster": {"white": COATS["hen"]["white"], "black": COATS["hen"]["black"]},
    "chick": {"brown": {"coat": "#a87a4a", "deep": "#6f4c2e", "pale": "#dcb87e"}},
    "kit": COATS["rabbit"],
    "wolf_pup": {"dark": {"coat": "#4f4845", "deep": "#2c2828", "pale": "#8d8178"}, "white": {"coat": "#c2bbae", "deep": "#928b80", "pale": "#ebe4d7"}},
})


def without(a, *names):
    """`a` less the boxes whose names begin so."""
    a.boxes = [b for b in a.boxes if not b.name.startswith(names)]
    return a


# ------------------------------------------------------------------ the other sex
def bull():
    a = without(cow(), "udder", "horn")
    a.name = "bull"
    a.ramps.update(coat="#4d3a33", deep="#302422", dark="#221818", nose="#8c6a62", hole="#2e1c1b")
    a.box("hump", "body", (-4, 4, 24, 27, -9, -2), lambda t: ("deep", 0.66 if t.face == "up" else 0.56))
    a.box("curls", "head", (-2.5, 2.5, 26.5, 28.5, -18, -14), lambda t: ("deep", 0.5 + 0.25 * (chance(*across(t)) > 0.55)))
    a.box("dewlap", "neck", (-1, 1, 11.5, 16.5, -13.5, -7), lambda t: ("deep", 0.5))
    # Thick horns that go out, then up and forward.
    a.pair("horn", "head", (3.5, 8.5, 25, 27, -17, -15), lambda t: ("horn", 0.42 + 0.03 * t.col), tilt=(0, 0, 8), about=(4, 26, -16))
    a.pair("horn_tip", "head", (7.6, 9, 26.4, 31, -17, -15.6), lambda t: ("tip", 0.5) if t.row < 2 or t.face == "up" else ("horn", 0.6),
           tilt=(-18, 0, 6), about=(8.3, 27, -16))
    a.gait = dict(walk=19, run=32, bob=0.5)
    return a


def ram():
    a = without(sheep(), "ear")
    a.name = "ram"
    a.ramps.update(horn="#b59f78", groove="#7d6748", tip="#54432f")
    a.box("mane", "neck", (-4, 4, 9.5, 13.5, -11, -6.5), lambda t: ("warm", 0.55))
    ring = lambda t: ("groove" if math.floor((t.y - t.z) * 1.25) % 3 == 0 else "horn", 0.55 + 0.1 * (t.face == "up"))
    # A coil: out from the brow, down behind the eye, then forward again under it.
    a.pair("horn", "head", (1.4, 4.4, 20, 22.4, -12.8, -9.8), ring, tilt=(0, 0, -10), about=(3, 20, -12))
    a.pair("horn_back", "head", (2.9, 5.4, 15.4, 21.2, -10.3, -7.8), ring, tilt=(-6, 0, 6), about=(4.2, 18, -9))
    a.pair("horn_low", "head", (3.5, 5.7, 13, 15.4, -12.4, -8), ring, tilt=(8, 0, 4), about=(4.6, 14, -10))
    a.pair("horn_tip", "head", (3.9, 5.2, 12.9, 15.7, -14, -12.1), lambda t: ("tip", 0.55) if t.row == 0 else ring(t), tilt=(-10, 0, -8), about=(4.6, 14, -13))
    return a


def rooster():
    a = without(hen(), "comb", "wattle", "plume")
    a.name = "rooster"
    a.ramps.update(coat="#8c3b24", wing="#5e2519", deep="#2a2024", neck="#e0932f", pale="#f0b64e", tail="#1f4d4a", sheen="#2f7a6c")
    a.box("comb", "head", (-0.5, 0.5, 15, 18.5, -7, -1.5), lambda t: ("red", 0.74 if t.row < 2 and t.fcol % 4 < 2 else 0.5))
    a.box("wattle", "head", (-1, 1, 9, 12, -7, -5.8), lambda t: ("red", 0.6 if t.row == 0 else 0.44))
    a.box("hackle", "head", (-2, 2, 7.6, 11, -5.5, -1.4), lambda t: ("pale" if t.frow < 2 + 3 * chance(*across(t)) else "neck", 0.6))
    sickle = lambda t: ("sheen" if (t.fcol + t.frow // 2) % 3 == 0 else "tail", 0.75 if t.row == 0 else 0.5)
    a.box("plume", "tail", (-1.5, 1.5, 8, 15, 3, 5), sickle, tilt=(24, 0, 0))
    a.box("sickle", "tail", (-1, 1, 14, 16, 5.2, 11.2), sickle, tilt=(8, 0, 0), about=(0, 14, 6))
    a.box("sickle_end", "tail", (-0.6, 0.6, 9.5, 15, 10.4, 12), sickle, tilt=(-14, 0, 0), about=(0, 15, 11))
    a.gait = dict(walk=32, run=42, bob=0.4, biped=True)
    return a


def roe():
    return deer("roe", "#b8713c", 0)


# ------------------------------------------------------------------ the young
def calf():
    a = Beast("calf", {"coat": "#93603c", "deep": "#6b3f28", "white": "#e9dfcd", "nose": "#d9a898", "hole": "#5a3230", "hoof": "#4a3d36",
                       "dark": "#4c2c1e", "eye": "#1d1412", "glint": "#f6efe4"}, hair(0.055, 2))
    a.bone("body", "root", (0, 10, 0)), a.bone("neck", "body", (0, 14, -5)), a.bone("head", "neck", (0, 16, -7)), a.bone("tail", "body", (0, 15, 6))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 10.2 + ragged(t, 1.8):
            return "white", 0.52
        if t.x > 0 and side(t) and ((t.z - 1.5) / 2.6) ** 2 + ((t.y - 14) / 2) ** 2 < 1.1 - 0.4 * chance(*across(t)):
            return "white", 0.6
        return ("deep" if t.face == "up" and abs(t.x) < 1 else "coat"), 0.57
    a.box("trunk", "body", (-3.5, 3.5, 9, 16, -6, 6.5), coat)
    a.box("throat", "neck", (-2, 2, 11.5, 18, -8.5, -4.5), lambda t: ("white" if t.y < 13 + ragged(t, 1) else "coat", 0.55), tilt=(-12, 0, 0))

    def head(t):
        if side(t) and (found := eye(t, 1, 2)):
            return found
        if t.face in ("north", "up") and abs(t.x) < 1:
            return "white", 0.62
        return "coat", 0.6
    a.box("face", "head", (-3, 3, 15, 21, -12.5, -7), head)

    def muzzle(t):
        if t.face == "north" and t.row == 1 and t.col in (0, 3):
            return "hole", 0.5
        return ("nose" if t.z < -13.6 or t.face == "north" else "white"), 0.62
    a.box("muzzle", "head", (-2, 2, 14.5, 18, -15, -12.5), muzzle)
    a.pair("ear", "head", (3, 7, 17.5, 20, -9.5, -8.5), lambda t: ("nose", 0.62) if t.face == "north" and t.row and 0 < t.col < t.w - 1 else ("deep", 0.62),
           tilt=(0, 0, -18), about=(3, 18.5, -9))
    a.box("rope", "tail", (-0.5, 0.5, 9, 15.5, 6.5, 7.5), lambda t: ("white" if t.y < 11 else "coat", 0.55), tilt=(-6, 0, 0))
    p = leg_paint("coat", "white", "hoof", 0.5, 1.5)
    a.leg("front", 2.2, -4.2, 10, 5, p, w=2, d=2), a.leg("hind", 2.2, 4.8, 10, 5.4, p, w=2, d=3, back=True)
    a.gait = dict(walk=26, run=44, bob=0.8)
    return a


def lamb():
    a = Beast("lamb", {"wool": "#f0eadb", "warm": "#ddceb2", "face": "#6a5a50", "nose": "#2a2220", "hoof": "#2f2825", "dark": "#40352f",
                       "eye": "#1a1210", "glint": "#f6f1e6", "ear": "#b98c7c"}, curls)
    a.bone("body", "root", (0, 7, 0)), a.bone("neck", "body", (0, 9, -3)), a.bone("head", "neck", (0, 11, -4)), a.bone("tail", "body", (0, 10, 4))
    wool = lambda t: ("warm" if t.face == "down" or t.face != "up" and t.y < 6.6 + ragged(t, 1.2) else "wool", 0.62)
    a.box("fleece", "body", (-3, 3, 5.5, 11, -4, 4.5), wool)
    a.box("collar", "neck", (-2, 2, 8, 12, -5.5, -3), wool)
    a.box("face", "head", (-2.5, 2.5, 10, 14.5, -8.5, -4.5), lambda t: (side(t) and eye(t, 0, 1)) or ("face", 0.62))
    a.box("muzzle", "head", (-1.5, 1.5, 10.3, 12.3, -9.8, -8.3), lambda t: ("nose", 0.6) if t.face == "north" and t.row == 0 else ("face", 0.72))
    a.box("cap", "head", (-2, 2, 14, 15.5, -8, -5), wool)
    a.pair("ear", "head", (2.5, 5.5, 12, 14, -5.9, -4.9), lambda t: ("ear", 0.55) if t.face == "north" and 0 < t.col < t.w - 1 else ("face", 0.6),
           tilt=(0, 0, -24), about=(2.5, 13, -6))
    a.box("dock", "tail", (-1, 1, 6, 10.5, 4.5, 6), wool)
    p = leg_paint("face", "dark", "hoof", 0.4, 1)
    a.leg("front", 1.8, -2.6, 6.5, 3.3, p, w=2, d=2), a.leg("hind", 1.8, 3.2, 6.5, 3.6, p, w=2, d=2, back=True)
    a.gait = dict(walk=30, run=48, bob=1.1)
    return a


def piglet(name="piglet", ramps=None, grain=skin, stripes=False):
    a = Beast(name, ramps or {"skin": "#e8b0a2", "pale": "#f2cbbc", "nose": "#cf7c72", "hole": "#6d2f30", "hoof": "#6e5047", "eye": "#241817",
                              "glint": "#f6eee8", "dark": "#b87568"}, grain)
    a.bone("body", "root", (0, 4.5, 0)), a.bone("head", "body", (0, 5.5, -3)), a.bone("tail", "body", (0, 6.5, 4))

    def coat(t):
        if stripes and t.face != "down":
            # Pale lines from the shoulder to the rump, broken here and there.
            row = t.x if t.face == "up" else 7.6 - t.y + 2.6
            line = math.floor((abs(row) + 0.25) * 2) % 4
            if line < 2 and (t.face == "up" or t.y > 3.8) and chance(across(t)[1 if t.face == "up" else 0] // 4, math.floor(abs(row)), 5) > 0.05:
                return "pale", 0.62
        return ("pale" if t.face == "down" else "skin"), 0.57
    a.box("trunk", "body", (-2.5, 2.5, 2.5, 7.6, -3.4, 4), coat)

    def head(t):
        if side(t) and (found := eye(t, 1, 1)):
            return found
        return ("pale" if t.face == "up" and not stripes else "skin"), 0.6
    a.box("face", "head", (-2.3, 2.3, 3.6, 8.4, -7, -3), head)
    a.box("snout", "head", (-1.5, 1.5, 4, 6, -8.5, -7), lambda t: ("hole", 0.45) if t.face == "north" and t.frow in (1, 2) and t.fcol in (1, 4)
          else ("nose", 0.66 if t.row == 0 else 0.56))
    a.pair("ear", "head", (1.1, 3.1, 7.9, 10.4, -4.7, -3.7), lambda t: ("nose", 0.6) if t.face == "north" and t.row else ("skin", 0.52),
           tilt=(-6, 0, -26), about=(2.1, 8, -4.2))
    a.box("curl", "tail", (-0.5, 0.5, 5.5, 7, 4, 5), plain("nose"))
    p = leg_paint("skin", None, "hoof", 0, 0.8)
    a.leg("front", 1.5, -2, 3, 1.5, p, w=1.5, d=1.5), a.leg("hind", 1.5, 2.8, 3, 1.5, p, w=1.5, d=1.5, back=True)
    a.gait = dict(walk=30, run=44, bob=0.5)
    return a


def boarlet():
    return piglet("boarlet", {"skin": "#8a6242", "pale": "#d9b987", "nose": "#8d6a60", "hole": "#2e1c1b", "hoof": "#33291f", "eye": "#17100e",
                              "glint": "#e5d8bd", "dark": "#4a382d"}, hair(0.07, 2), stripes=True)


def fawn(name, coat_hex):
    a = Beast(name, {"coat": coat_hex, "deep": "#6d4428", "belly": "#dccab0", "rump": "#f3ebdc", "nose": "#241b18", "hoof": "#2b2220",
                     "dark": "#4a2f20", "eye": "#150f0e", "glint": "#f3ead8", "ear": "#e2c6ae", "spot": "#f4e6cb"}, hair(0.05, 2))
    a.bone("body", "root", (0, 10, 0)), a.bone("neck", "body", (0, 12, -4)), a.bone("head", "neck", (0, 16, -6)), a.bone("tail", "body", (0, 13, 5))

    def coat(t):
        if t.face == "down" or side(t) and t.y < 9.4 + ragged(t, 1.4):
            return "belly", 0.55
        if t.face == "south" and abs(t.x) < 1.8:
            return "rump", 0.6
        # Two rows of spots on each flank, and one on each side of the back.
        u, v = math.floor(t.z * 2 / 3), t.y if side(t) else 14 - abs(t.x)
        if t.face != "north" and (side(t) and v > 10.2 or t.face == "up") and (math.floor(v) + u) % 2 == 0 and 0.45 < (t.z * 2 / 3) % 1 and v % 1 > 0.45:
            return "spot", 0.66
        return ("deep" if t.face == "up" and abs(t.x) < 0.6 else "coat"), 0.57
    a.box("trunk", "body", (-2.5, 2.5, 8.5, 14, -5, 5), coat)
    a.box("throat", "neck", (-1.2, 1.2, 10.5, 17.5, -5.6, -2.8), lambda t: ("belly" if t.face == "north" else "coat", 0.56), tilt=(-22, 0, 0), about=(0, 12, -4))
    a.box("face", "head", (-2.4, 2.4, 15.4, 20, -9.6, -5.4), lambda t: (side(t) and eye(t, 1, 1)) or ("belly" if t.face == "down" else "coat", 0.6))
    a.box("muzzle", "head", (-1.2, 1.2, 15.4, 17.6, -11.8, -9.6), lambda t: ("nose", 0.6) if t.face == "north" and t.row == 0 or t.face == "up" and t.frow < 1
          else ("belly", 0.62))
    a.pair("ear", "head", (1.2, 3.2, 18.6, 24, -6.5, -5.5), lambda t: ("dark", 0.6) if t.frow < 2 or t.face == "up" else ("ear", 0.5) if t.face == "north" else ("coat", 0.52),
           tilt=(0, 0, -40), about=(1.8, 19, -6))
    a.box("scut", "tail", (-0.8, 0.8, 10.8, 13.6, 5, 6), lambda t: ("deep" if t.row == 0 else "rump", 0.62), tilt=(-14, 0, 0))
    p = leg_paint("coat", "belly", "hoof", 0.35, 1)
    a.leg("front", 1.5, -3.4, 9.5, 4.8, p, w=1.5, d=1.5), a.leg("hind", 1.5, 3.8, 9.5, 5.2, p, w=1.5, d=1.5, back=True)
    a.gait = dict(walk=26, run=50, bob=0.9)
    return a


def wolf_pup():
    a = Beast("wolf_pup", {"coat": "#6f655e", "deep": "#453d3a", "pale": "#b8a894", "nose": "#1c1819", "dark": "#2c2828", "eye": "#1a1a22",
                           "glint": "#e8edf2", "ear": "#8b6f5e"}, hair(0.09, 2))
    a.bone("body", "root", (0, 5, 0)), a.bone("head", "body", (0, 8, -4)), a.bone("tail", "body", (0, 7.5, 4))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 4.6 + ragged(t, 1.4):
            return "pale", 0.52
        return ("deep" if t.face == "up" and abs(t.x) < 1.4 or side(t) and t.y > 8.4 - ragged(t, 1) else "coat"), 0.57
    a.box("trunk", "body", (-2.5, 2.5, 3.5, 9, -4.5, 4.4), coat)

    def head(t):
        if side(t) and (found := eye(t, 1, 1)):
            return found
        if t.face == "north" and t.row > 1 or side(t) and t.row > 2:
            return "pale", 0.58
        return ("deep" if t.face == "up" else "coat"), 0.6
    a.box("face", "head", (-2.8, 2.8, 7, 12, -8.6, -4), head)
    a.box("muzzle", "head", (-1.4, 1.4, 7.2, 9.4, -10.8, -8.6), lambda t: ("nose", 0.6) if t.face in ("north", "up") and (t.row == 0 if t.face == "north" else t.frow < 2)
          else ("pale", 0.62))
    a.pair("ear", "head", (1, 3.4, 11, 13.6, -6.6, -5.6), lambda t: ("ear", 0.5) if t.face == "north" and t.row and t.col < 1 else ("deep", 0.62),
           tilt=(0, 0, -22), about=(2, 11.5, -6))
    a.box("brush", "tail", (-1, 1, 6, 8, 4, 8.6), lambda t: ("deep" if t.z > 7 else "coat", 0.56), tilt=(24, 0, 0))
    p = leg_paint("coat", "pale", "dark", 0.55, 0.5)
    a.leg("front", 1.4, -2.8, 4.5, 2.2, p, w=2, d=2), a.leg("hind", 1.4, 3, 4.5, 2.4, p, w=2, d=2, back=True)
    a.gait = dict(walk=30, run=46, bob=0.7)
    return a


def kit():
    a = Beast("kit", {"coat": "#b0946f", "deep": "#836849", "belly": "#efe6d6", "ear": "#dba695", "nose": "#b86f66", "dark": "#6a523c", "eye": "#1b1311",
                      "glint": "#f6efe2"}, hair(0.07, 2))
    a.bone("body", "root", (0, 1.6, 0.4)), a.bone("head", "body", (0, 3.4, -1)), a.bone("ears", "head", (0, 5.8, -1.6)), a.bone("tail", "body", (0, 2.8, 2.6))
    a.box("haunch", "body", (-1.6, 1.6, 0.6, 4.2, -1.4, 2.6), lambda t: ("belly" if t.face == "down" or t.face != "up" and t.y < 1.3 else "deep" if t.face == "up" and abs(t.x) < 0.6
          else "coat", 0.58))
    a.box("face", "head", (-1.5, 1.5, 2.6, 5.8, -3.8, -1), lambda t: (side(t) and bead(t, 1, 1)) or (("nose", 0.6) if t.face == "north" and t.frow == 3 and t.fcol in (2, 3)
          else ("belly" if t.row == 2 else "coat", 0.62)))
    a.pair("ear", "ears", (0.1, 1.3, 5.4, 7.4, -2.2, -1.2), lambda t: ("dark", 0.6) if t.frow == 0 or t.face == "up" else ("ear", 0.55) if t.face == "north" else ("coat", 0.52),
           tilt=(16, 0, -10), about=(0.7, 5.4, -1.7))
    a.box("scut", "tail", (-0.6, 0.6, 1.8, 3, 2.6, 3.6), plain("belly", 0.65))
    p = lambda t: ("belly" if t.y < 0.6 else "coat", 0.54)
    a.leg("front", 0.9, -0.8, 1.6, 0.8, p, w=1, d=1), a.leg("hind", 1.2, 1.4, 1.6, 0.8, p, w=1, d=2, back=True)
    a.gait = dict(walk=30, run=46, bob=0.6, hops=True)
    return a


def chick():
    def down(t):
        a, b, s = across(t)
        return 0.0 if t.box.name.startswith(("beak", "leg")) else 0.10 * (chance(a, b, s) - 0.5) + 0.06 * (chance(a // 2, b // 2, s) - 0.5)
    a = Beast("chick", {"coat": "#f2cf56", "deep": "#c99a34", "pale": "#fae79a", "beak": "#e08f3c", "leg": "#d98a3f", "eye": "#17100f", "glint": "#fdf6e6"}, down)
    a.bone("body", "root", (0, 1.6, 0)), a.bone("head", "body", (0, 4, -0.8)), a.bone("tail", "body", (0, 3.4, 1.6))
    a.bone("wing_r", "body", (1.6, 3.8, -0.2)), a.bone("wing_l", "body", (-1.6, 3.8, -0.2))
    a.box("trunk", "body", (-1.6, 1.6, 1.4, 4.4, -1.6, 1.8), lambda t: ("pale" if t.face == "down" or t.y < 2.2 else "coat", 0.6))
    a.box("face", "head", (-1.4, 1.4, 4, 6.8, -2.4, 0.4), lambda t: (side(t) and bead(t, 1, 1)) or ("deep" if t.face == "up" and abs(t.x) < 0.5 else "coat", 0.64))
    a.box("beak", "head", (-0.5, 0.5, 4.8, 5.6, -3.3, -2.4), plain("beak"))
    a.pair("feathers", "wing_r", (1.6, 2.2, 2.2, 4, -0.9, 1.2), lambda t: ("deep" if t.row else "coat", 0.62))
    a.box("tuft", "tail", (-0.5, 0.5, 3, 4.2, 1.6, 2.6), plain("deep", 0.65))
    a.leg("leg", 0.8, 0, 1.6, 0.8, plain("leg"), w=1, d=1)
    a.gait = dict(walk=34, run=46, bob=0.4, biped=True)
    return a


def all_families():
    return [bull(), calf(), ram(), lamb(), piglet(), rooster(), chick(), kit(), roe(), fawn("roe_fawn", "#a9693a"), fawn("fawn", "#a26b40"), boarlet(), wolf_pup()]
