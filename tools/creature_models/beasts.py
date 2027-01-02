"""What each animal is made of: its boxes, its colours, how it stands and moves. Drawn by `creatures.py`, written by `gallery.py`.

Units of 16 per block, painted with 32 texels per block as the blocks are, the animal facing -Z, its right side +X, its feet at y = 0, as the player's character
(`tools/character_models/blocky.py`). Boxes only. A painter says which colour a texel is; the light and the grain of the
coat (locks of hair, curls, feathers) are laid over it by `covering.py`.
Our own shapes: proportions of the real animals, no other game's model or texture.
"""
import math
import os
import sys
from dataclasses import replace

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "pixel_art"))
import feathers as plumage  # noqa: E402
import fur  # noqa: E402
import scales  # noqa: E402
import wool  # noqa: E402
from markings import patch, waver  # noqa: E402
from pelts import PELTS  # noqa: E402

FINE = 2  # texels for each unit


class Box:
    """A box on a bone. `tilt` turns it about `about` (or its bone's joint), in degrees around X, Y, Z."""

    def __init__(self, name, bone, b, paint, tilt=(0, 0, 0), about=None, grow=0.0):
        self.name, self.bone, self.b, self.paint = name, bone, b, paint
        self.tilt, self.about, self.grow = tilt, about, grow
        x0, x1, y0, y1, z0, z1 = b
        self.w, self.h, self.d = round(x1 - x0), round(y1 - y0), round(z1 - z0)
        assert min(self.w, self.h, self.d) >= 1, name


class Hull(Box):
    """What a bone holds of a form (`modelling.mesh`), as the box around it: what asks how low a belly or a head comes asks this. It is not drawn."""

    def __init__(self, name, bone, points, paint, form):
        (x0, y0, z0), (x1, y1, z1) = points.min(0), points.max(0)
        self.name, self.bone, self.paint, self.form = name, bone, paint, form
        self.b = (x0, x1, y0, y1, z0, z1)
        self.w, self.h, self.d = (max(1, round(float(far - near))) for near, far in ((x0, x1), (y0, y1), (z0, z1)))
        self.tilt, self.about, self.grow = (0, 0, 0), None, 0.0


class Form:
    """A mesh that bones hold, and its painter. `limb`: the leg it is, whose skin is a mesh of its own."""

    def __init__(self, name, mesh, paint, limb=False):
        self.name, self.mesh, self.paint, self.limb = name, mesh, paint, limb
        # What each bone holds most of: a bone put under it later (an ear's) is that of its hull.
        most = [max(held, key=held.get) for held in mesh.holds]
        self.hulls = {bone: Hull(name if len(set(most)) == 1 else f"{name}@{bone}", bone, mesh.points[[m == bone for m in most]], paint, self) for bone in dict.fromkeys(most)}

    def held(self):
        """Its mesh, held by the bones its hulls hang from now."""
        now = {bone: hull.bone for bone, hull in self.hulls.items()}
        return replace(self.mesh, holds=tuple({now.get(b, b): w for b, w in one.items()} for one in self.mesh.holds))


class Beast:
    def __init__(self, name, ramps, grain):
        """`grain`: what covers it, unless it has hair of its own in `pelts.py`."""
        self.name, self.ramps, self.grain = name, ramps, PELTS.get(name) or grain
        self.bones, self.boxes, self.limbs, self.legs = [("root", None, (0, 0, 0))], [], [], []
        self.gait = {}
        self.lids, self.blinks, self.feet = [], {}, set()
        self.forms = []

    def bone(self, name, parent, at):
        self.bones.append((name, parent, at))
        return name

    def box(self, *args, **more):
        self.boxes.append(Box(*args, **more))

    def pair(self, name, bone, b, paint, tilt=(0, 0, 0), about=None, grow=0.0):
        """A box and its mirror, `_r` and `_l`. A bone that ends in `_r` is mirrored too."""
        x0, x1, y0, y1, z0, z1 = b
        other = bone[:-2] + "_l" if bone.endswith("_r") else bone
        self.box(name + "_r", bone, b, paint, tilt, about, grow)
        self.box(name + "_l", other, (-x1, -x0, y0, y1, z0, z1), paint, (tilt[0], -tilt[1], -tilt[2]),
                 about and (-about[0], about[1], about[2]), grow)

    def form(self, name, mesh, paint):
        """A mesh made of sections (`tools/modelling/`), held by this animal's bones. Said before `skeleton.articulated`."""
        self.forms.append(Form(name, mesh, paint))
        self.boxes += self.forms[-1].hulls.values()

    def limb(self, name, side, mesh, joints, half, paint, back=False, parent="body"):
        """A leg whose skin is a mesh, held by its four bones and no other: `name_side`, `name_bend_side`, `name_low_side`, `foot_name_side`. `joints`: its hip, its middle joint and its
        ankle; `half`: half its thickness at its middle joint, across and along."""
        hip, knee, ankle = joints
        high = self.bone(f"{name}_{side}", parent, tuple(hip))
        self.bone(f"{name}_bend_{side}", high, tuple(knee))
        low = self.bone(f"{name}_low_{side}", high, tuple(knee))
        foot = self.bone(f"foot_{name}_{side}", low, tuple(ankle))
        form = Form(f"{name}_limb_{side}", mesh, paint, limb=True)
        self.forms.append(form)
        # What is asked of a leg is asked of its shaft; its foot has a hull of its own.
        shaft = Hull(form.name, high, np.array([(hip[0] - half[0], 0.0, ankle[2] - half[1]), (hip[0] + half[0], mesh.points[:, 1].max(), ankle[2] + half[1])]), paint, form)
        self.limbs.append((shaft, high, f"{name}_bend_{side}", low, knee[1]))
        for bone, what in ((foot, "sole"), (high, "thigh")):
            form.hulls[bone].name = f"{name}_{what}_{side}"
            self.boxes.append(form.hulls[bone])
        if not any(one[0] == name for one in self.legs):
            self.legs.append((name, hip[1], knee[1], back))

    def leg(self, name, x, z, top, knee, paint, w=3, d=3, back=False, parent="body"):
        """A leg of one piece that bends at `knee`, its foot on the ground."""
        for side, s in (("r", 1), ("l", -1)):
            leg = self.bone(f"{name}_{side}", parent, (x * s, top, z))
            self.bone(f"{name}_bend_{side}", leg, (x * s, knee, z))
            low = self.bone(f"{name}_low_{side}", leg, (x * s, knee, z))
            b = (x * s - w / 2, x * s + w / 2, 0, top, z - d / 2, z + d / 2)
            self.limbs.append((Box(f"{name}_limb_{side}", leg, b, paint), leg, f"{name}_bend_{side}", low, knee))
        self.legs.append((name, top, knee, back))


