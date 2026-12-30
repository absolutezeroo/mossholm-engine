"""The animals of the air, drawn as those of `beasts.py` are; their wings and how they fly are in `flight.py`."""
import math

from beasts import COATS, FINE, Beast, across, bead, chance, eye, feathers, hair, ragged, side
from flight import place, wings
from wilds import INK, jagged

COATS.update({
    "owl": {"grey": {"coat": "#8b857d", "deep": "#4b4643", "pale": "#cfc8bc", "disc": "#b3aba0"}, "dark": {"coat": "#6b4a34", "deep": "#33231b", "pale": "#a98258", "disc": "#8d6646"}},
    "snowy_owl": {"barred": {"bar": "#5d5650"}},
    "woodpecker": {"green": {"coat": "#6e8a3c", "wing": "#58702f", "bar": "#c9c98c", "belly": "#cdd0a4", "face": "#a9b27c", "nape": "#c8372c", "crown": "#c8372c", "vent": "#cdd0a4"},
                   "black": {"coat": "#2b292e", "wing": "#232126", "bar": "#2b292e", "belly": "#38353a", "face": "#2f2c31", "nape": "#c5302a", "crown": "#c5302a", "vent": "#38353a"}},
    "crow": {"hooded": {"coat": "#8f8d8c", "belly": "#9c9a97"}},
    "gull": {"young": {"coat": "#a08e78", "back": "#8a7560", "deep": "#4b3f36", "beak": "#4a4038", "spot": "#4a4038", "tail": "#6b5a4b", "leg": "#c59a8c"}},
    "eagle": {"white_headed": {"nape": "#ece5d6", "crown": "#f4eee0", "tail": "#ece5d6", "coat": "#4a3428", "deep": "#2d2019"},
              "young": {"nape": "#7a5636", "crown": "#6b4a30", "tail": "#d8cdb8", "coat": "#50382a", "bar": "#d8cdb8"}},
    "bat": {"rust": {"coat": "#a2643a", "deep": "#74452a", "belly": "#cf9c68"}, "grey": {"coat": "#6f6b6c", "deep": "#494648", "belly": "#a5a09c"}},
})


def outer(t):
    """Whether the texel is on the side of a folded wing that is seen, its upper one once it is open."""
    return t.face == ("east" if t.box.name.endswith("_r") else "west")


