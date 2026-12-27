"""What each animal is made of: its boxes, its colours, how it stands and moves. Drawn and written by `creatures.py`.

Texels at 16 per block, the animal facing -Z, its right side +X, its feet at y = 0, as the player's character
(`tools/character_models/blocky.py`). Boxes only, wide calm areas, shading in bands, no noise but for fur by locks.
Our own shapes: proportions of the real animals, no other game's model or texture.
"""
import math


class Box:
    """A box on a bone. `tilt` turns it about `about` (or its bone's joint), in degrees around X, Y, Z."""

    def __init__(self, name, bone, b, paint, tilt=(0, 0, 0), about=None, grow=0.0):
        self.name, self.bone, self.b, self.paint = name, bone, b, paint
        self.tilt, self.about, self.grow = tilt, about, grow
        x0, x1, y0, y1, z0, z1 = b
        self.w, self.h, self.d = round(x1 - x0), round(y1 - y0), round(z1 - z0)
        assert min(self.w, self.h, self.d) >= 1, name


class Beast:
    def __init__(self, name, ramps):
        self.name, self.ramps = name, ramps
        self.bones, self.boxes, self.limbs, self.legs = [("root", None, (0, 0, 0))], [], [], []
        self.gait = {}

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

    def leg(self, name, x, z, top, knee, paint, w=3, d=3, back=False, parent="body"):
        """A leg of one piece that bends at `knee`, its foot on the ground."""
        for side, s in (("r", 1), ("l", -1)):
            leg = self.bone(f"{name}_{side}", parent, (x * s, top, z))
            self.bone(f"{name}_bend_{side}", leg, (x * s, knee, z))
            low = self.bone(f"{name}_low_{side}", leg, (x * s, knee, z))
            b = (x * s - w / 2, x * s + w / 2, 0, top, z - d / 2, z + d / 2)
            self.limbs.append((Box(f"{name}_limb_{side}", leg, b, paint), leg, f"{name}_bend_{side}", low, knee))
        self.legs.append((name, top, knee, back))


# ------------------------------------------------------------------ painting
# A painter: texel -> (ramp, shade). A texel has its box, face, column and row (from the top left of the face),
# the face's size `w`, `h`, the place `x`, `y`, `z` in the animal at rest, and `s` = -1..1 across the box.
def lit(t, base=0.5, top=0.68, low=0.30):
    """The shade by bands: light above, dark below, a darker lowest quarter of the sides."""
    if t.face == "up":
        return top
    if t.face == "down":
        return low
    share = (t.row + 0.5) / t.h
    return base + (0.09 if share < 0.2 else -0.13 if share > 0.8 else 0.0)


def plain(ramp):
    return lambda t: (ramp, lit(t))


def eye(t, col, row, w=2, h=2):
    """An eye on the side of a head: dark, a glint above in front, a pale edge behind."""
    c, r = t.front - col, t.row - row
    if 0 <= c < w and 0 <= r < h:
        return ("glint", 0.9) if (c, r) == (0, 0) else ("eye", 0.45)
    return None


def leg_paint(coat, sock, hoof, sock_from=0.55, hoof_rows=2):
    def paint(t):
        if t.y < hoof_rows:
            return hoof, lit(t, 0.45)
        if sock and t.y < sock_from * t.box.h:
            return sock, lit(t, 0.48)
        return coat, 0.5 if t.y < t.box.h - 3 else 0.56
    return paint