# The other colours a kind comes in, by name: the ramps they change. How often each comes is said in the kind's file of
# `assets/creatures/`.
COATS = {
    "cow": {"black": {"coat": "#46403e", "deep": "#2b2627"}, "red": {"coat": "#7e3f2a", "deep": "#592a1e"},
            "dun": {"coat": "#bd9c70", "deep": "#94744d"}},
    "sheep": {"black": {"wool": "#5b524d", "warm": "#473f3b"}, "grey": {"wool": "#aea698", "warm": "#928878"}},
    "pig": {"black": {"skin": "#5d5251", "pale": "#776a67", "dark": "#443b3c", "mud": "#6b4d3e"}, "rust": {"skin": "#b3714d", "pale": "#c98e6a", "dark": "#8a5036", "mud": "#7a4e3a"}},
    "hen": {"white": {"coat": "#e6ddcb", "wing": "#d0c4ae", "deep": "#ad9f88", "neck": "#f0e8d8", "pale": "#f7f1e5"},
            "black": {"coat": "#474244", "wing": "#343032", "deep": "#262324", "neck": "#5b5250", "pale": "#6d6260"}},
    "rabbit": {"grey": {"coat": "#918d88", "deep": "#686460"}, "dark": {"coat": "#66523f", "deep": "#46372b", "belly": "#bda98c"},
               "sand": {"coat": "#cbb088", "deep": "#a0865f"}},
    "wolf": {"dark": {"coat": "#5c5754", "deep": "#302d2d", "pale": "#9c9288", "tan": "#6f6054"},
             "white": {"coat": "#cdc7bb", "deep": "#9b948a", "pale": "#efe8db", "tan": "#cfbfa3"}},
    "songbird": {"red": {"coat": "#8c7b62", "cap": "#665541", "deep": "#46392c", "belly": "#c9523a"},
                 "yellow": {"coat": "#8f9352", "cap": "#4c4f35", "deep": "#3a3b2a", "belly": "#e6c654"}},
    "crab": {"brown": {"shell": "#8a6048", "deep": "#5a3b2d", "claw": "#a67556"},
             "blue": {"shell": "#4f7f96", "deep": "#305264", "claw": "#6d9fb4"}},
}


# ------------------------------------------------------------------ painting
# A painter: texel -> (ramp, shade). A texel has its box, face, column and row (from the top left of the face),
# the face's size `w`, `h`, all in units (`fcol`, `frow`, `ffront`: in texels), its place `x`, `y`, `z` in the animal at rest, `front`, the column counted from the front.
PLAIN = {"eye", "glint", "iris"}  # neither shaded nor grained


def chance(*at):
    """0 to 1, the same for the same whole numbers."""
    h = 0x9E3779B9
    for n in at:
        h = ((h ^ (int(n) & 0xFFFFFFFF)) * 0x01000193 + 0x7F4A7C15) & 0xFFFFFFFF
        h ^= h >> 15
    return ((h * 0x2C1B3C6D) & 0xFFFFFFFF) / 2**32


def across(t):
    """The texel's place on the animal's surface: along, then down the way the hair lies."""
    along = {"up": t.x, "down": t.x, "north": t.x, "south": t.x}.get(t.face, t.z)
    down = t.z if t.face in ("up", "down") else -t.y
    side = {"up": 1, "down": 2, "north": 3, "south": 4, "east": 5, "west": 6}[t.face]
    return math.floor(FINE * along), math.floor(FINE * down), side


def hair(strong=0.07, long=3):
    """Locks `long` units long that lie as the hair does; `strong`, from 0.05 for a smooth coat to 0.10 for a shaggy one."""
    return fur.fur(long, min(max((strong - 0.03) / 0.06, 0.25), 1.2))


curls = wool.wool()
feathers = plumage.feathers()
skin = scales.hide()
shell_grain = scales.hide(2.4, 0.5)


def ragged(t, deep=2.0):
    """How far a border between two colours is moved here, 0 to `deep`: it wavers, and the locks do the rest."""
    return deep * (0.5 + 0.5 * waver(t.x, t.y, t.z))


def plain(ramp, shade=0.55):
    return lambda t: (ramp, shade)


def eye(t, col, row, lid="dark", iris=None):
    """An eye two units wide on the side of a head: round, a glint, a dark lid above."""
    c, r = t.ffront - FINE * col, t.frow - FINE * row
    drawn = {-1: "llll", 0: "egge", 1: "eiie", 2: "eiie"}.get(r, "    ") if iris else {-1: "llll", 0: "egee", 1: "eeee", 2: "eiie"}.get(r, "    ")
    at = drawn[c] if 0 <= c < 4 else " "
    return {"l": (lid, 0.3), "e": ("eye", 0.25), "g": ("glint", 0.95), "i": (iris, 0.62) if iris else ("eye", 0.6)}.get(at)


def bead(t, col, row):
    """A small bird's eye, one unit wide, with a glint."""
    c, r = t.ffront - FINE * col, t.frow - FINE * row
    if not (0 <= c < 2 and 0 <= r < 2):
        return None
    return ("glint", 0.9) if (c, r) == (0, 0) else ("eye", 0.25)


def side(t):
    return t.face in ("east", "west")