def plumed(a, cover, long, ends, under, bar=None, edge=None):
    """A wing of feathers: small ones over the arm, then long ones that part towards the rear, darker at their ends."""
    def paint(t):
        along, over = place(a, t)
        hand = not t.box.name.startswith("arm")
        a_, b_, _ = across(t)
        if t.face not in ("up", "down", "north", "south") and not outer(t):
            return (ends, 0.7) if hand and along > 0.75 or over > 0.88 else (under, 0.6)
        if t.box.name.startswith("feather"):
            return ends, 0.5
        lines = 0.10 * (1 if a_ % 4 == 0 else 0)
        if hand:
            return (ends if along > 0.45 + 0.1 * chance(b_ // 2, 3) else long), 0.6 - lines
        if bar and 0.44 < over < 0.62:
            return bar, 0.62
        if over < 0.46 + 0.08 * chance(a_ // 3, 5):
            return cover, 0.64
        return (edge if edge and over > 0.86 else long), 0.58 - lines
    return paint


def talons(leg, claw="nose", down=None):
    """The leg of a bird: `down` as far as it is feathered."""
    def paint(t):
        if t.y < 0.7:
            return claw if t.face == "north" else leg, 0.45
        if down and t.y > 0.4 * t.box.h:
            return down, 0.55
        return leg, 0.62 if int(t.y * 2) % 2 else 0.5
    return paint


def toes(a, x, z, paint, long=2.0):
    """The foot in front of each leg."""
    for side_, s in (("r", 1), ("l", -1)):
        a.bone(f"foot_{side_}", f"leg_low_{side_}", (s * x, 0.6, z))
    a.pair("toes", "foot_r", (x - 1, x + 1, 0, 1, z - long, z + 0.4), paint, tilt=(0.01, 0, 0), about=(x, 0, z))


# ------------------------------------------------------------------ owls
def owlish(name, ramps, tufts, barred, big=0.0):
    a = Beast(name, {**INK, "iris": "#f28c1c", "beak": "#3b332e", "leg": "#cdb58f", **ramps}, feathers)
    a.bone("body", "root", (0, 6.5, 0.4)), a.bone("head", "body", (0, 11.4, 0)), a.bone("lids", "head", (0, 13, -3)), a.bone("tail", "body", (0, 4, 3))

    def bars(t, size=3):
        b = math.floor(-t.y * FINE)
        return b % size == 0 and chance(across(t)[0] // 2, b // size, t.face == "north") < barred

    def coat(t):
        if t.face == "north" or side(t) and t.z < -1.4 + jagged(t, 1.2):
            # Streaks down its breast.
            a_, b_, _ = across(t)
            if t.y > 9.6 - ragged(t, 1):
                return "coat", 0.62
            return ("bar", 0.5) if chance(a_, b_ // 4, 7) < barred * 0.45 and b_ % 4 < 3 or bars(t, 4) else ("pale", 0.62)
        return ("bar", 0.5) if bars(t) else ("coat", 0.56)
    a.box("trunk", "body", (-3.5, 3.5, 2.2, 11.6, -3, 3.2), coat, tilt=(9, 0, 0), about=(0, 6, 0))

    def head(t):
        f = min(t.fcol, t.fw - 1 - t.fcol)
        if t.face == "north":
            return ("deep", 0.5) if t.frow == 0 or f == 0 else ("disc", 0.62)
        if bars(t, 4) and t.face != "down":
            return "bar", 0.5
        return ("coat" if t.face != "down" else "deep"), 0.6
    a.box("skull", "head", (-4, 4, 11, 17, -3.2, 3), head)

    def disc(t):
        # Two rounds that meet over the beak, each about a large eye.
        f, r = min(t.fcol, t.fw - 1 - t.fcol), t.frow
        if t.face != "north":
            return "deep", 0.5
        if 2 <= f <= 5 and 3 <= r <= 6:
            edge = f in (2, 5) and r in (3, 6)
            if edge:
                return "disc", 0.42
            if (f, r) == (3, 4):
                return "glint", 0.95
            return ("eye", 0.2) if f in (3, 4) and r in (4, 5) else ("iris", 0.62)
        if f in (6, 7) and r < 5:
            return "pale", 0.7
        if f == 0 and r in (0, 1, 8, 9) or r == 9 and f < 3:
            return "deep", 0.5
        return "disc", 0.66 - 0.05 * ((f + r) % 2)
    a.box("disc", "head", (-3.5, 3.5, 11.5, 16.5, -3.9, -3), disc)
    a.box("beak", "head", (-0.5, 0.5, 11.9, 13.7, -4.9, -3.6), lambda t: ("beak", 0.6 if t.frow < 2 else 0.4))
    # Under its brow while it is awake: they come before its eyes as it sleeps.
    a.pair("lid", "lids", (0.5, 2.5, 13, 15, -3.7, -2.7), lambda t: ("disc", 0.42 if t.frow == t.fh - 1 else 0.7))
    if tufts:
        a.pair("tuft", "head", (1.8, 3.6, 16.4, 19.4, -2.6, -1.6), lambda t: ("deep", 0.5) if t.face == "north" and t.fcol % 2 else ("coat", 0.6), tilt=(-10, 0, -22), about=(2.6, 16.5, -2))
    a.box("fan", "tail", (-2, 2, 0.4, 5, 2.5, 3.5), lambda t: ("bar" if math.floor(t.y * FINE) % 3 == 0 and barred > 0.2 else "coat", 0.55), tilt=(-14, 0, 0), about=(0, 5, 3))
    wings(a, (3.5, 9.6, -1.2), (7.6, 5), (6.8, 4.4), lambda t: ("bar", 0.5) if outer(t) and math.floor(place(a, t)[0] * 7) % 2 and chance(across(t)[1] // 2, 4) < barred + 0.15
          else plumed(a, "coat", "coat", "deep", "pale")(t), lean=66, shown=0.16, fingers=(0.8, 1.6, 1.4, 0.7))
    a.leg("leg", 1.7, -0.4, 3, 1.5, talons("leg", "nose", "pale"), w=2, d=2)
    toes(a, 1.7, -0.6, talons("leg"), 2)
    a.gait = dict(walk=18, run=30, bob=0.3, biped=True, dips=-40,
                  flight=dict(level=62, up=44, down=34, beat=0.62, trails=True, claws=True, lift=1.0, bob=0.6, crouch=0.8))
    return a


def owl():
    return owlish("owl", {"coat": "#8f6440", "deep": "#4a3122", "pale": "#d9bb8a", "disc": "#c0955f", "bar": "#4a3122"}, True, 0.4)


def snowy_owl():
    return owlish("snowy_owl", {"coat": "#efebe2", "deep": "#cbc4b8", "pale": "#faf6ee", "disc": "#f3eee4", "bar": "#dcd6ca", "iris": "#f2c62e", "leg": "#ece6da"}, False, 0.5)


# ------------------------------------------------------------------ in the woods
def woodpecker():
    a = Beast("woodpecker", {**INK, "coat": "#26242a", "wing": "#1f1d23", "bar": "#efe9dc", "belly": "#e3d6bd", "face": "#ece4d2", "nape": "#d0322a", "crown": "#26242a",
                             "vent": "#cf3b2e", "beak": "#4b4644", "leg": "#6d675f"}, feathers)
    a.bone("body", "root", (0, 4, 0)), a.bone("head", "body", (0, 6.6, -2.6)), a.bone("tail", "body", (0, 3, 3))

    def coat(t):
        if t.face == "up":
            return "coat", 0.6
        if t.z > 1.6 - jagged(t, 1) and t.y < 4.2:
            return "vent", 0.6
        return ("coat" if side(t) and t.y > 5 + ragged(t, 0.8) else "belly"), 0.58
    a.box("trunk", "body", (-2, 2, 2.4, 6.4, -3.6, 3.4), coat, tilt=(34, 0, 0), about=(0, 4, 0))

    def head(t):
        if t.face == "up":
            return ("nape" if t.z > -3.6 else "crown"), 0.62
        if side(t):
            if found := bead(t, 1, 1):
                return found
            # A white cheek, a black stripe from its beak.
            if t.row == 0:
                return ("nape" if t.front > 2 else "crown"), 0.6
            return ("coat", 0.5) if t.row == 2 and t.front < 3 else ("face", 0.62)
        if t.face == "south":
            return "nape", 0.6
        return ("crown" if t.row == 0 else "face"), 0.6
    a.box("face", "head", (-1.7, 1.7, 5.8, 9, -6, -2), head)
    a.box("beak", "head", (-0.5, 0.5, 6.7, 7.7, -9.2, -5.8), lambda t: ("beak", 0.65 if t.face == "up" else 0.45))
    a.box("stiff", "tail", (-1.1, 1.1, 0.3, 1.3, 2.4, 7.4), lambda t: ("bar" if t.fcol in (0, t.fw - 1) and t.face == "up" else "wing", 0.55), tilt=(22, 0, 0), about=(0, 3, 3))
    base = plumed(a, "bar", "wing", "wing", "face")

    def wing(t):
        along, over = place(a, t)
        if outer(t) and t.box.name.startswith("arm"):
            if over < 0.45:
                return ("bar", 0.62) if 0.18 < along < 0.62 else ("wing", 0.6)
            return ("bar" if (math.floor(along * 10) % 3 == 0) and across(t)[1] % 3 else "wing"), 0.55
        if outer(t) and math.floor(along * 9) % 3 == 1:
            return "bar", 0.55
        return base(t)
    wings(a, (2, 5.8, -2.4), (5, 3.4), (4.4, 2.8), wing, lean=36, fingers=(0.4, 0.9, 0.5))
    a.leg("leg", 1.1, 0.2, 2.6, 1.3, talons("leg"), w=1, d=1)
    toes(a, 1.1, 0.1, talons("leg"), 1.4)
    a.gait = dict(walk=26, run=36, bob=0.8, biped=True, hops=True, dips=-60,
                  flight=dict(level=30, up=46, down=44, beat=0.26, lift=0.8, bob=0.5, drums=True, rest=34, crouch=0.8))
    return a


def crow():
    a = Beast("crow", {**INK, "coat": "#2f3038", "deep": "#1c1c22", "belly": "#2f3038", "sheen": "#3b4256", "head": "#33343f", "beak": "#4b4946", "leg": "#3c3a38", "glint": "#f2ead9"}, feathers)
    a.bone("body", "root", (0, 5.5, 0)), a.bone("head", "body", (0, 8.4, -3.4)), a.bone("tail", "body", (0, 5.2, 4))
    a.box("trunk", "body", (-2.6, 2.6, 3.2, 8, -4.4, 4.4), lambda t: ("belly" if t.face in ("down", "north") or t.y < 5 else "coat", 0.58), tilt=(20, 0, 0), about=(0, 5.6, 0))

    def head(t):
        if side(t) and (found := bead(t, 1, 1)):
            return found
        return "head", 0.62 if t.face == "up" else 0.55
    a.box("face", "head", (-1.9, 1.9, 7.8, 11.6, -7.2, -3), head)
    a.box("beak", "head", (-0.8, 0.8, 8.4, 10.2, -11, -7), lambda t: ("beak", 0.78 if t.face == "up" else 0.34 if t.frow == 2 else 0.58))
    # Its throat is shaggy.
    a.box("throat", "head", (-1.4, 1.4, 6.4, 8.4, -6.2, -3.6), lambda t: ("head", 0.44 + 0.1 * (t.fcol % 2)), tilt=(14, 0, 0))
    a.box("fan", "tail", (-1.6, 1.6, 4.4, 5.4, 3, 9.4), lambda t: ("deep" if t.fcol % 2 else "sheen", 0.55), tilt=(16, 0, 0), about=(0, 5, 4))
    wings(a, (2.6, 7.2, -3), (7, 4.2), (6.6, 3.8), plumed(a, "sheen", "deep", "deep", "deep"), lean=16, fingers=(1.2, 2.0, 1.6, 0.8))
    a.leg("leg", 1.4, 0.4, 3.6, 1.8, talons("leg", "leg"), w=1, d=1)
    toes(a, 1.4, 0.2, talons("leg", "leg"), 2)
    a.gait = dict(walk=30, run=40, bob=0.4, biped=True, dips=-70, flight=dict(level=16, up=42, down=36, beat=0.5, lift=0.9, bob=0.5, crouch=1.1))
    return a


# ------------------------------------------------------------------ by the water
def heron():
    a = Beast("heron", {**INK, "coat": "#8d99a8", "deep": "#3a4150", "pale": "#e9e6de", "plume": "#c4ccd4", "beak": "#e0a23c", "leg": "#8b7a5a", "iris": "#f0cf4a", "stripe": "#262830"}, feathers)
    a.bone("body", "root", (0, 14, 0)), a.bone("neck", "body", (0, 15.6, -4.6)), a.bone("head", "neck", (0, 25, -6)), a.bone("tail", "body", (0, 12.6, 5))

    def coat(t):
        if t.face in ("down", "north") or t.face != "up" and t.y < 12.6 + ragged(t, 1.4):
            return "pale", 0.56
        return "coat", 0.58
    a.box("trunk", "body", (-2.6, 2.6, 11, 16.4, -5, 5.4), coat, tilt=(18, 0, 0), about=(0, 14, 0))

    def throat(t):
        # Two rows of dark dashes down the front of a white neck.
        if t.face == "north" and t.fcol in (0, t.fw - 1) and (t.frow // 2) % 2:
            return "stripe", 0.5
        return ("plume" if t.face == "south" else "pale"), 0.58
    a.box("neck_low", "neck", (-1.3, 1.3, 14.6, 20.4, -6.4, -3.8), throat, tilt=(-22, 0, 0), about=(0, 15.6, -4.6))
    a.box("neck_high", "neck", (-1.1, 1.1, 18.4, 25.6, -8.6, -6.4), throat, tilt=(-4, 0, 0), about=(0, 19, -7.6))
    # Long feathers hang from the foot of its neck.
    a.box("bib", "body", (-1, 1, 11.6, 16.2, -7.2, -6.2), lambda t: ("pale" if t.fcol % 2 else "plume", 0.62), tilt=(-12, 0, 0), about=(0, 16, -6.4))

    def head(t):
        if side(t):
            if t.frow in (3, 4) and t.ffront in (2, 3):
                return ("glint", 0.9) if (t.ffront, t.frow) == (2, 3) else ("eye", 0.25) if t.ffront == 2 or t.frow == 4 else ("iris", 0.6)
            return ("stripe", 0.5) if t.frow < 3 and t.ffront > 1 or t.frow == 3 and t.ffront > 4 else ("pale", 0.62)
        if t.face == "up":
            return ("pale", 0.66) if abs(t.x) < 0.6 else ("stripe", 0.5)
        return "pale", 0.6
    a.box("face", "head", (-1.4, 1.4, 24.2, 27.2, -10.6, -5.6), head)
    a.box("beak", "head", (-0.6, 0.6, 24.8, 26, -18.4, -10.4), lambda t: ("beak", 0.68 if t.face == "up" or t.frow == 0 else 0.46))
    a.box("crest", "head", (-0.5, 0.5, 25.8, 26.8, -6, 0.4), lambda t: ("stripe", 0.5), tilt=(16, 0, 0), about=(0, 26.4, -6))
    a.box("fan", "tail", (-1.6, 1.6, 11, 12, 4, 8), lambda t: ("coat", 0.5), tilt=(24, 0, 0), about=(0, 12.4, 5))
    wings(a, (2.6, 15.4, -3.4), (10.5, 5), (9, 4.6), plumed(a, "coat", "coat", "deep", "coat", edge="deep"), lean=20, shown=0.2, fingers=(1.0, 2.0, 1.8, 1.0))
    a.leg("leg", 1.3, 0.6, 11.4, 6, talons("leg", "leg"), w=1, d=1)
    toes(a, 1.3, 0.4, talons("leg", "leg"), 2.4)
    a.gait = dict(walk=22, run=30, bob=0.3, biped=True, dips=-80, bows=-130,
                  flight=dict(level=18, up=34, down=30, beat=1.0, trails=True, lift=0.8, bob=0.9, neck=52, drawn=(0, -1.6, -2.4), stabs=True, held=10, crouch=2.2, rise=-2))
    return a


def gull():
    a = Beast("gull", {**INK, "coat": "#f1eee6", "back": "#a4adb6", "deep": "#26262b", "tail": "#f4f1ea", "beak": "#ecb636", "spot": "#cc3a2c", "leg": "#dba497", "iris": "#efd66a"}, feathers)
    a.bone("body", "root", (0, 5.4, 0)), a.bone("head", "body", (0, 8.2, -3.6)), a.bone("tail", "body", (0, 5.4, 4.6))
    a.box("trunk", "body", (-2.6, 2.6, 3, 7.8, -4.6, 4.8), lambda t: ("back" if t.face == "up" and t.z > -2.6 + ragged(t, 1) else "coat", 0.6), tilt=(10, 0, 0), about=(0, 5.4, 0))

    def head(t):
        if side(t):
            c, r = t.ffront - 2, t.frow - 2
            if 0 <= c < 2 and 0 <= r < 2:
                return [("glint", 0.9), ("eye", 0.25), ("eye", 0.25), ("iris", 0.6)][2 * r + c]
        return "coat", 0.64
    a.box("face", "head", (-1.8, 1.8, 7.4, 11, -7.2, -3.2), head)

    def beak(t):
        if t.face in ("east", "west") and t.front < 1 and t.frow == t.fh - 1 or t.face == "down" and t.z < -9.4:
            return "spot", 0.55
        return "beak", 0.66 if t.face == "up" else 0.55
    a.box("beak", "head", (-0.6, 0.6, 8.2, 9.6, -10.4, -7), beak)
    a.box("hook", "head", (-0.5, 0.5, 7.7, 9.2, -10.9, -9.9), lambda t: ("beak", 0.5))
    a.box("fan", "tail", (-1.7, 1.7, 4.9, 5.9, 4, 8.6), lambda t: ("tail", 0.6), tilt=(8, 0, 0), about=(0, 5.4, 4.6))
    base = plumed(a, "back", "back", "deep", "coat", edge="tail")

    def wing(t):
        # White spots at the ends of its black feathers.
        if t.box.name.startswith("feather") and t.face != "down" and t.z > t.box.b[5] - 0.6:
            return "tail", 0.6
        return base(t)
    wings(a, (2.6, 6.9, -3.2), (9, 3.6), (9, 2.8), wing, lean=6, shown=0.2, fingers=(2.6, 1.8, 0.8))
    a.leg("leg", 1.4, 0.4, 3.4, 1.7, talons("leg", "leg"), w=1, d=1)
    toes(a, 1.4, 0.2, talons("leg", "leg"), 1.8)
    a.gait = dict(walk=26, run=36, bob=0.4, biped=True, dips=-70, flight=dict(level=8, up=36, down=26, beat=0.62, lift=0.8, bob=0.5, trails=True, sweep=2, held=11, crouch=1.1))
    return a


# ------------------------------------------------------------------ over the mountains
def eagle():
    a = Beast("eagle", {**INK, "coat": "#5c3f2b", "deep": "#33231a", "nape": "#b98444", "crown": "#9a6a38", "belly": "#553a28", "tail": "#4a3426", "bar": "#7a5a3e", "beak": "#3a3634",
                        "cere": "#e8b63c", "leg": "#e3ae38", "iris": "#d8892c"}, feathers)
    a.bone("body", "root", (0, 9, 0)), a.bone("head", "body", (0, 14.4, -4.4)), a.bone("tail", "body", (0, 6.8, 5))

    def coat(t):
        if t.face == "north" or side(t) and t.z < -3 + jagged(t, 1.6):
            return ("nape" if t.y > 12.4 - ragged(t, 1.4) else "belly"), 0.58
        return ("nape" if t.face == "up" and t.z < -2.6 + ragged(t, 1.8) else "coat"), 0.56
    a.box("trunk", "body", (-3.6, 3.6, 5.6, 13, -5.4, 5.2), coat, tilt=(38, 0, 0), about=(0, 9, 0))

    def head(t):
        if side(t):
            c, r = t.ffront - 2, t.frow - 3
            if r == -1 and -1 <= c < 3:
                return "deep", 0.35
            if 0 <= c < 2 and 0 <= r < 2:
                return [("glint", 0.9), ("eye", 0.25), ("eye", 0.25), ("iris", 0.62)][2 * r + c]
            return ("nape" if t.front > 2 else "crown"), 0.6
        return ("nape" if t.face == "south" or t.face == "up" and t.z > -6 else "crown"), 0.62
    a.box("face", "head", (-2.3, 2.3, 13.6, 18, -9, -3.6), head)
    a.box("mane", "head", (-2, 2, 11.8, 15, -7.2, -2.8), lambda t: ("nape", 0.5 + 0.08 * (across(t)[0] % 2)), tilt=(16, 0, 0), about=(0, 14, -4.4))
    a.box("beak", "head", (-0.9, 0.9, 14.4, 16.6, -11.4, -8.8), lambda t: ("cere", 0.62) if t.z > -10 else ("beak", 0.6 if t.face == "up" else 0.45))
    a.box("hook", "head", (-0.6, 0.6, 13, 16, -12.2, -11.2), lambda t: ("beak", 0.42 if t.frow > 3 else 0.55))
    a.box("fan", "tail", (-2.6, 2.6, 5.8, 6.8, 4, 11), lambda t: ("deep" if t.z > 9.2 else "tail" if math.floor(t.z * FINE) % 5 else "bar", 0.55), tilt=(32, 0, 0), about=(0, 6.8, 5))
    base = plumed(a, "coat", "coat", "deep", "belly", edge="deep")

    def wing(t):
        along, over = place(a, t)
        if not outer(t) and t.face in ("east", "west") and t.box.name.startswith("hand") and along < 0.4:
            return "bar", 0.6
        if outer(t) and t.box.name.startswith("arm") and 0.42 < over < 0.55:
            return "bar", 0.55
        return base(t)
    wings(a, (3.6, 11.4, -3.4), (13, 7.4), (11, 6.6), wing, lean=36, shown=0.12, fingers=(2.4, 3.8, 4.0, 3.2, 1.8))
    a.leg("leg", 2.1, 0.8, 6, 2.6, talons("leg", "nose", "coat"), w=2.4, d=2.4)
    toes(a, 2.1, 0.4, talons("leg", "nose"), 3)
    a.gait = dict(walk=20, run=28, bob=0.4, biped=True, dips=-50,
                  flight=dict(level=36, up=36, down=30, beat=0.9, lift=1.4, bob=0.9, claws=True, held=9, sweep=0, crouch=1.4))
    return a


# ------------------------------------------------------------------ of the caves and the flowers
def bat():
    a = Beast("bat", {**INK, "coat": "#6e4a35", "deep": "#432d23", "belly": "#a37b56", "ear": "#8a5a50", "skin": "#4a3431", "bone": "#7d5a4e", "nose": "#3a2523"}, hair(0.08, 2))
    a.bone("body", "root", (0, 2.6, 0)), a.bone("head", "body", (0, 4.4, -1.4))
    a.box("trunk", "body", (-1.8, 1.8, 0.8, 5, -1.6, 1.6), lambda t: ("belly" if t.face == "north" else "deep" if t.y < 1.6 else "coat", 0.58), tilt=(24, 0, 0), about=(0, 2.6, 0))

    def head(t):
        if t.face == "north":
            f, r = min(t.fcol, t.fw - 1 - t.fcol), t.frow
            if f in (1, 2) and r in (1, 2):
                return ("glint", 0.9) if (f, r) == (1, 1) else ("eye", 0.25)
            return ("nose", 0.5) if f == 3 and r in (3, 4) else ("belly", 0.6)
        return "coat", 0.6
    a.box("face", "head", (-2, 2, 4, 7, -3.6, -0.6), head)
    a.pair("ear", "head", (0.6, 2.6, 6, 8.4, -2, -1), lambda t: ("ear", 0.5 + 0.04 * t.frow) if t.face == "north" and 0 < t.fcol < t.fw - 1 and t.frow else ("deep", 0.6),
           tilt=(0, 0, -30), about=(1.4, 6.4, -1.5))

    def skin(t):
        # Skin between long thin bones, its rear edge notched.
        along, over = place(a, t)
        if over < 0.14:
            return "bone", 0.62
        rib = abs((along * 3 + over * 0.6) % 1.0 - 0.5) < 0.09
        return ("bone", 0.55) if rib else ("skin", 0.62 - 0.12 * over)
    wings(a, (1.8, 4.4, -0.4), (4.6, 3.8), (5, 3.6), skin, lean=74, shown=0.0, thin=0.6, fingers=(0.9, 0.5, 0.2))
    a.leg("leg", 0.9, 0.6, 1.4, 0.7, lambda t: ("bone", 0.5), w=1, d=1)
    a.gait = dict(walk=20, run=30, bob=0.2, biped=True, hops=True, dips=-20,
                  flight=dict(level=52, up=52, down=46, beat=0.22, lift=0.4, bob=0.5, held=12, trails=True, hangs=True, rise=0.5))
    return a


def bee():
    a = Beast("bee", {**INK, "coat": "#e2a02e", "deep": "#2b211c", "fuzz": "#d08d28", "wing": "#cfe0e8", "vein": "#9fb6c2"}, hair(0.07, 1))
    a.bone("body", "root", (0, 2.1, 0)), a.bone("head", "body", (0, 2.2, -1.4)), a.bone("tail", "body", (0, 2.2, 0.9))
    a.box("trunk", "body", (-1.25, 1.25, 1, 3.4, -1.4, 1), lambda t: ("deep" if t.face == "down" or abs(t.x) < 0.5 and t.face == "up" and -0.4 < t.z < 0.6 else "fuzz", 0.62))
    # Three dark bands and a dark end.
    a.box("abdomen", "tail", (-1.35, 1.35, 0.7, 3.2, 0.8, 4.8), lambda t: ("deep" if math.floor((t.z - 0.8) * FINE) % 3 == 2 or t.face == "south" else "coat", 0.6), tilt=(9, 0, 0), about=(0, 2.4, 0.8))
    a.box("dart", "tail", (-0.5, 0.5, 1, 2, 4.6, 5.6), lambda t: ("deep", 0.5), tilt=(9, 0, 0), about=(0, 2.4, 0.8))

    def head(t):
        f = min(t.fcol, t.fw - 1 - t.fcol)
        if side(t) and t.ffront < 2 and t.frow in (0, 1, 2) or t.face == "north" and f == 0 and t.frow < 3:
            return ("glint", 0.85) if side(t) and (t.ffront, t.frow) == (0, 0) else ("eye", 0.3)
        return ("fuzz" if t.face == "up" or t.face == "north" and t.frow < 2 else "deep"), 0.6
    a.box("face", "head", (-1.05, 1.05, 1.1, 3, -2.9, -1.2), head)
    a.pair("feeler", "head", (0.1, 1.1, 2.4, 3.4, -4.4, -2.2), lambda t: ("deep", 0.5), tilt=(26, -14, 0), about=(0.6, 3, -2.6), grow=-0.32)
    wings(a, (0.7, 3.5, -0.7), (3.4, 2), (2.6, 1.8), lambda t: ("vein", 0.55) if place(a, t)[1] < 0.3 or across(t)[0] % 4 == 0 else ("wing", 0.7), lean=-4, shown=0.5, thin=0.55, roll=58)
    a.leg("leg", 0.9, -0.5, 1.2, 0.6, lambda t: ("deep", 0.5), w=1, d=1), a.leg("hind", 0.9, 0.8, 1.2, 0.6, lambda t: ("fuzz" if t.y > 0.6 else "deep", 0.55), w=1, d=1, back=True)
    a.gait = dict(walk=24, run=34, bob=0.05, flight=dict(level=0, up=62, down=24, beat=0.1, lift=0.2, bob=0.08, held=24, sips=True))
    return a


def all_fliers():
    return [owl(), snowy_owl(), woodpecker(), crow(), heron(), gull(), eagle(), bat(), bee()]