# ------------------------------------------------------------------ the animals
def pig():
    a = Beast("pig", {"skin": "#d99a8e", "nose": "#b9685f", "hoof": "#6b4a42", "eye": "#2a1d1c", "glint": "#efe6df",
                      "mud": "#a8705c"})
    a.bone("body", "root", (0, 9, 0)), a.bone("head", "body", (0, 11, -7)), a.bone("tail", "body", (0, 12, 8))

    def coat(t):
        if t.face in ("east", "west") and t.h - t.row <= 2:
            return "mud", 0.55
        return "skin", lit(t, 0.52)
    a.box("trunk", "body", (-5, 5, 5, 14, -7, 5), coat)
    a.box("rump", "body", (-4.5, 4.5, 5, 13, 5, 8), coat)

    def head(t):
        if t.face in ("east", "west"):
            return eye(t, 1, 2) or ("skin", lit(t, 0.55))
        return "skin", lit(t, 0.55)
    a.box("face", "head", (-4, 4, 7, 14, -13, -7), head)
    a.box("snout", "head", (-2, 2, 7, 11, -15, -13), lambda t: ("nose", 0.3) if t.face == "north" and t.row == 1 and t.col in (0, 3)
          else ("nose", lit(t, 0.62)))
    a.pair("ear", "head", (1.5, 4.5, 11.5, 15.5, -11, -10), lambda t: ("nose", 0.55) if t.face == "north" and t.col == 1 and t.row
           else ("skin", lit(t, 0.45)), tilt=(-35, 0, -22), about=(3, 13.5, -10))
    a.box("curl", "tail", (-0.5, 0.5, 11, 13, 8, 9), plain("skin"))
    a.box("curl_end", "tail", (0.5, 1.5, 12, 14, 8.5, 9.5), plain("skin"))
    p = leg_paint("skin", None, "hoof")
    a.leg("front", 3.2, -4.8, 6, 3, p), a.leg("hind", 3.2, 5.2, 6, 3, p, back=True)
    a.gait = dict(walk=22, run=34, bob=0.4)
    return a


def boar():
    a = Beast("boar", {"coat": "#715743", "mane": "#43332a", "pale": "#9a8570", "nose": "#8d6a60", "tusk": "#e4d8bd",
                       "hoof": "#2c2420", "eye": "#17100e", "glint": "#d9c9a8"})
    a.bone("body", "root", (0, 10, 0)), a.bone("head", "body", (0, 13, -8)), a.bone("tail", "body", (0, 13, 9))

    def coat(t):
        if t.face == "up" and abs(t.x) < 2:
            return "mane", 0.5
        if t.face in ("east", "west"):
            lock = (int(t.z * 2) * 7 + 3) % 5
            if t.row < 2 + (lock > 2):
                return "mane", 0.62
            if t.h - t.row <= 2:
                return "pale", 0.42
        return "coat", lit(t, 0.5)
    a.box("shoulders", "body", (-5, 5, 6, 17, -8, 1), coat)
    a.box("rump", "body", (-4.5, 4.5, 6, 15, 1, 9), coat)
    a.box("bristles", "body", (-1, 1, 16, 19, -7.5, 1.5), lambda t: ("mane", 0.7 if t.face == "up" or t.col % 3 == 0 else 0.45))

    def head(t):
        if t.face in ("east", "west"):
            return eye(t, 2, 2, 1, 2) or ("coat", lit(t, 0.52))
        return ("mane" if t.face == "up" and t.w > 3 and 2 <= t.col < t.w - 2 else "coat"), lit(t, 0.52)
    a.box("face", "head", (-3.5, 3.5, 8, 16, -14, -8), head)
    a.box("snout", "head", (-2, 2, 8, 12, -19, -14), lambda t: ("nose", 0.25 if t.row in (1, 2) and t.col in (0, 3) else 0.55)
          if t.face == "north" else ("pale", lit(t, 0.45)))
    a.pair("tusk", "head", (2, 3, 9, 12, -17, -16), plain("tusk"), tilt=(12, 0, -14), about=(2.5, 9, -16.5))
    a.pair("ear", "head", (1.5, 4.5, 14.5, 18.5, -10, -9), lambda t: ("mane", lit(t, 0.55)), tilt=(8, 0, -24), about=(3, 15, -9.5))
    a.box("whip", "tail", (-0.5, 0.5, 7, 13, 9, 10), lambda t: ("mane" if t.y < 9 else "coat", 0.5), tilt=(-14, 0, 0))
    p = leg_paint("coat", "mane", "hoof", 0.6)
    a.leg("front", 3, -5.5, 8, 4, p), a.leg("hind", 2.8, 6, 8, 4, p, back=True)
    a.gait = dict(walk=24, run=40, bob=0.5)
    return a