def leg_paint(coat, sock, hoof, sock_to=0.5, hoof_rows=2):
    def paint(t):
        if t.y < hoof_rows:
            # The cleft of the hoof.
            return hoof, 0.3 if t.face == "north" and t.w > 1 and abs(t.fcol - (t.fw - 1) / 2) < 1 else 0.5
        if sock and t.y < sock_to * t.box.h - ragged(t):
            return sock, 0.52
        # The back of a leg is in its own shade.
        return coat, 0.42 if t.face == "south" else 0.52
    return paint


# ------------------------------------------------------------------ the animals
def pig():
    a = Beast("pig", {"skin": "#dc9f90", "pale": "#ecc0ae", "nose": "#c0695f", "hole": "#6d2f30", "hoof": "#5b4038", "eye": "#241817",
                      "glint": "#f6eee8", "dark": "#a5655a", "mud": "#8d5f48"}, skin)
    a.bone("body", "root", (0, 9, 0)), a.bone("head", "body", (0, 11, -7)), a.bone("tail", "body", (0, 12, 8))

    def coat(t):
        if t.face == "down":
            return "mud", 0.5
        if t.face != "up" and t.y < 6 + ragged(t, 2.4):
            return "mud", 0.55
        if t.face != "up" and t.y < 7.4 + ragged(t, 2):
            return "dark", 0.72
        # A saddle that is paler, and one dark patch on the rump.
        if t.z > 1 and (t.z - 4.5) ** 2 / 9 + (t.y - 12.5) ** 2 / 7 + (t.x - 3) ** 2 / 30 < 1 - 0.3 * chance(*across(t)):
            return "dark", 0.62
        return ("pale" if t.face == "up" and abs(t.x) < 3 - ragged(t, 1) else "skin"), 0.55
    a.box("trunk", "body", (-5, 5, 5, 14, -7, 5), coat)
    a.box("rump", "body", (-4.5, 4.5, 5, 13, 5, 8), coat)

    def head(t):
        if side(t):
            found = eye(t, 1, 2)
            if found:
                return found
            if t.front in (1, 2) and t.row in (4, 5):
                return "nose", 0.74
        return ("pale" if t.face == "up" else "skin"), 0.57
    a.box("face", "head", (-4, 4, 7, 14, -13, -7), head)

    def snout(t):
        if t.face == "north":
            return ("hole", 0.4) if t.row in (1, 2) and t.col in (0, 3) else ("nose", 0.72 if t.row == 0 else 0.6)
        return ("nose" if t.front == 0 or t.face == "up" and t.row == 0 else "skin"), 0.55
    a.box("snout", "head", (-2, 2, 7, 11, -15, -13), snout)
    a.pair("ear", "head", (1.5, 4.5, 11.5, 15.5, -11, -10), lambda t: ("nose", 0.6) if t.face == "north" and t.col == 1 and t.row
           else ("skin", 0.42 if t.row == t.h - 1 else 0.52), tilt=(-35, 0, -22), about=(3, 13.5, -10))
    a.box("curl", "tail", (-0.5, 0.5, 11, 13, 8, 9), plain("skin"))
    a.box("curl_end", "tail", (0.5, 1.5, 12, 14, 8.5, 9.5), plain("pale"))
    p = leg_paint("skin", "mud", "hoof", 0.62)
    a.leg("front", 3.2, -4.8, 6, 3, p), a.leg("hind", 3.2, 5.2, 6, 3, p, back=True)
    a.gait = dict(walk=22, run=34, bob=0.4)
    return a


def boar():
    a = Beast("boar", {"coat": "#7f614b", "mane": "#4a382d", "pale": "#b39a7c", "rust": "#946844", "nose": "#8d6a60", "hole": "#2e1c1b",
                       "tusk": "#eadfc6", "hoof": "#2a2220", "dark": "#33261f", "eye": "#17100e", "glint": "#e5d8bd"}, hair(0.065, 3))
    a.bone("body", "root", (0, 10, 0)), a.bone("head", "body", (0, 13, -8)), a.bone("tail", "body", (0, 13, 9))

    def coat(t):
        if t.face == "down":
            return "mane", 0.55
        if t.face == "up":
            return ("mane" if abs(t.x) < 2.2 + ragged(t, 1.6) else "coat"), 0.5
        top = t.box.b[3]
        if t.y > top - 1.2 - ragged(t, 3.2):
            return "mane", 0.62
        if t.y < 7 + ragged(t, 2):
            return "mane", 0.7
        if side(t) and t.y < 10 + ragged(t, 2.5) and t.z > -4:
            return "rust", 0.5
        return "coat", 0.52
    a.box("shoulders", "body", (-5, 5, 6, 17, -8, 1), coat)
    a.box("rump", "body", (-4.5, 4.5, 6, 15, 1, 9), coat)
    a.box("bristles", "body", (-1, 1, 16, 19, -7.5, 1.5), lambda t: ("mane", (0.75 if t.row == 0 else 0.5) - 0.2 * (t.col % 3 == 1)))

    def head(t):
        if side(t):
            found = eye(t, 1, 2, "mane")
            if found:
                return found
            if t.row >= 4 and t.front < 4 - ragged(t, 1):
                return "pale", 0.42
        if t.face == "up":
            return ("mane" if abs(t.x) < 2 else "coat"), 0.5
        return ("mane" if t.face == "down" else "coat"), 0.55
    a.box("face", "head", (-3.5, 3.5, 8, 16, -14, -8), head)

    def snout(t):
        if t.face == "north":
            return ("hole", 0.4) if t.row in (1, 2) and t.col in (0, 3) else ("nose", 0.66 if t.row == 0 else 0.52)
        if t.front == 0 and side(t):
            return "nose", 0.55
        return ("coat" if t.face == "up" else "pale"), 0.45
    a.box("snout", "head", (-2, 2, 8, 12, -19, -14), snout)
    a.pair("tusk", "head", (2, 3, 9, 12, -17, -16), lambda t: ("tusk", 0.42 + 0.14 * (t.h - 1 - t.row)), tilt=(12, 0, -14), about=(2.5, 9, -16.5))
    a.pair("ear", "head", (1.5, 4.5, 14.5, 18.5, -10, -9), lambda t: ("rust", 0.4) if t.face == "north" and t.col == 1 and t.row else ("mane", 0.62),
           tilt=(8, 0, -24), about=(3, 15, -9.5))
    a.box("whip", "tail", (-0.5, 0.5, 7, 13, 9, 10), lambda t: ("mane" if t.y < 9.5 else "coat", 0.5), tilt=(-14, 0, 0))
    p = leg_paint("coat", "mane", "hoof", 0.8)
    a.leg("front", 3, -5.5, 8, 4, p), a.leg("hind", 2.8, 6, 8, 4, p, back=True)
    a.gait = dict(walk=24, run=40, bob=0.5)
    return a


def cow():
    a = Beast("cow", {"coat": "#93603c", "deep": "#6b3f28", "white": "#e9dfcd", "nose": "#d1a08f", "hole": "#5a3230", "horn": "#d9c9a6",
                      "tip": "#5d4c3c", "hoof": "#3b302b", "dark": "#4c2c1e", "eye": "#1d1412", "glint": "#f6efe4", "udder": "#dfa99c"}, hair(0.055, 3))
    a.bone("body", "root", (0, 17, 0)), a.bone("neck", "body", (0, 21, -9)), a.bone("head", "neck", (0, 23, -13))
    a.bone("tail", "body", (0, 23, 11))
    # Two large patches a side, each of a few that melt together, and another over the rump: x, y, z, and half its size along each.
    patches = [(6, 19.5, -4, 6, 3.0, 3.0), (6, 22, -1, 4, 2.2, 2.4), (6, 16.5, 7.5, 5, 3.2, 2.2), (5, 20, 9, 4, 2.2, 1.8),
               (-6, 17.5, -6.5, 5, 2.8, 2.2), (-6, 20.5, 1.5, 6, 2.6, 3.6), (-3, 23, 3, 3, 2, 2.4), (-5, 17, 9, 5, 3.2, 1.8)]
    white = lambda t: patch((t.x, t.y, t.z), patches, 0.12)

    def coat(t):
        if t.face == "down":
            return "white", 0.5
        if (side(t) or t.face == "south") and t.y < 13.2 + ragged(t, 2.2) or t.face == "north" and t.y < 15:
            return "white", 0.52
        if t.face != "north" and white(t):
            return "white", 0.6
        # The spine and the shoulders are deeper.
        if t.face == "up" and abs(t.x) < 1.6 or side(t) and t.z < -7 + ragged(t, 2):
            return "deep", 0.66
        return "coat", 0.55
    a.box("trunk", "body", (-6, 6, 12, 24, -10, 3), coat)
    a.box("rump", "body", (-5.5, 5.5, 13, 24, 3, 11), coat)
    a.box("hips", "body", (-3, 3, 24, 25, 6, 10), plain("deep", 0.62))
    a.box("throat", "neck", (-3, 3, 14.5, 23.5, -14, -9), lambda t: ("white", 0.5) if t.y < 16.5 + ragged(t, 1.5) else ("deep", 0.6))
    a.box("udder", "body", (-2, 2, 11, 13, 4.5, 8.5), plain("udder"))

    def head(t):
        if t.face == "north":
            # A blaze that widens down to the muzzle.
            if abs(t.x) < 1 + (t.row > 2) or t.row == 1 and t.col == 2:
                return "white", 0.62
            return "coat", 0.58
        if side(t):
            found = eye(t, 1, 3)
            if found:
                return found
            if t.row == 5 and t.front in (1, 2):
                return "coat", 0.72
            return ("deep" if t.front > 3 + ragged(t, 2) else "coat"), 0.58
        return ("deep" if t.face == "down" else "white" if abs(t.x) < 1 else "coat"), 0.56
    a.box("face", "head", (-4, 4, 19, 27, -19, -13), head)

    def muzzle(t):
        if t.face == "north":
            if t.row in (1, 2) and t.col in (1, 4):
                return "hole", 0.45 if t.row == 1 else 0.62
            return "nose", 0.44 if t.row == 4 else 0.7 if t.row == 0 else 0.6
        if side(t) and t.row == 3 and t.front < 3:
            return "hole", 0.62
        return ("nose" if t.z < -21 - ragged(t, 0.8) else "white"), 0.58
    a.box("muzzle", "head", (-3, 3, 18, 23, -23, -19), muzzle)
    a.pair("horn", "head", (4, 6, 26, 27, -16, -15), plain("horn", 0.5), tilt=(0, 0, 18), about=(4, 26, -15.5))
    a.pair("horn_tip", "head", (5.4, 6.4, 27, 30, -16, -15), lambda t: ("tip", 0.5) if t.row == 0 or t.face == "up" else ("horn", 0.5 + 0.1 * t.row),
           tilt=(0, 0, 8), about=(5.9, 27, -15.5))
    a.pair("ear", "head", (4, 8, 23, 25, -15, -14), lambda t: ("nose", 0.62) if t.face == "north" and t.row and 0 < t.col < t.w - 1 else ("deep", 0.6),
           tilt=(0, 0, -16), about=(4, 24, -14.5))
    a.box("rope", "tail", (-0.5, 0.5, 13, 23, 11, 12), plain("coat"), tilt=(-6, 0, 0))
    a.box("tuft", "tail", (-1, 1, 9, 13, 11, 13), plain("white", 0.5), tilt=(-6, 0, 0))
    p = leg_paint("coat", "white", "hoof", 0.62)
    a.leg("front", 4, -7.5, 13, 6.5, p, w=3, d=4), a.leg("hind", 3.8, 8, 13, 7, p, w=3, d=4, back=True)
    a.gait = dict(walk=20, run=30, bob=0.5)
    return a