def cow():
    a = Beast("cow", {"coat": "#8a5a3c", "white": "#ded3c2", "nose": "#c79a8c", "horn": "#cdbd9c", "hoof": "#3a2f2a",
                      "eye": "#1d1412", "glint": "#f1e9dc", "udder": "#d8a296"})
    a.bone("body", "root", (0, 17, 0)), a.bone("neck", "body", (0, 21, -9)), a.bone("head", "neck", (0, 23, -13))
    a.bone("tail", "body", (0, 23, 11))
    # z0, z1, y0, y1 of each block of white: two patches with stepped edges
    spots = [(-8, -1, 18, 23), (-7, 1, 19, 22), (-6, -2, 16, 24), (3, 9, 13, 18), (4, 8, 13, 20), (2, 10, 14, 16)]

    def coat(t):
        if t.face == "down" or (t.face in ("north", "south") and t.row > t.h - 4):
            return "white", lit(t, 0.55)
        shift = 2 if t.x > 0 else 0  # not the same on both sides
        if any(z0 <= t.z - shift < z1 and y0 <= t.y < y1 for z0, z1, y0, y1 in spots) and t.face != "up":
            return "white", lit(t, 0.62)
        return "coat", lit(t, 0.52)
    a.box("trunk", "body", (-6, 6, 12, 24, -10, 3), coat)
    a.box("rump", "body", (-5.5, 5.5, 13, 24, 3, 11), coat)
    a.box("hips", "body", (-3, 3, 24, 25, 6, 10), plain("coat"))
    a.box("throat", "neck", (-3, 3, 14.5, 23.5, -14, -9), lambda t: ("white" if t.y < 17 else "coat", lit(t, 0.48)))
    a.box("udder", "body", (-2, 2, 11, 13, 4.5, 8.5), plain("udder"))

    def head(t):
        if t.face == "north" and t.w == 8 and 3 <= t.col <= 4:
            return "white", lit(t, 0.6)
        if t.face in ("east", "west"):
            found = eye(t, 1, 3)
            if found:
                return found
        return "coat", lit(t, 0.55)
    a.box("face", "head", (-4, 4, 19, 27, -19, -13), head)
    a.box("muzzle", "head", (-3, 3, 18, 23, -23, -19), lambda t: ("nose", 0.25) if t.face == "north" and t.row == 1 and t.col in (1, 4)
          else ("nose" if t.face == "north" or t.z < -21 else "white", lit(t, 0.6)))
    a.pair("horn", "head", (4, 6, 26, 27, -16, -15), plain("horn"), tilt=(0, 0, 18), about=(4, 26, -15.5))
    a.pair("horn_tip", "head", (5.4, 6.4, 27, 30, -16, -15), lambda t: ("horn", 0.75 if t.row < 2 else 0.5), tilt=(0, 0, 8), about=(5.9, 27, -15.5))
    a.pair("ear", "head", (4, 8, 23, 25, -15, -14), lambda t: ("nose", 0.5) if t.face == "north" and t.row else ("coat", lit(t, 0.5)),
           tilt=(0, 0, -16), about=(4, 24, -14.5))
    a.box("rope", "tail", (-0.5, 0.5, 13, 23, 11, 12), plain("coat"), tilt=(-6, 0, 0))
    a.box("tuft", "tail", (-1, 1, 9, 13, 11, 13), lambda t: ("white", lit(t, 0.45)), tilt=(-6, 0, 0))
    p = leg_paint("coat", "white", "hoof", 0.5)
    a.leg("front", 4, -7.5, 13, 6.5, p, w=3, d=4), a.leg("hind", 3.8, 8, 13, 7, p, w=3, d=4, back=True)
    a.gait = dict(walk=20, run=30, bob=0.5)
    return a