def sheep():
    a = Beast("sheep", {"wool": "#e6dfcd", "warm": "#cdbb9c", "face": "#574a42", "nose": "#2a2220", "hoof": "#26201e", "dark": "#332a26",
                        "eye": "#1a1210", "iris": "#c99a44", "glint": "#f6f1e6", "ear": "#a07a6a"}, curls)
    a.bone("body", "root", (0, 12, 0)), a.bone("neck", "body", (0, 16, -6)), a.bone("head", "neck", (0, 18, -9))
    a.bone("tail", "body", (0, 16, 8))

    def wool(t):
        # Yellower where it drags.
        low = t.face == "down" or t.face != "up" and t.y < 9.5 + 2 * ragged(t, 1.4)
        return ("warm" if low else "wool"), 0.6
    a.box("fleece", "body", (-6, 6, 8, 19, -7, 7), wool)
    a.box("back", "body", (-4, 4, 19, 20, -5, 6), wool)
    a.box("rump", "body", (-5, 5, 9, 18, 7, 9), wool)
    a.box("collar", "neck", (-3.5, 3.5, 11.5, 19.5, -10, -6), wool)

    def head(t):
        if side(t):
            return eye(t, 1, 2, "dark", "iris") or ("face", 0.58)
        return "face", 0.6
    a.box("face", "head", (-2.5, 2.5, 14, 20, -14, -9), head)
    a.box("muzzle", "head", (-1.5, 1.5, 14, 17, -16, -14), lambda t: ("nose", 0.45 if t.col == 1 else 0.7) if t.face == "north" and t.row < 2
          else ("face", 0.68 if t.face == "up" else 0.5))
    a.box("cap", "head", (-3, 3, 19, 22, -12.5, -8.5), wool)
    a.pair("ear", "head", (2.5, 6.5, 17, 19, -11, -10), lambda t: ("ear", 0.5) if t.face == "north" and 0 < t.col < t.w - 1 else ("face", 0.55),
           tilt=(0, 0, -28), about=(2.5, 18, -10.5))
    a.box("dock", "tail", (-1.5, 1.5, 11, 17, 9, 11), wool)
    p = leg_paint("face", "dark", "hoof", 0.45)
    a.leg("front", 3.5, -4.5, 9, 4.5, p), a.leg("hind", 3.5, 5, 9, 5, p, back=True)
    a.gait = dict(walk=24, run=36, bob=0.4)
    return a


def deer(name, coat_hex, size, antlers=None, spots=False, mane=None):
    """A slender one on long legs. `size` 0: a roe, 1: a hind of the large kind."""
    a = Beast(name, {"coat": coat_hex, "deep": mane or "#6d4428", "belly": "#d8c4a4", "rump": "#f3ebdc", "nose": "#241b18", "hoof": "#2b2220",
                     "dark": "#4a2f20", "eye": "#150f0e", "glint": "#f3ead8", "antler": "#7b5f43", "tip": "#e2d3b2", "ear": "#e2c6ae",
                     "spot": "#eed9b6"}, hair(0.055, 3))
    k = size
    leg, h = 12 + 3 * k, 8 + k
    back, x = leg - 1 + h, 3 + 0.5 * k
    a.bone("body", "root", (0, leg + 2, 0)), a.bone("neck", "body", (0, back - 2, -7 - k))
    a.bone("head", "neck", (0, back + 4 + k, -10 - k)), a.bone("tail", "body", (0, back - 1, 8 + k))

    def coat(t):
        if t.face == "down" or side(t) and t.y < leg + 0.4 + ragged(t, 2):
            return "belly", 0.52
        if t.face == "up" and abs(t.x) < 1.2 or side(t) and t.y > back + 0.4 - ragged(t, 2.2):
            return "deep", 0.7
        # Rows of pale spots along the flank.
        if spots and side(t):
            u, v = math.floor(t.z), math.floor(back - t.y)
            if v in (2, 4, 6) and (u + v) % 4 == 0 and abs(t.z) < 7:
                return "spot", 0.6
        if t.z < -5 + ragged(t, 2) and mane:
            return "deep", 0.72
        return "coat", 0.56

    def behind(t):
        if t.face == "south" and abs(t.x) < x - 0.4 or side(t) and t.z > 7 + k - ragged(t, 1) + (t.y < leg + 3) and t.y < back - 1:
            return "rump", 0.6
        return coat(t)
    a.box("chest", "body", (-x, x, leg - 1, back, -8 - k, 1), coat)
    a.box("flank", "body", (-x + 0.5, x - 0.5, leg, back, 1, 8 + k), behind)
    n = 6 + k
    foot = back - 4

    def throat(t):
        if t.face == "north":
            return "belly", 0.55 if t.row < 4 else 0.45
        return ("deep" if mane or t.face == "south" else "coat"), 0.6 if mane else 0.52
    a.box("throat", "neck", (-1.5, 1.5, foot, foot + n + 3, -9 - k, -5 - k), throat, tilt=(-24, 0, 0), about=(0, back - 3, -7 - k))
    hy, hz = back + 3 + k, -10 - k

    def head(t):
        if side(t):
            found = eye(t, 1, 1)
            if found:
                return found
            if t.row == 3 and t.front in (1, 2):
                return "belly", 0.5
        if t.face == "up" and abs(t.x) < 1:
            return "deep", 0.62
        return ("belly" if t.face == "down" else "coat"), 0.6
    a.box("face", "head", (-2.5, 2.5, hy, hy + 5, hz - 4, hz + 1), head)

    def muzzle(t):
        if t.face == "north" and t.row < 2 or t.face == "up" and t.row == 0:
            return "nose", 0.75 if t.row == 0 and t.col == 1 else 0.5
        if t.face in ("north", "down") or side(t) and t.row == 2:
            return "belly", 0.62
        return ("deep" if side(t) and t.front == 1 else "coat"), 0.6
    a.box("muzzle", "head", (-1.5, 1.5, hy, hy + 3, hz - 7, hz - 4), muzzle)
    e = 5 + k
    a.pair("ear", "head", (1.5, 3.5, hy + 4, hy + 4 + e, hz - 0.5, hz + 0.5),
           lambda t: ("dark", 0.6) if t.row == 0 or t.face == "up" else ("ear", 0.42 + 0.06 * t.row) if t.face == "north" else ("coat", 0.5),
           tilt=(0, 0, -42), about=(2, hy + 4, hz))
    if antlers:
        top = hy + 5
        horn = lambda t: ("tip", 0.6) if t.row == 0 or t.face == "up" else ("antler", 0.42 + 0.35 * (1 - t.row / t.h) - 0.1 * (t.row % 3 == 2))
        a.pair("beam", "head", (1, 2, top, top + antlers, hz - 2, hz - 1), horn, tilt=(14, 0, -12), about=(1.5, top, hz - 1.5))
        # Where the beam is at a height above its foot, leaning as it does.
        on = lambda up: (1.5 + up * math.sin(math.radians(12)), top + up * 0.95, hz - 1.5 + up * math.sin(math.radians(14)))

        def tine(name, up, long, tilt):
            x, y, z = on(up)
            a.pair(name, "head", (x - 0.5, x + 0.5, y - 0.5, y - 0.5 + long, z - 0.5, z + 0.5), horn, tilt=tilt, about=(x, y, z))
        tine("tine", 0.35 * antlers, 3, (-42, 0, -10))
        if antlers > 7:
            tine("branch", 0.55 * antlers, 5, (34, 0, -36)), tine("crown", 0.8 * antlers, 5, (-30, 0, -26))
    a.box("scut", "tail", (-1, 1, back - 4, back, 8 + k, 9 + k), lambda t: ("deep" if t.face == "up" or t.row == 0 else "rump", 0.62), tilt=(-14, 0, 0))
    p = leg_paint("coat", "belly", "hoof", 0.42)
    a.leg("front", x - 1.2, -5.5 - k, leg, leg * 0.48, p, w=2, d=2), a.leg("hind", x - 1.2, 5.5 + k, leg, leg * 0.54, p, w=2, d=2, back=True)
    a.gait = dict(walk=24, run=46, bob=0.6)
    return a


def wolf():
    a = Beast("wolf", {"coat": "#8d8780", "deep": "#4b4745", "pale": "#ddd3c2", "tan": "#a88d70", "nose": "#1c1819", "dark": "#2c2828",
                       "eye": "#1a1412", "iris": "#e0a53a", "glint": "#fbe9b8", "ear": "#7c6455"}, hair(0.085, 3))
    a.bone("body", "root", (0, 12, 0)), a.bone("neck", "body", (0, 15, -7)), a.bone("head", "neck", (0, 17, -10))
    a.bone("tail", "body", (0, 16, 9)), a.bone("tail_end", "tail", (0, 12, 13))

    def coat(t):
        if t.face == "up":
            return ("deep" if abs(t.x) < 2.6 - ragged(t, 0.8) else "coat"), 0.55
        if t.face == "down" or t.y < 10.6 + ragged(t, 1.8):
            return "pale", 0.5
        # The saddle: dark on the back, ragged down the flank, then grey, then a warm line above the belly.
        if t.y > 15.4 - ragged(t, 3) + max(0.0, t.z - 5) * 0.3:
            return "deep", 0.62
        if t.y < 12 + ragged(t, 1.4):
            return "tan", 0.58
        return "coat", 0.55
    a.box("chest", "body", (-3.5, 3.5, 9, 18, -7, 1), coat)
    a.box("loins", "body", (-3, 3, 10, 17, 1, 9), coat)

    def ruff(t):
        if t.face == "up":
            return "deep", 0.62
        if t.face == "north" or t.y < 14 + ragged(t, 2.4):
            return "pale", 0.56
        return ("deep" if t.y > 18 - ragged(t, 1.6) else "tan" if t.front < 1 + ragged(t, 1.4) else "coat"), 0.6
    a.box("ruff", "neck", (-4, 4, 11, 20, -11, -6), ruff, tilt=(-10, 0, 0))

    def head(t):
        if t.face == "north":
            # Slanted eyes under dark brows, and the pale mask of the cheeks.
            if t.row == 2 and t.col in (0, 5):
                # The lid comes down towards the nose.
                return ("deep", 0.4) if t.frow == 2 * FINE and t.fcol in (1, t.fw - 2) else ("iris", 0.6)
            if t.row == 2 and t.col in (1, 4):
                return "eye", 0.3
            if t.row == 1 and t.col in (0, 1, 4, 5):
                return "pale", 0.6
            if t.row == 0 or t.col in (2, 3):
                return "deep", 0.72 if t.row == 0 else 0.86
            return "pale", 0.6
        if side(t):
            if t.row == 2 and t.front == 0:
                return "iris", 0.55
            if t.row == 2 and t.front == 1:
                return "eye", 0.3
            if t.row > 3 - (t.front > 2):
                return "pale", 0.58
            return ("deep" if t.row == 0 else "coat" if t.front < 3 else "tan"), 0.6
        return ("deep" if t.face == "up" else "pale"), 0.6
    a.box("face", "head", (-3, 3, 15, 21, -15, -10), head)

    def muzzle(t):
        if t.face == "north":
            return ("nose", 0.75 if t.row == 0 else 0.4) if t.row < 2 else ("pale", 0.5)
        if t.face == "up":
            return ("nose", 0.6) if t.row == 0 else ("deep" if t.col == 1 else "coat", 0.72)
        if side(t):
            if t.row == 0 and t.front == 0:
                return "nose", 0.5
            return ("nose", 0.66) if t.row == 2 and t.front < 4 else ("coat" if t.row == 0 else "pale", 0.62)
        return "pale", 0.45
    a.box("muzzle", "head", (-1.5, 1.5, 15, 18, -20, -15), muzzle)
    a.pair("ear", "head", (1, 3, 20.5, 24.5, -12, -11), lambda t: ("ear", 0.4 + 0.08 * t.row) if t.face == "north" and t.row > 0 else ("deep", 0.6),
           tilt=(0, 0, -8), about=(2, 21, -11.5))
    brush = lambda t: ("deep" if t.face == "up" else "pale" if t.face == "down" else "coat", 0.55)
    a.box("brush", "tail", (-1.5, 1.5, 14, 17, 9, 15), brush, tilt=(52, 0, 0), about=(0, 16, 9))
    a.box("brush_end", "tail_end", (-1, 1, 9.5, 11.5, 12.4, 17.4), lambda t: ("dark", 0.6) if t.z > 15 - ragged(t, 1.4) else brush(t),
          tilt=(64, 0, 0), about=(0, 11, 12.6))
    p = leg_paint("coat", "pale", "tan", 0.62, 1)
    a.leg("front", 2.2, -5, 10, 5, p, w=2, d=3), a.leg("hind", 2.2, 7, 10, 5.5, p, w=2, d=3, back=True)
    a.gait = dict(walk=26, run=48, bob=0.5)
    return a