def sheep():
    a = Beast("sheep", {"wool": "#dcd6c6", "face": "#4a403a", "nose": "#2c2522", "hoof": "#26201e", "eye": "#c9a24a",
                        "glint": "#f3efe4", "ear": "#6e5a50"})
    a.bone("body", "root", (0, 12, 0)), a.bone("neck", "body", (0, 16, -6)), a.bone("head", "neck", (0, 18, -9))
    a.bone("tail", "body", (0, 16, 8))

    def wool(t):
        curl = (t.col + 2 * (t.row // 2)) % 4 == 0 and t.row % 2 == 0
        return "wool", lit(t, 0.52, 0.7, 0.32) - (0.13 if curl and t.face != "up" else 0.07 if curl else 0)
    a.box("fleece", "body", (-6, 6, 8, 19, -7, 7), wool)
    a.box("back", "body", (-4, 4, 19, 20, -5, 6), wool)
    a.box("rump", "body", (-5, 5, 9, 18, 7, 9), wool)
    a.box("collar", "neck", (-3.5, 3.5, 11.5, 19.5, -10, -6), wool)

    def head(t):
        if t.face in ("east", "west"):
            return eye(t, 1, 2, 2, 1) or ("face", lit(t, 0.52))
        return "face", lit(t, 0.52)
    a.box("face", "head", (-2.5, 2.5, 14, 20, -14, -9), head)
    a.box("muzzle", "head", (-1.5, 1.5, 14, 17, -16, -14), lambda t: ("nose", 0.5) if t.face == "north" and t.row == 0 else ("face", lit(t, 0.58)))
    a.box("cap", "head", (-3, 3, 19, 22, -12.5, -8.5), wool)
    a.pair("ear", "head", (2.5, 6.5, 17, 19, -11, -10), lambda t: ("ear", 0.6) if t.face == "north" else ("face", lit(t, 0.5)),
           tilt=(0, 0, -28), about=(2.5, 18, -10.5))
    a.box("dock", "tail", (-1.5, 1.5, 11, 17, 9, 11), wool)
    p = leg_paint("face", None, "hoof")
    a.leg("front", 3.5, -4.5, 9, 4.5, p), a.leg("hind", 3.5, 5, 9, 5, p, back=True)
    a.gait = dict(walk=24, run=36, bob=0.4)
    return a


def deer(name, coat_hex, size, antlers=None, spots=False):
    """A slender one on long legs. `size` 0: a roe, 1: a hind of the large kind."""
    a = Beast(name, {"coat": coat_hex, "belly": "#cdb79a", "rump": "#efe6d6", "nose": "#241b18", "hoof": "#2b2220",
                     "eye": "#150f0e", "glint": "#efe4d0", "antler": "#7b6249", "tip": "#d6c6a4", "ear": "#e0c9ae"})
    k = size
    leg, h = 12 + 3 * k, 8 + k
    back, x = leg - 1 + h, 3 + 0.5 * k
    a.bone("body", "root", (0, leg + 2, 0)), a.bone("neck", "body", (0, back - 2, -7 - k))
    a.bone("head", "neck", (0, back + 4 + k, -10 - k)), a.bone("tail", "body", (0, back - 1, 8 + k))

    def coat(t):
        if t.face == "down" or (t.face in ("east", "west") and t.h - t.row <= 2):
            return "belly", lit(t, 0.5)
        if spots and t.face in ("east", "west", "up") and (int(t.z) * 3 + int(t.y) * 5 + int(t.x)) % 11 == 0:
            return "rump", 0.6
        return "coat", lit(t, 0.52)

    def behind(t):
        if t.face == "south":
            return "rump", lit(t, 0.62)
        return coat(t)
    a.box("chest", "body", (-x, x, leg - 1, back, -8 - k, 1), coat)
    a.box("flank", "body", (-x + 0.5, x - 0.5, leg, back, 1, 8 + k), behind)
    n = 6 + k
    a.box("throat", "neck", (-1.5, 1.5, back - 4, back - 4 + n + 3, -9 - k, -5 - k),
          lambda t: ("belly" if t.face == "north" and t.row < 4 else "coat", lit(t, 0.5)), tilt=(-24, 0, 0), about=(0, back - 3, -7 - k))
    hy, hz = back + 3 + k, -10 - k

    def head(t):
        if t.face in ("east", "west"):
            return eye(t, 1, 1) or ("coat", lit(t, 0.56))
        return "coat", lit(t, 0.56)
    a.box("face", "head", (-2.5, 2.5, hy, hy + 5, hz - 4, hz + 1), head)
    a.box("muzzle", "head", (-1.5, 1.5, hy, hy + 3, hz - 7, hz - 4), lambda t: ("nose", 0.5) if t.face == "north" and t.row < 2
          else ("belly" if t.row > 1 or t.face == "down" else "coat", lit(t, 0.58)))
    e = 5 + k
    a.pair("ear", "head", (1.5, 3.5, hy + 4, hy + 4 + e, hz - 0.5, hz + 0.5),
           lambda t: ("ear", 0.55) if t.face == "north" and 0 < t.row < t.h - 1 else ("coat", lit(t, 0.45)),
           tilt=(0, 0, -42), about=(2, hy + 4, hz))
    if antlers:
        top = hy + 5
        horn = lambda t: ("tip" if t.y > top + 0.8 * antlers else "antler", lit(t, 0.55))
        a.pair("beam", "head", (1, 2, top, top + antlers, hz - 2, hz - 1), horn, tilt=(14, 0, -12), about=(1.5, top, hz - 1.5))
        # Where the beam is at a height above its foot, leaning as it does.
        on = lambda up: (1.5 + up * math.sin(math.radians(12)), top + up * 0.95, hz - 1.5 + up * math.sin(math.radians(14)))

        def tine(name, up, long, tilt):
            x, y, z = on(up)
            a.pair(name, "head", (x - 0.5, x + 0.5, y - 0.5, y - 0.5 + long, z - 0.5, z + 0.5), horn, tilt=tilt, about=(x, y, z))
        tine("tine", 0.35 * antlers, 3, (-42, 0, -10))
        if antlers > 7:
            tine("branch", 0.55 * antlers, 5, (34, 0, -36)), tine("crown", 0.8 * antlers, 5, (-30, 0, -26))
    a.box("scut", "tail", (-1, 1, back - 4, back, 8 + k, 9 + k), lambda t: ("rump" if t.face != "up" else "coat", lit(t, 0.62)), tilt=(-14, 0, 0))
    p = leg_paint("coat", "belly", "hoof", 0.42)
    a.leg("front", x - 1.2, -5.5 - k, leg, leg * 0.48, p, w=2, d=2), a.leg("hind", x - 1.2, 5.5 + k, leg, leg * 0.54, p, w=2, d=2, back=True)
    a.gait = dict(walk=24, run=46, bob=0.6)
    return a


def wolf():
    a = Beast("wolf", {"coat": "#7d7a78", "dark": "#4a4848", "pale": "#c9c1b4", "nose": "#1c1819", "eye": "#c98f2e",
                       "glint": "#f2dfa8", "ear": "#5d5048"})
    a.bone("body", "root", (0, 12, 0)), a.bone("neck", "body", (0, 15, -7)), a.bone("head", "neck", (0, 17, -10))
    a.bone("tail", "body", (0, 16, 9)), a.bone("tail_end", "tail", (0, 12, 13))

    def coat(t):
        if t.face == "up":
            return ("dark" if abs(t.x) < 2 else "coat"), 0.62
        if t.face == "down" or (t.face in ("east", "west") and t.h - t.row <= 2):
            return "pale", lit(t, 0.48)
        if t.face in ("east", "west") and t.row < 2 + (int(t.z * 2) * 5 % 3 == 0):
            return "dark", 0.62
        return "coat", lit(t, 0.52)
    a.box("chest", "body", (-3.5, 3.5, 9, 18, -7, 1), coat)
    a.box("loins", "body", (-3, 3, 10, 17, 1, 9), coat)

    def ruff(t):
        if t.face == "north" or (t.face in ("east", "west") and t.h - t.row <= 3):
            return "pale", lit(t, 0.5)
        return ("dark" if t.face == "up" else "coat"), lit(t, 0.55)
    a.box("ruff", "neck", (-4, 4, 11, 20, -11, -6), ruff, tilt=(-10, 0, 0))

    def head(t):
        if t.face == "north":
            if t.row == 2 and t.col in (1, t.w - 2):
                return "eye", 0.6
            if t.row == 2 and t.col in (0, t.w - 1):
                return "nose", 0.5
            return ("pale" if t.row > 3 else "coat"), lit(t, 0.58)
        if t.face in ("east", "west"):
            if t.row == 2 and t.front == 0:
                return "eye", 0.55
            return ("pale" if t.row > 3 else "coat"), lit(t, 0.55)
        return ("dark" if t.face == "up" else "pale"), lit(t, 0.55, 0.6)
    a.box("face", "head", (-3, 3, 15, 21, -15, -10), head)

    def muzzle(t):
        if t.face == "north" and t.row == 0:
            return "nose", 0.5
        if t.face == "up":
            return ("nose" if t.row == 0 and t.box.b[4] + 1 > t.z else "coat"), 0.6
        return ("nose", 0.6) if t.face in ("east", "west") and t.row == 2 and t.front < 4 else ("pale", lit(t, 0.55))
    a.box("muzzle", "head", (-1.5, 1.5, 15, 18, -20, -15), muzzle)
    a.pair("ear", "head", (1, 3, 20.5, 24.5, -12, -11), lambda t: ("ear", 0.55) if t.face == "north" and t.row > 1 else ("dark", lit(t, 0.5)),
           tilt=(0, 0, -8), about=(2, 21, -11.5))
    brush = lambda t: ("dark" if t.face == "up" else "coat", lit(t, 0.5))
    a.box("brush", "tail", (-1.5, 1.5, 14, 17, 9, 15), brush, tilt=(52, 0, 0), about=(0, 16, 9))
    a.box("brush_end", "tail_end", (-1, 1, 9.5, 11.5, 12.4, 17.4), lambda t: ("dark", 0.5) if t.z > 14.5 else brush(t), tilt=(64, 0, 0), about=(0, 11, 12.6))
    p = leg_paint("coat", "pale", "pale", 0.5, 2)
    a.leg("front", 2.2, -5, 10, 5, p, w=2, d=3), a.leg("hind", 2.2, 7, 10, 5.5, p, w=2, d=3, back=True)
    a.gait = dict(walk=26, run=48, bob=0.5)
    return a


def rabbit():
    a = Beast("rabbit", {"coat": "#a08767", "belly": "#e2d8c6", "ear": "#cf9d8c", "nose": "#a86a62", "eye": "#1b1311", "glint": "#efe6d8"})
    a.bone("body", "root", (0, 3, 1)), a.bone("head", "body", (0, 6, -2)), a.bone("ears", "head", (0, 10, -3)), a.bone("tail", "body", (0, 5, 5))
    coat = lambda t: ("belly" if t.face == "down" or t.h - t.row <= 1 and t.face != "up" else "coat", lit(t, 0.52))
    a.box("haunch", "body", (-2.5, 2.5, 1, 7, 0, 5), coat)
    a.box("chest", "body", (-2, 2, 1, 6, -2.8, 0.2), coat, grow=-0.1)

    def head(t):
        if t.face in ("east", "west"):
            return eye(t, 1, 1) or ("coat", lit(t, 0.56))
        if t.face == "north" and t.row == 2 and t.col in (1, 2):
            return "nose", 0.6
        return ("belly" if t.face == "north" and t.row > 2 else "coat"), lit(t, 0.56)
    a.box("face", "head", (-2, 2, 5, 9, -6, -2), head)
    a.pair("ear", "ears", (0.3, 2.3, 9, 13, -3.5, -2.5), lambda t: ("ear", 0.55) if t.face == "north" and t.row else ("coat", lit(t, 0.5)),
           tilt=(12, 0, -7), about=(1.2, 9, -3))
    a.box("scut", "tail", (-1, 1, 3, 5, 5, 6), plain("belly"))
    p = lambda t: ("belly" if t.y < 1 else "coat", 0.5)
    a.leg("front", 1.3, -2, 3, 1.5, p, w=1, d=1), a.leg("hind", 2.2, 3, 3, 1.5, p, w=1, d=3, back=True)
    a.gait = dict(walk=30, run=46, bob=0.9, hops=True)
    return a


def hen():
    a = Beast("hen", {"coat": "#b0683a", "wing": "#87492a", "tail": "#2f3a35", "red": "#c23a32", "beak": "#dba64a", "leg": "#cf9a44",
                      "eye": "#17100f", "glint": "#f4ead8", "neck": "#d08a48"})
    a.bone("body", "root", (0, 5, 0)), a.bone("head", "body", (0, 9, -3)), a.bone("tail", "body", (0, 9, 3))
    a.bone("wing_r", "body", (3, 9, -1)), a.bone("wing_l", "body", (-3, 9, -1))
    a.box("trunk", "body", (-3, 3, 4, 10, -4, 4), lambda t: ("neck" if t.face == "north" and t.row < 3 else "coat", lit(t, 0.52)))
    a.pair("feathers", "wing_r", (3, 4, 5, 9, -2, 4), lambda t: ("wing", 0.4 if (t.col + t.row) % 3 == 0 else 0.56))
    a.box("throat", "head", (-1.5, 1.5, 8, 12, -5, -2), lambda t: ("neck", lit(t, 0.52)))

    def head(t):
        if t.face in ("east", "west") and (t.front, t.row) == (1, 1):
            return "eye", 0.4
        return "neck", lit(t, 0.58)
    a.box("face", "head", (-1.5, 1.5, 12, 15, -6, -2), head)
    a.box("beak", "head", (-0.5, 0.5, 12, 14, -8, -6), plain("beak"))
    a.box("comb", "head", (-0.5, 0.5, 15, 17, -6, -2), lambda t: ("red", 0.6 if t.col % 2 else 0.45))
    a.box("wattle", "head", (-0.5, 0.5, 10, 12, -7, -6), plain("red"))
    a.box("plume", "tail", (-1.5, 1.5, 8, 14, 3, 5), lambda t: ("tail", 0.65 if t.row < 2 else 0.45), tilt=(28, 0, 0))
    a.leg("leg", 1.5, 0, 4, 2, lambda t: ("leg", 0.55 if t.y > 1 else 0.4), w=1, d=1)
    a.gait = dict(walk=30, run=42, bob=0.4, biped=True)
    return a


def bird():
    a = Beast("songbird", {"coat": "#4f7391", "cap": "#2d4257", "belly": "#d9864a", "pale": "#e8dcc6", "beak": "#3a3230", "leg": "#5a4538",
                       "eye": "#120d0d", "glint": "#f2ead9"})
    a.bone("body", "root", (0, 2, 0)), a.bone("head", "body", (0, 5, -2)), a.bone("tail", "body", (0, 4, 2))
    a.bone("wing_r", "body", (2, 5, -1)), a.bone("wing_l", "body", (-2, 5, -1))
    a.box("trunk", "body", (-2, 2, 2, 6, -3, 2), lambda t: ("belly" if t.face in ("north", "down") or t.face != "up" and t.h - t.row <= 2 and t.z < 0.5
                                                       else "pale" if t.face != "up" and t.h - t.row <= 2 else "coat", lit(t, 0.55)), tilt=(-14, 0, 0))

    def head(t):
        if t.face in ("east", "west"):
            if (t.front, t.row) == (0, 1):
                return "eye", 0.4
            return ("cap" if t.row == 0 else "belly" if t.front < 2 else "coat"), lit(t, 0.56)
        return ("cap" if t.face == "up" or t.row == 0 else "belly" if t.face == "north" else "coat"), lit(t, 0.56)
    a.box("face", "head", (-1.5, 1.5, 5, 8, -4, -1), head)
    a.box("beak", "head", (-0.5, 0.5, 6, 7, -5, -4), plain("beak"))
    a.pair("feathers", "wing_r", (2, 3, 3, 6, -2, 3), lambda t: ("cap", 0.6) if t.row == 2 or t.front > 3 else ("coat", lit(t, 0.48)), tilt=(-12, 0, 0))
    a.box("fan", "tail", (-1, 1, 3, 4, 1, 5), lambda t: ("cap", lit(t, 0.55)), tilt=(-8, 0, 0))
    a.leg("leg", 1, 0, 2, 1, lambda t: ("leg", 0.5), w=1, d=1)
    a.gait = dict(walk=30, run=40, bob=0.9, biped=True, hops=True)
    return a


def crab():
    a = Beast("crab", {"shell": "#c4502f", "pale": "#e6b088", "claw": "#d8693c", "tip": "#5a2a22", "eye": "#130e0e", "glint": "#efe2cf"})
    a.bone("body", "root", (0, 3, 0))

    def shell(t):
        if t.face == "up" and (abs(t.x), round(t.z)) in ((1.5, 1), (2.5, 2)):
            return "pale", 0.5
        if t.face == "down" or t.face != "up" and t.row == t.h - 1:
            return "pale", 0.45
        return "shell", lit(t, 0.5, 0.62)
    a.box("shell", "body", (-5, 5, 2, 5, -3, 4), shell)
    a.box("dome", "body", (-4, 4, 5, 6, -2, 3), shell)
    a.pair("stalk", "body", (1, 2, 5, 7, -3, -2), plain("claw"))
    a.pair("eyeball", "body", (1, 2, 7, 8, -3, -2), lambda t: ("glint", 0.8) if t.face == "up" else ("eye", 0.5))
    for s, sign in (("r", 1), ("l", -1)):
        a.bone(f"arm_{s}", "body", (5 * sign, 3, -2)), a.bone(f"pinch_{s}", f"arm_{s}", (7 * sign, 4, -5))
    a.pair("forearm", "arm_r", (4.5, 6.5, 2.5, 4.5, -5, -1), plain("claw"))
    claw = lambda t: ("tip" if t.z < -9.4 else "claw", lit(t, 0.55))
    a.pair("claw", "arm_r", (5, 9, 2, 5, -8, -5), claw)
    a.pair("nipper", "arm_r", (5, 6, 2, 5, -11, -8), claw)
    a.pair("thumb", "pinch_r", (8, 9, 2, 5, -10, -8), claw)
    for k, z in enumerate((-1, 1, 3)):
        for s, sign in (("r", 1), ("l", -1)):
            a.bone(f"step{k}_{s}", "body", (5 * sign, 3, z))
        turn = (14, 0, -14)[k]
        a.pair(f"thigh{k}", f"step{k}_r", (5, 9, 3, 4, z - 0.5, z + 0.5), plain("claw"), tilt=(0, turn, 22), about=(5, 3, z))
        a.pair(f"point{k}", f"step{k}_r", (8.2, 9.2, 0, 5, z - 0.5 - turn * 0.07, z + 0.5 - turn * 0.07), lambda t: ("tip" if t.y < 1 else "shell", 0.52),
               tilt=(0, 0, 10), about=(8.7, 5, z))
    a.gait = dict(walk=20, run=30, bob=0.2, crab=True)
    return a


def all_beasts():
    return [cow(), pig(), sheep(), hen(), rabbit(), deer("roebuck", "#a5683c", 0, antlers=6), deer("doe", "#94633f", 1),
            deer("stag", "#7f5437", 1, antlers=12), boar(), wolf(), bird(), crab()]