def rabbit():
    a = Beast("rabbit", {"coat": "#a98c68", "deep": "#7a6045", "belly": "#ece3d2", "ear": "#dba695", "nose": "#b86f66", "dark": "#5a4431",
                         "eye": "#1b1311", "glint": "#f6efe2"}, hair(0.07, 2))
    a.bone("body", "root", (0, 3, 1)), a.bone("head", "body", (0, 6, -2)), a.bone("ears", "head", (0, 10, -3)), a.bone("tail", "body", (0, 5, 5))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 1.8 + ragged(t, 1.4):
            return "belly", 0.55
        return ("deep" if t.face == "up" and abs(t.x) < 1.2 or side(t) and t.z > 3.5 and t.y > 4 else "coat"), 0.58
    a.box("haunch", "body", (-2.5, 2.5, 1, 7, 0, 5), coat)
    a.box("chest", "body", (-2, 2, 1, 6, -2.8, 0.2), coat, grow=-0.1)

    def head(t):
        if side(t):
            return eye(t, 1, 1) or ("belly" if t.row == 3 else "coat", 0.6)
        if t.face == "north":
            if t.row == 2 and t.col in (1, 2):
                return "nose", 0.6
            return ("belly" if t.row > 1 else "coat"), 0.6
        return ("deep" if t.face == "up" and abs(t.x) < 1 else "coat"), 0.6
    a.box("face", "head", (-2, 2, 5, 9, -6, -2), head)
    a.pair("ear", "ears", (0.3, 2.3, 9, 13, -3.5, -2.5), lambda t: ("dark", 0.6) if t.row == 0 or t.face == "up"
           else ("ear", 0.5 + 0.05 * t.row) if t.face == "north" else ("coat", 0.5), tilt=(12, 0, -7), about=(1.2, 9, -3))
    a.box("scut", "tail", (-1, 1, 3, 5, 5, 6), plain("belly", 0.65))
    p = lambda t: ("belly" if t.y < 1 else "coat", 0.52)
    a.leg("front", 1.3, -2, 3, 1.5, p, w=1, d=1), a.leg("hind", 2.2, 3, 3, 1.5, p, w=1, d=3, back=True)
    a.gait = dict(walk=30, run=46, bob=0.9, hops=True)
    return a


def hen():
    a = Beast("hen", {"coat": "#b8693a", "wing": "#8a4527", "deep": "#5b2f20", "tail": "#2c4a45", "red": "#cf3a32", "beak": "#e2ad4a", "leg": "#d9a549",
                      "eye": "#17100f", "glint": "#f4ead8", "neck": "#dd9a4e", "pale": "#eebd77"}, feathers)
    a.bone("body", "root", (0, 5, 0)), a.bone("head", "body", (0, 9, -3)), a.bone("tail", "body", (0, 9, 3))
    a.bone("wing_r", "body", (3, 9, -1)), a.bone("wing_l", "body", (-3, 9, -1))
    a.box("trunk", "body", (-3, 3, 4, 10, -4, 4), lambda t: ("neck" if t.z < -2.4 + ragged(t, 1.6) and t.y > 6.5 or t.face == "north" and t.row < 4
          else "deep" if t.face == "down" else "coat", 0.56))
    a.pair("feathers", "wing_r", (3, 4, 5, 9, -2, 4), lambda t: ("deep", 0.6) if t.row == 3 or t.front > 4 else ("tail", 0.66) if t.row == 2 and t.front > 1
           else ("wing", 0.6))
    a.box("throat", "head", (-1.5, 1.5, 8, 12, -5, -2), lambda t: ("neck" if t.row > 1 else "pale", 0.56))

    def head(t):
        if side(t):
            if found := bead(t, 1, 1):
                return found
            if t.front <= 1 and t.row <= 1:
                return "red", 0.62
        return "pale", 0.56
    a.box("face", "head", (-1.5, 1.5, 12, 15, -6, -2), head)
    a.box("beak", "head", (-0.5, 0.5, 12, 14, -8, -6), lambda t: ("beak", 0.62 if t.row == 0 else 0.42))
    a.box("comb", "head", (-0.5, 0.5, 15, 17, -6, -2), lambda t: ("red", 0.72 if t.row == 0 and t.col % 2 == 0 else 0.48))
    a.box("wattle", "head", (-0.5, 0.5, 10, 12, -7, -6), lambda t: ("red", 0.6 if t.row == 0 else 0.46))
    a.box("plume", "tail", (-1.5, 1.5, 8, 14, 3, 5), lambda t: ("tail", 0.85 if t.row == 0 else 0.62 if t.col % 2 else 0.42), tilt=(28, 0, 0))
    a.leg("leg", 1.5, 0, 4, 2, lambda t: ("leg", 0.62 if t.y > 1 and int(t.y) % 2 else 0.45), w=1, d=1)
    a.gait = dict(walk=30, run=42, bob=0.4, biped=True)
    return a


def bird():
    a = Beast("songbird", {"coat": "#5583a8", "cap": "#2b4a6b", "deep": "#22344a", "belly": "#e08b48", "pale": "#f1e6cf", "beak": "#3a3230",
                           "leg": "#5a4538", "eye": "#120d0d", "glint": "#f7f0e2"}, feathers)
    a.bone("body", "root", (0, 2, 0)), a.bone("head", "body", (0, 5, -2)), a.bone("tail", "body", (0, 4, 2))
    a.bone("wing_r", "body", (2, 5, -1)), a.bone("wing_l", "body", (-2, 5, -1))

    def coat(t):
        if t.face == "up":
            return "coat", 0.62
        if t.face == "down" or t.face == "north" and t.row == 3 or t.face != "north" and t.y < 3 and t.z > -1:
            return "pale", 0.58
        return ("belly" if t.z < -0.4 + ragged(t, 1.4) else "coat"), 0.6
    a.box("trunk", "body", (-2, 2, 2, 6, -3, 2), coat, tilt=(-14, 0, 0))

    def head(t):
        if side(t):
            if found := bead(t, 1, 1):
                return found
            if (t.front, t.row) == (2, 1):
                return "deep", 0.6
            return ("cap" if t.row == 0 else "belly" if t.front < 2 and t.row == 2 else "coat"), 0.64
        if t.face == "north":
            return ("cap" if t.row == 0 else "belly"), 0.62
        return "cap", 0.66
    a.box("face", "head", (-1.5, 1.5, 5, 8, -4, -1), head)
    a.box("beak", "head", (-0.5, 0.5, 6, 7, -5, -4), plain("beak"))
    # A pale bar across the wing, its long feathers dark.
    a.pair("feathers", "wing_r", (2, 3, 3, 6, -2, 3), lambda t: ("pale", 0.6) if t.front == 2 and t.row < 2 else ("deep", 0.6) if t.row == 2 or t.front > 2
           else ("cap" if t.face == "up" else "coat", 0.64), tilt=(-12, 0, 0))
    a.box("fan", "tail", (-1, 1, 3, 4, 1, 5), lambda t: ("deep" if t.face != "up" or t.row > 1 else "cap", 0.62), tilt=(-8, 0, 0))
    a.leg("leg", 1, 0, 2, 1, lambda t: ("leg", 0.5), w=1, d=1)
    a.gait = dict(walk=30, run=40, bob=0.9, biped=True, hops=True)
    return a


def crab():
    a = Beast("crab", {"shell": "#c9512c", "deep": "#8c2f20", "pale": "#efc49a", "claw": "#df7440", "tip": "#4c2320", "eye": "#130e0e",
                       "glint": "#f6ecda"}, shell_grain)
    a.bone("body", "root", (0, 3, 0))

    def shell(t):
        if t.face == "down":
            return "pale", 0.5
        if t.face != "up":
            return ("pale", 0.55) if t.row == t.h - 1 else ("shell", 0.6)
        # A darker heart on the shell, pale dots around it, and its notched edge.
        x, z = abs(t.x), t.z - 0.5
        if t.box.name == "dome":
            if x < 1 and z < 1 or 1 <= x < 2 and -2 < z < 0:
                return "deep", 0.66
            if (round(x + 0.5), round(z + 0.5)) in ((3, -1), (3, 2), (2, 2)):
                return "pale", 0.6
            return "shell", 0.62
        return ("deep" if (math.floor(t.x) + math.floor(t.z)) % 2 else "shell"), 0.62
    a.box("shell", "body", (-5, 5, 2, 5, -3, 4), shell)
    a.box("dome", "body", (-4, 4, 5, 6, -2, 3), shell)
    a.pair("stalk", "body", (1, 2, 5, 7, -3, -2), plain("claw"))
    a.pair("eyeball", "body", (1, 2, 7, 8, -3, -2), lambda t: ("glint", 0.8) if t.face == "up" else ("eye", 0.5))
    for s, sign in (("r", 1), ("l", -1)):
        a.bone(f"arm_{s}", "body", (5 * sign, 3, -2)), a.bone(f"pinch_{s}", f"arm_{s}", (7 * sign, 4, -5))
    a.pair("forearm", "arm_r", (4.5, 6.5, 2.5, 4.5, -5, -1), plain("claw"))

    def claw(t):
        if t.z < -8.8 - ragged(t, 0.8) * 0.5:
            return "tip", 0.55
        if t.face == "down" or t.y < 3:
            return "pale", 0.52
        return ("shell" if t.face == "up" and (math.floor(t.x) + math.floor(t.z)) % 3 == 0 else "claw"), 0.6
    a.pair("claw", "arm_r", (5, 9, 2, 5, -8, -5), claw)
    a.pair("nipper", "arm_r", (5, 6, 2, 5, -11, -8), claw)
    a.pair("thumb", "pinch_r", (8, 9, 2, 5, -10, -8), claw)
    for k, z in enumerate((-1, 1, 3)):
        for s, sign in (("r", 1), ("l", -1)):
            a.bone(f"step{k}_{s}", "body", (5 * sign, 3, z))
        turn = (14, 0, -14)[k]
        a.pair(f"thigh{k}", f"step{k}_r", (5, 9, 3, 4, z - 0.5, z + 0.5), lambda t: ("claw" if math.floor(abs(t.x)) % 3 else "deep", 0.58),
               tilt=(0, turn, 22), about=(5, 3, z))
        a.pair(f"point{k}", f"step{k}_r", (8.2, 9.2, 0, 5, z - 0.5 - turn * 0.07, z + 0.5 - turn * 0.07),
               lambda t: ("tip" if t.y < 1 else "pale" if t.y > 4 else "shell", 0.45 + 0.05 * t.y), tilt=(0, 0, 10), about=(8.7, 5, z))
    a.gait = dict(walk=20, run=30, bob=0.2, crab=True)
    return a


def all_beasts():
    return [cow(), pig(), sheep(), hen(), rabbit(), deer("roebuck", "#b8713c", 0, antlers=6), deer("doe", "#ab7345", 1, spots=True),
            deer("stag", "#946540", 1, antlers=12, mane="#5b3b28"), boar(), wolf(), bird(), crab()]
