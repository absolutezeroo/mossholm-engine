"""The animals of the water and its banks, drawn as those of `beasts.py` are, and how they swim: `swim`, `tread` (they stay
where they are) and, for those without legs, all the rest (`water_clips`, `water_acts`). A fish is a body that bends in three:
its front, its rear and its tail, each later than the one before.
"""
import math

from beasts import COATS, FINE, Beast, across, bead, chance, eye, feathers, hair, plain, ragged, shell_grain, side, skin
import scales
from fliers import plumed, talons, toes
from flight import still, wings
from tufts import flat, mixed
from wilds import INK, blobs, jagged, paws

COATS.update({
    "salmon": {"red": {"back": "#a8372c", "coat": "#c4452f", "belly": "#d98a6a", "head": "#56704a", "spot": "#5a2320", "fin": "#8f3227"}},
    "trout": {"rainbow": {"back": "#55735c", "coat": "#b9c0b0", "belly": "#ece9dc", "band": "#d2697a", "red": "#3a4038", "fin": "#8f9a80"}},
    "sardine": {},
    "cave_fish": {},
    "jellyfish": {"blue": {"coat": "#7fb4dd", "rim": "#4a7fb8", "pale": "#cfe6f4", "arm": "#a9cfe8"}, "amber": {"coat": "#dfa05a", "rim": "#a8602e", "pale": "#f4dcb0", "arm": "#eac38a"}},
    "duck": {"female": {"cap": "#8a6a48", "ring": "#8a6a48", "chest": "#9a7a54", "coat": "#a4865e", "deep": "#5d4630", "back": "#7a5d40", "beak": "#c98a3a", "tail": "#8a6a48"},
             "white": {"cap": "#f1ece0", "ring": "#f1ece0", "chest": "#f1ece0", "coat": "#f4efe4", "deep": "#ddd6c6", "back": "#ece6d8", "tail": "#f1ece0", "blue": "#ece6d8"}},
    "frog": {"brown": {"mouth": "#4a3826", "coat": "#8a6a42", "deep": "#5a4229", "belly": "#d9c79c"}, "blue": {"mouth": "#1d2a4e", "coat": "#3f78c4", "deep": "#1d2a4e", "belly": "#8fb4dd"}, "yellow": {"mouth": "#5a4a24", "coat": "#d9b63a", "deep": "#3a3222", "belly": "#efe0a0"}},
    "beaver": {"dark": {"coat": "#5d4030", "deep": "#3d2a21", "pale": "#8a6a50"}},
    "otter": {"dark": {"coat": "#5a4334", "deep": "#3c2c23", "pale": "#b59a7c"}},
    "sea_turtle": {"olive": {"shell": "#6f7a45", "seam": "#c9c08a", "coat": "#7d8a5e", "deep": "#454e30"}},
    "seal": {"spotted": {"coat": "#b4aca0", "deep": "#6f675e", "pale": "#dcd5c8"}, "dark": {"coat": "#5b5654", "deep": "#3b3736", "pale": "#8b8480"}, "white": {"coat": "#efeade", "deep": "#cfc8ba", "pale": "#f8f4ea"}},
})


def low(t, at):
    """How high the texel is on the body: 0 under it, 1 on its back."""
    c, h = at
    return (t.y - c) / h + 0.5


# ------------------------------------------------------------------ fish
def fish(name, ramps, size, coat, fins, head=None, sees=True, hook=0.0, grain=None):
    """`size`: how long, how high and how wide its body is; `coat` and `head` say a texel's colour from how high it is, 0
    to 1; `fins`: how high the one on its back and that of its tail are, and how deep the fork of that one is."""
    long, high, wide = size
    dorsal, tail, fork = fins
    a = Beast(name, {**INK, **ramps}, grain or SCALES)
    c = 0.3 + 0.62 * high
    z = lambda share: share * long
    a.bone("body", "root", (0, c, z(-0.05))), a.bone("rear", "body", (0, c, z(0.10))), a.bone("tail", "rear", (0, c, z(0.32)))
    for s, sign in (("r", 1), ("l", -1)):
        a.bone(f"fin_{s}", "body", (sign * 0.42 * wide, c - 0.18 * high, z(-0.2)))
    skin_ = lambda t: coat(t, low(t, (c, high)))
    face = lambda t: (head or coat)(t, low(t, (c, high)))

    def front(t):
        if sees and side(t):
            found = bead(t, min(max(1, round(0.07 * long)), t.fw // FINE - 1), max(0, round(0.1 * high)))
            if found:
                return found
        return face(t)
    def mouth(t):
        ramp, shade = face(t)
        shut = t.fh > 3 and t.frow == t.fh - 2
        return (ramp, 0.3) if shut and (t.face == "north" or side(t) and t.ffront < 2) else (ramp, shade)
    a.box("trunk", "body", (-0.36 * wide, 0.36 * wide, c - 0.5 * high, c + 0.5 * high, z(-0.27), z(0.11)), skin_)
    # Wider in its middle than along its back and its belly.
    a.box("flank", "body", (-0.5 * wide, 0.5 * wide, c - 0.31 * high, c + 0.27 * high, z(-0.245), z(0.085)), skin_)
    a.box("face", "body", (-0.41 * wide, 0.41 * wide, c - 0.40 * high, c + 0.36 * high, z(-0.41), z(-0.22)), front)
    a.box("nose", "body", (-0.29 * wide, 0.29 * wide, c - 0.32 * high, c + 0.16 * high, z(-0.49), z(-0.36)), mouth)
    if hook:
        a.box("hook", "body", (-0.3, 0.3, c - 0.34 * high, c - 0.34 * high + hook, z(-0.53), z(-0.47)), face)
    a.box("hips", "rear", (-0.31 * wide, 0.31 * wide, c - 0.38 * high, c + 0.38 * high, z(0.09), z(0.24)), skin_)
    a.box("stalk", "rear", (-0.22 * wide, 0.22 * wide, c - 0.2 * high, c + 0.22 * high, z(0.22), z(0.36)), skin_)
    thin = 0.28

    def fan(t):
        # Rays from its stalk, its end forked.
        up = abs(t.y - c) / (tail / 2)
        if t.z > z(0.52) - fork * (1 - up) * z(0.12) or tail > 3 and t.z < z(0.34) + max(0.0, up - 0.45) * z(0.11):
            return "gone", 0
        return "fin", 0.62 if t.frow % 2 else 0.48
    a.box("fan", "tail", (-thin, thin, c - tail / 2, c + tail / 2, z(0.33), z(0.53)), fan)

    def ray(front_, rear, top, base):
        def paint(t):
            # It leans back: high in front, low behind.
            k = (t.z - front_) / (rear - front_)
            up = (t.y - base) / (top - base)
            return ("gone", 0) if up > 1.02 - 0.55 * k or up > 0.2 + 3.2 * k else ("fin", 0.6 if t.ffront % 2 else 0.46)
        return paint
    if dorsal:
        b = (z(-0.1), z(0.09), c + 0.5 * high + dorsal, c + 0.4 * high)
        a.box("crest", "body", (-thin, thin, b[3], b[2], b[0], b[1]), ray(*b))
    under = max(0.34 * high, 0.7)

    def keel(t):
        k, down = (t.z - z(0.11)) / z(0.11), (c - 0.32 * high - t.y) / under
        return ("gone", 0) if down > 1.0 - 0.6 * k else ("fin", 0.55 if t.ffront % 2 else 0.44)
    a.box("keel", "rear", (-thin, thin, c - 0.32 * high - under, c - 0.32 * high + 0.1, z(0.11), z(0.22)), keel)
    paddle = max(0.42 * high, 1.0)
    a.pair("paddle", "fin_r", (0.42 * wide, 0.42 * wide + 0.56, c - 0.18 * high - paddle, c - 0.14 * high, z(-0.2), z(-0.2) + max(0.09 * long, 1.0)),
           lambda t: ("fin", 0.6 if t.ffront % 2 else 0.48), tilt=(-24, 0, 38), about=(0.42 * wide, c - 0.18 * high, z(-0.2)))
    a.gait = dict(fish=True, walk=20, run=26, bob=0, swims=dict(beat=0.55 + 0.03 * long, wide=1.0))
    return a


SCALES = mixed(("fan", "crest", "keel", "paddle"), flat, scales.fish)


def salmon():
    def coat(t, up):
        if t.face != "down" and up > 0.55 and blobs(t, 5, 1.7, 11):
            return "spot", 0.5
        return ("back", 0.55) if t.face == "up" or up > 0.8 - 0.1 * chance(across(t)[0] // 2, 3) else ("belly", 0.62) if up < 0.3 else ("coat", 0.62)

    def head(t, up):
        return ("head", 0.55) if t.face == "up" or up > 0.42 else ("belly", 0.6)
    return fish("salmon", {"back": "#41586a", "coat": "#b4bfc6", "belly": "#efece4", "head": "#4f6473", "spot": "#2a3038", "fin": "#66747c"}, (17, 4.6, 3.4), coat, (2.0, 5.6, 0.7), head, hook=0.8)


def trout():
    def coat(t, up):
        if 0.42 < up < 0.58 and t.face not in ("up", "down") and not t.box.name.startswith("nose"):
            return "band", 0.6
        if t.face not in ("down", "north") and t.box.name != "nose" and up > 0.32 and blobs(t, 4, 1.5, 21):
            return ("red" if t.face != "up" and chance(across(t)[0] // 4, across(t)[1] // 4, 5) > 0.55 else "spot"), 0.55
        return ("back", 0.56) if t.face == "up" or up > 0.72 else ("belly", 0.62) if up < 0.3 else ("coat", 0.6)
    return fish("trout", {"back": "#5f6a38", "coat": "#a89a5c", "band": "#b0a266", "belly": "#efdcae", "red": "#c8452f", "spot": "#33301f", "fin": "#94733c"}, (12, 3.6, 2.6), coat, (1.8, 4.2, 0.35))


def sardine():
    def coat(t, up):
        if side(t) and t.z > -0.8 and 0.5 < up < 0.72 and t.ffront % 3 == 1:
            return "spot", 0.5
        return ("back", 0.6) if t.face == "up" or up > 0.66 else ("belly", 0.7) if up < 0.25 else ("coat", 0.68)
    return fish("sardine", {"back": "#2c5f78", "coat": "#c3d0d6", "belly": "#f1f0ea", "spot": "#29404d", "fin": "#8ea2aa"}, (7.4, 2.1, 1.6), coat, (1.0, 2.6, 0.5))


def cave_fish():
    def coat(t, up):
        # No eye: a pale fold where it was.
        if t.box.name == "face" and side(t) and t.ffront in (1, 2) and t.frow == 1:
            return "fold", 0.62
        return ("back", 0.62) if t.face == "up" or up > 0.8 else ("coat", 0.64) if up > 0.35 else ("belly", 0.66)
    return fish("cave_fish", {"back": "#dba99c", "coat": "#ecc9bd", "belly": "#f6e3d8", "fold": "#c98d80", "fin": "#f0bdb0"}, (8, 2.8, 2.0), coat, (1.6, 3.2, 0.5), sees=False)


# ------------------------------------------------------------------ jellyfish
def jellyfish():
    a = Beast("jellyfish", {"coat": "#d99ac4", "rim": "#a85c94", "pale": "#f3d3e4", "arm": "#eab6d4"}, flat)
    a.bone("body", "root", (0, 12, 0))

    def cap(t):
        # Four pale horseshoes under the skin of its top.
        if t.face == "up":
            x, z = abs(t.x), abs(t.z)
            ring = abs(math.hypot(x - 1.5, z - 1.5) - 0.95) < 0.42
            return ("pale", 0.75) if ring else ("coat", 0.62)
        return ("rim" if t.face == "down" else "coat"), 0.62 if (t.fcol // 2) % 3 else 0.7
    a.box("cap", "body", (-3.6, 3.6, 11.4, 14, -3.6, 3.6), cap)
    a.box("crown", "body", (-2.6, 2.6, 13.8, 15, -2.6, 2.6), cap)
    # The skirt of its bell: four flaps that open and shut.
    for k, (sx, sz) in enumerate(((0, -1), (1, 0), (0, 1), (-1, 0))):
        a.bone(f"flap{k}", "body", (3.5 * sx, 12, 3.5 * sz))
        b = (-3.9, 3.9, 8.4, 12, 3.3 * sz - 0.35, 3.3 * sz + 0.35) if sz else (3.3 * sx - 0.35, 3.3 * sx + 0.35, 8.2, 11.8, -3.87, 3.87)

        def flap(t, k=k):
            if t.y < 9 and t.fcol % 4 == 3:
                return "gone", 0
            return ("rim", 0.6) if t.y < 9.5 else ("coat", 0.6 if t.fcol % 4 else 0.72)
        a.box(f"skirt{k}", f"flap{k}", b, flap)
    # Ruffled arms from its mouth, in two lengths each.
    for k, (x, z, long) in enumerate(((1.1, 1.0, 5.0), (-1.1, 0.8, 4.2), (0.9, -1.1, 4.4), (-0.8, -1.0, 5.2))):
        a.bone(f"arm{k}", "body", (x, 11.5, z)), a.bone(f"arm_end{k}", f"arm{k}", (x, 11.5 - long, z))
        ruffle = lambda t: ("gone", 0) if t.fcol % 2 == 0 and t.frow % 3 == 0 and t.face not in ("up", "down") else ("pale" if t.frow % 3 == 1 else "arm", 0.68)
        a.box(f"ruffle{k}", f"arm{k}", (x - 0.6, x + 0.6, 11.4 - long, 11.6, z - 0.6, z + 0.6), ruffle)
        a.box(f"frill{k}", f"arm_end{k}", (x - 0.45, x + 0.45, 11.6 - 1.75 * long, 11.6 - long, z - 0.45, z + 0.45), ruffle)
    # Threads from its rim.
    for k in range(8):
        turn = (k + 0.5) * math.pi / 4
        x, z, long = 3.0 * math.sin(turn), 3.0 * math.cos(turn), 4.6 + 1.6 * chance(k, 9)
        a.bone(f"line{k}", "body", (x, 11, z)), a.bone(f"line_end{k}", f"line{k}", (x, 11 - long, z))
        a.box(f"thread{k}", f"line{k}", (x - 0.28, x + 0.28, 10.9 - long, 11.6, z - 0.28, z + 0.28), lambda t: ("rim", 0.66), grow=-0.05)
        a.box(f"thread_end{k}", f"line_end{k}", (x - 0.28, x + 0.28, 11 - 2 * long, 11.3 - long, z - 0.28, z + 0.28), lambda t: ("arm", 0.6), grow=-0.15)
    a.gait = dict(jelly=True, walk=20, run=26, bob=0)
    return a


# ------------------------------------------------------------------ on both sides of the bank
def duck():
    a = Beast("duck", {**INK, "cap": "#1f6b4a", "ring": "#f0ece2", "chest": "#7a4530", "coat": "#c3bfb6", "deep": "#5a4a40", "back": "#8a7d70", "beak": "#e0b53a", "leg": "#e08a34",
                       "blue": "#3f63b8", "tail": "#2a2a2e", "rump": "#efeadf"}, feathers)
    a.bone("body", "root", (0, 4.6, 0)), a.bone("neck", "body", (0, 6.6, -3.4)), a.bone("head", "neck", (0, 9.6, -4.4)), a.bone("tail", "body", (0, 6, 5))

    def coat(t):
        if t.face == "north" or side(t) and t.z < -2.6 + ragged(t, 1):
            return "chest", 0.58
        if t.z > 3.6 - ragged(t, 0.8):
            return "rump" if t.face != "up" else "tail", 0.6
        return ("back" if t.face == "up" else "coat"), 0.6
    a.box("trunk", "body", (-3, 3, 2.6, 7.6, -4.6, 5), coat, tilt=(4, 0, 0))
    a.box("keel", "body", (-2.2, 2.2, 1.9, 4.6, -3.8, 4), coat, tilt=(4, 0, 0))
    a.box("throat", "neck", (-1.4, 1.4, 6, 10.6, -5.6, -2.9), lambda t: ("ring", 0.68) if 7.2 < t.y < 8 else ("chest" if t.y < 7.2 else "cap", 0.6), tilt=(-8, 0, 0))

    def head(t):
        if side(t) and (found := bead(t, 1, 1)):
            return found
        return "cap", 0.68 if t.face == "up" else 0.58
    a.box("face", "head", (-1.7, 1.7, 9.4, 12.6, -7.2, -3.4), head)

    def beak(t):
        return "beak", 0.72 if t.face == "up" else 0.42 if t.frow == t.fh - 1 else 0.58
    a.box("beak", "head", (-1.2, 1.2, 9.6, 10.8, -9.8, -7), beak)
    a.box("bridge", "head", (-0.8, 0.8, 10.3, 11.5, -8.4, -7.1), beak, tilt=(14, 0, 0), about=(0, 10.8, -7.1))
    a.box("fan", "tail", (-1.7, 1.7, 5.6, 6.6, 4.2, 7.6), lambda t: ("rump" if t.fcol in (0, t.fw - 1) else "tail", 0.58), tilt=(-16, 0, 0), about=(0, 6, 5))
    # The curl over its tail.
    a.box("curl", "tail", (-0.5, 0.5, 6.4, 8, 5, 6.2), lambda t: ("tail", 0.5), tilt=(24, 0, 0), about=(0, 6.6, 5.4))

    def wing(t):
        base = plumed(a, "back", "back", "deep", "coat")(t)
        # A blue bar at the rear of its arm.
        x, y, z = a.wing["at"]
        if t.box.name.startswith("arm") and 0.3 < (t.z - z) / a.wing["arm"][0] < 0.85 and t.y - y > 0.65 * a.wing["arm"][1] - 1.3 and t.face not in ("up", "down", "north", "south"):
            return "blue", 0.6
        return base
    wings(a, (3, 7, -3), (6, 4), (5, 3.4), wing, lean=6, shown=0.3, fingers=(1.4, 1.6, 1.0))
    a.leg("leg", 1.5, 0.8, 2.6, 1.3, talons("leg", "leg"), w=1, d=1)
    for side_, s in (("r", 1), ("l", -1)):
        a.bone(f"foot_{side_}", f"leg_low_{side_}", (s * 1.5, 0.5, 0.6))
    a.pair("web", "foot_r", (0.4, 2.6, 0, 1, -1.9, 0.8), lambda t: ("leg", 0.62 if t.fcol % 2 else 0.5), about=(1.5, 0, 0.6), grow=-0.2)
    a.gait = dict(walk=26, run=36, bob=0.4, biped=True, dips=-60, bows=-110, floats=1.6,
                  flight=dict(level=6, up=44, down=34, beat=0.34, lift=0.6, bob=0.4, trails=True, neck=26, drawn=(0, -0.6, -1.2), held=8, crouch=1.2))
    return a


def frog():
    a = Beast("frog", {**INK, "coat": "#6f9a3a", "deep": "#44632a", "belly": "#e2dfae", "iris": "#e8b83a", "mouth": "#3f5526"}, skin)
    a.bone("body", "root", (0, 2.6, 0.6)), a.bone("head", "body", (0, 3.6, -1.6)), a.bone("sac", "head", (0, 2.6, -3.4))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 2.2 + ragged(t, 0.8):
            return "belly", 0.6
        # Two ridges down its back, and dark spots.
        if t.face == "up" and 1.3 < abs(t.x) < 1.9:
            return "belly", 0.42
        return ("deep", 0.55) if blobs(t, 5, 2.6, 61) else ("coat", 0.62)
    a.box("trunk", "body", (-2.4, 2.4, 1.2, 4.4, -2.6, 3.4), coat, tilt=(15, 0, 0), about=(0, 2.4, 2.4))

    def head(t):
        if t.face == "north" and t.frow == 3 or side(t) and t.frow == 3 and t.ffront < 5:
            return "mouth", 0.4
        return coat(t) if t.face != "north" or t.frow < 3 else ("belly", 0.6)
    a.box("face", "head", (-2.3, 2.3, 2.4, 5, -5.2, -1.4), head)

    def ball(t):
        if side(t) and 1 <= t.ffront <= 2 and t.frow == 1 or t.face == "north" and t.frow == 1:
            return "eye", 0.25
        return ("glint", 0.9) if t.frow == 0 and t.ffront == 1 and side(t) else ("iris", 0.62) if t.face != "up" else ("coat", 0.62)
    a.pair("ball", "head", (1.2, 2.7, 4.6, 6.1, -4, -2.4), ball)
    a.box("pouch", "sac", (-1.2, 1.2, 1.7, 2.9, -5, -3), lambda t: ("belly", 0.68))
    p = lambda t: (("deep" if blobs(t, 4, 2.2, 62) else "coat") if t.y > 0.8 else "belly", 0.56)
    a.leg("front", 2.2, -2.2, 2.6, 1.3, p, w=1, d=1)
    a.leg("hind", 2.6, 2.4, 2.2, 1.0, p, w=1, d=1, back=True)
    # Its thigh along its flank, and its long foot.
    for side_, s in (("r", 1), ("l", -1)):
        a.bone(f"thigh_{side_}", f"hind_{side_}", (s * 2.6, 2.2, 2.4))
    a.pair("ham", "thigh_r", (2.1, 3.7, 1.1, 3.1, -0.6, 3.6), coat, tilt=(-12, 0, 0), about=(2.6, 2.2, 2.4))
    for side_, s in (("r", 1), ("l", -1)):
        a.bone(f"foot_{side_}", f"hind_low_{side_}", (s * 2.6, 0.4, 2.6)), a.bone(f"palm_{side_}", f"front_low_{side_}", (s * 2.2, 0.4, -2.2))
    a.pair("toes", "foot_r", (1.8, 4.2, 0, 1, -0.4, 3), lambda t: ("belly" if t.fcol % 2 else "coat", 0.56), tilt=(0, 22, 0), about=(2.6, 0, 2.6), grow=-0.18)
    a.pair("fingers", "palm_r", (1.4, 3.4, 0, 1, -3.8, -1.8), lambda t: ("belly" if t.fcol % 2 else "coat", 0.56), tilt=(0, -14, 0), about=(2.2, 0, -2.2), grow=-0.18)
    a.gait = dict(walk=26, run=44, bob=1.4, hops=True, dips=-34, frog=True)
    return a


def beaver():
    a = Beast("beaver", {**INK, "coat": "#8a5a38", "deep": "#5a3b28", "pale": "#b98a5e", "tail": "#4a4240", "tooth": "#e88a2c", "paw": "#3c302c"}, hair(0.10, 3))
    a.bone("body", "root", (0, 5.6, 0)), a.bone("head", "body", (0, 7.6, -5.4)), a.bone("tail", "body", (0, 3.8, 7.2))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 3.6 + ragged(t, 1.4):
            return "pale", 0.5
        return ("deep" if t.face == "up" or t.y > 9.4 - ragged(t, 1.6) else "coat"), 0.6
    a.box("chest", "body", (-3.8, 3.8, 2, 9.8, -5.6, 1), coat)
    a.box("rump", "body", (-4.8, 4.8, 1.8, 11, 1, 7.8), coat, tilt=(-3, 0, 0))

    def head(t):
        if side(t):
            if found := eye(t, 1, 1, "deep"):
                return found
            return ("pale" if t.row > 3 else "coat"), 0.6
        return ("deep" if t.face == "up" else "pale" if t.face == "down" else "coat"), 0.6
    a.box("face", "head", (-3, 3, 5.4, 10.8, -10, -5.2), head)

    def muzzle(t):
        if t.face == "north" and t.frow < 2 and 1 < t.fcol < t.fw - 2:
            return "nose", 0.5
        return ("pale", 0.6) if t.row else ("coat", 0.6)
    a.box("muzzle", "head", (-2, 2, 5.6, 8.6, -12, -9.8), muzzle)
    a.box("teeth", "head", (-0.8, 0.8, 4.3, 5.9, -11.7, -11), lambda t: ("tooth", 0.45 if t.fcol == t.fw // 2 and t.face == "north" else 0.68))
    a.pair("ear", "head", (2.3, 3.8, 9.7, 11.2, -6.8, -5.7), plain("deep", 0.55), tilt=(0, 0, -14), about=(3, 10, -6.2))

    def paddle(t):
        # Scales in rows, a ridge down its middle.
        a_, b_, _ = across(t)
        if t.face in ("up", "down"):
            x = abs(t.x)
            if x > 2.4 and (t.z > 15.4 or t.z < 9.4):
                return "gone", 0
            return "tail", 0.66 if x < 0.5 else 0.44 + 0.2 * ((a_ + b_) % 2)
        return ("gone", 0) if t.face == "south" and abs(t.x) > 2.4 or side(t) and (t.z > 15.4 or t.z < 9.4) else ("tail", 0.4)
    a.box("paddle", "tail", (-3.1, 3.1, 2.6, 3.6, 8.6, 17), paddle, tilt=(-6, 0, 0), about=(0, 3.4, 8))
    a.box("stem", "tail", (-1.6, 1.6, 2.4, 5, 7.2, 10), lambda t: ("deep", 0.5), tilt=(-10, 0, 0), about=(0, 4, 7.4))
    p = paws("coat", "paw", 0.5)
    a.leg("front", 2.4, -3.8, 3.2, 1.6, p, w=2, d=2), a.leg("hind", 3.2, 4.6, 3.2, 1.6, p, w=2, d=3, back=True)
    for side_, s in (("r", 1), ("l", -1)):
        a.bone(f"foot_{side_}", f"hind_low_{side_}", (s * 3.2, 0.4, 4))
    a.pair("web", "foot_r", (1.9, 4.5, 0, 1, 1, 4.4), lambda t: ("paw", 0.6 if t.fcol % 2 else 0.44), grow=-0.15)
    a.gait = dict(walk=28, run=40, bob=0.4, rears=64, swims=dict(beat=1.1, paddle=26, floats=5.2))
    return a


def otter():
    a = Beast("otter", {**INK, "coat": "#7a5a42", "deep": "#50392b", "pale": "#d9c3a2", "paw": "#4a372c"}, hair(0.08, 2))
    a.bone("body", "root", (0, 4.6, 0)), a.bone("neck", "body", (0, 5.6, -5.4)), a.bone("head", "neck", (0, 7.2, -8)), a.bone("rear", "body", (0, 4.8, 1.6)), a.bone("tail", "rear", (0, 4.6, 7.2)), a.bone("tail_end", "tail", (0, 3.6, 12))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 3 + ragged(t, 1):
            return "pale", 0.52
        return ("deep" if t.face == "up" else "coat"), 0.6
    a.box("chest", "body", (-2.5, 2.5, 2, 7, -6, 1.8), coat)
    a.box("rump", "rear", (-2.9, 2.9, 1.9, 7.5, 1.4, 7.8), coat)
    a.box("scruff", "neck", (-2, 2, 3.8, 8, -8.4, -5), lambda t: ("pale", 0.56) if t.face in ("down", "north") or side(t) and t.y < 5.4 else ("coat", 0.6), tilt=(-16, 0, 0))

    def head(t):
        if side(t):
            if (t.ffront, t.frow) in ((1, 2), (2, 2), (1, 3), (2, 3)):
                return ("glint", 0.9) if (t.ffront, t.frow) == (1, 2) else ("eye", 0.25)
            return ("pale" if t.y < 7.4 else "coat"), 0.6
        return ("deep" if t.face == "up" else "pale" if t.face == "down" or t.y < 7 else "coat"), 0.6
    a.box("face", "head", (-2.4, 2.4, 5.8, 9.6, -11.4, -7.4), head)

    def muzzle(t):
        if t.face == "north" and t.frow < 2 and 1 < t.fcol < t.fw - 2 or t.face == "up" and t.frow > t.fh - 2 and abs(t.x) < 0.8:
            return "nose", 0.5
        # Where its whiskers are.
        return ("deep", 0.5) if side(t) and t.frow == 2 and t.fcol % 2 else ("pale", 0.66)
    a.box("muzzle", "head", (-1.8, 1.8, 6, 8, -13, -11.2), muzzle)
    a.pair("ear", "head", (1.8, 2.9, 8.6, 9.7, -8.8, -7.8), plain("deep", 0.5))
    a.box("root_", "tail", (-1.5, 1.5, 3, 5.8, 7.4, 12.4), coat, tilt=(12, 0, 0), about=(0, 4.6, 7.2))
    a.box("tip", "tail_end", (-0.9, 0.9, 2.4, 4.3, 11.8, 17), lambda t: ("deep", 0.55), tilt=(8, 0, 0), about=(0, 3.6, 12))
    p = paws("coat", "paw", 0.5)
    a.leg("front", 1.9, -4, 2.8, 1.4, p, w=2, d=2)
    # Its hind legs go with its rear.
    a.leg("hind", 2.2, 5.6, 2.8, 1.4, p, w=2, d=2, back=True, parent="rear")
    a.gait = dict(walk=34, run=48, bob=0.5, rears=58, swims=dict(beat=0.9, rolls=True, floats=2.0))
    return a


def sea_turtle():
    a = Beast("sea_turtle", {**INK, "shell": "#7a5a34", "seam": "#c39a58", "coat": "#8d9670", "deep": "#56624a", "belly": "#efe2b4", "beak": "#c9b98a"}, shell_grain)
    a.bone("body", "root", (0, 3.4, 0)), a.bone("head", "body", (0, 3.6, -7.4)), a.bone("tail", "body", (0, 2.6, 7.6))

    def plates(t):
        if t.face == "down":
            return "belly", 0.56
        # Six-sided plates down its middle and one row on each side, streaks from the centre of each.
        found = []
        for lane in (-1, 0, 1):
            for k in range(-3, 4):
                x, z = t.x - 3.7 * lane, t.z - 4.2 * k - (2.1 if lane else 0)
                found.append((max(abs(x) * 0.95 + abs(z) * 0.42, abs(z)), lane, k, math.atan2(z, x)))
        found.sort()
        (near, lane, k, turn), after = found[0], found[1][0]
        if after - near < 0.42:
            return "seam", 0.56
        return "shell", 0.46 + 0.14 * chance(lane, k, 7) + 0.10 * (math.sin(6 * turn) > 0.3) + (0.1 if near < 0.6 else 0)

    def edge(t):
        if t.face == "down":
            return "belly", 0.56
        corner = abs(t.x) > 4.6 and (t.z < -5 or t.z > 4.4)
        if corner:
            return "gone", 0
        return ("seam" if (t.fcol // 2) % 3 == 0 else "shell"), 0.58
    a.box("rim", "body", (-5.6, 5.6, 2.2, 3.9, -6.6, 6.6), edge)
    a.box("dome", "body", (-4.6, 4.6, 3.6, 5.8, -5.6, 5.8), plates)
    a.box("crown", "body", (-3, 3, 5.6, 6.9, -4, 4), plates)
    a.box("belly", "body", (-4, 4, 1.2, 2.5, -5.4, 5.4), lambda t: ("belly", 0.6 if t.fcol % 4 else 0.45))

    def spotted(t):
        if t.face == "down":
            return "belly", 0.6
        # Dark scales, two texels wide, on a lighter skin.
        a_, b_, _ = across(t)
        a_ += b_ // 3 % 2
        return ("deep", 0.52 + 0.12 * chance(a_ // 3, b_ // 3, 8)) if a_ % 3 and b_ % 3 else ("coat", 0.58)

    def head(t):
        if side(t):
            if found := bead(t, 2, 1):
                return found
        if t.face == "north" and t.frow > 1 or side(t) and t.ffront < 2 and t.frow > 2:
            return "beak", 0.6
        return spotted(t)
    a.box("nape", "head", (-1.4, 1.4, 2.6, 4.8, -8, -5.6), spotted)
    a.box("face", "head", (-1.9, 1.9, 2.4, 5.4, -11.4, -7.6), head)
    for s, sign in (("r", 1), ("l", -1)):
        a.bone(f"oar_{s}", "body", (sign * 4.6, 2.9, -4.6)), a.bone(f"oar_end_{s}", f"oar_{s}", (sign * 8.4, 2.7, -4.2)), a.bone(f"rudder_{s}", "body", (sign * 4, 2.5, 5.4))

    def oar(t):
        # Its rear edge is cut to a point.
        return ("gone", 0) if t.box.name.startswith("blade") and t.z > -2.4 - 0.45 * (abs(t.x) - 8.2) else spotted(t)
    a.pair("arm", "oar_r", (4.2, 8.6, 2.2, 3.4, -6.4, -2.4), oar, tilt=(0, -8, -3), about=(4.6, 2.8, -4.6))
    a.pair("blade", "oar_end_r", (8.2, 13, 2.15, 3.1, -6.1, -2), oar, tilt=(0, -34, -3), about=(8.4, 2.7, -4.2))
    a.pair("fin", "rudder_r", (3.4, 5.8, 1.9, 2.9, 4.8, 9), spotted, tilt=(0, 28, 0), about=(4, 2.5, 5.4))
    a.box("stub", "tail", (-0.6, 0.6, 2, 3, 6, 8.4), lambda t: ("coat", 0.55))
    a.gait = dict(turtle=True, walk=26, run=34, bob=0.3, swims=dict(beat=1.8))
    return a


def seal():
    a = Beast("seal", {**INK, "coat": "#8a8f98", "deep": "#565c66", "pale": "#c9cbcc"}, hair(0.04, 2))
    a.bone("body", "root", (0, 4.2, 0)), a.bone("neck", "body", (0, 5, -5.6)), a.bone("head", "neck", (0, 7, -8.4)), a.bone("rear", "body", (0, 3.6, 3)), a.bone("tail", "rear", (0, 2.6, 9.6))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 2.6 + ragged(t, 1.2):
            return "pale", 0.6
        return ("deep", 0.58) if blobs(t, 7, 3.4, 71) else ("coat", 0.64)
    a.box("trunk", "body", (-4.2, 4.2, 0.5, 8, -6, 3.4), coat)
    a.box("round_", "body", (-4.9, 4.9, 1.3, 6.6, -4.8, 2.8), coat)
    a.box("hips", "rear", (-3.3, 3.3, 0.55, 6.2, 3, 7.6), coat)
    a.box("stalk", "rear", (-2, 2, 0.8, 4.3, 7.2, 10.4), coat)
    a.box("scruff", "neck", (-3, 3, 2.6, 8.6, -9, -5), coat, tilt=(-14, 0, 0))

    def head(t):
        if side(t):
            c, r = t.ffront - 1, t.frow - 2
            if 0 <= c < 2 and 0 <= r < 3:
                return "eye", 0.25
        if t.face == "north" and 2 <= t.frow < 5 and min(t.fcol, t.fw - 1 - t.fcol) < 2:
            return ("glint", 0.95) if t.frow == 2 and min(t.fcol, t.fw - 1 - t.fcol) == 1 else ("eye", 0.25)
        return ("pale" if t.y < 6.4 else "coat"), 0.64
    a.box("face", "head", (-2.7, 2.7, 5.4, 10, -12, -7.6), head)

    def muzzle(t):
        if t.face == "north" and t.frow < 2 and 2 < t.fcol < t.fw - 3 or t.face == "up" and t.z < -13.2 and abs(t.x) < 0.7:
            return "nose", 0.5
        if t.face == "north" and t.fcol in (t.fw // 2 - 1, t.fw // 2) and t.frow == 2 or t.face == "north" and t.frow == 3 and 1 < t.fcol < t.fw - 2:
            return "deep", 0.5
        return ("deep", 0.55) if t.frow == 2 and t.fcol % 2 == 0 and t.face != "up" else ("pale", 0.68)
    a.box("muzzle", "head", (-1.9, 1.9, 5.6, 8, -13.8, -11.8), muzzle)
    for s, sign in (("r", 1), ("l", -1)):
        a.bone(f"oar_{s}", "body", (sign * 4, 2.4, -3)), a.bone(f"rudder_{s}", "tail", (sign * 0.8, 2.2, 9.8))
    fin = lambda t: ("deep", 0.62 if (t.fcol if t.face in ("up", "down") else t.frow) % 2 else 0.5)
    a.pair("flipper", "oar_r", (3.8, 8.4, 0.6, 1.6, -4.6, -1.4), fin, tilt=(0, -30, -8), about=(4, 1.9, -3))
    a.pair("hind_fin", "rudder_r", (0.1, 2.5, 1.7, 2.7, 9.6, 14), fin, tilt=(0, 14, 0), about=(0.8, 2.2, 9.8))
    a.gait = dict(seal=True, walk=16, run=20, bob=0.8, swims=dict(beat=1.0))
    return a


# ------------------------------------------------------------------ how they go
def pulse(a, sharp=2.0):
    """0 to 1 and back in a turn, quick to rise."""
    return max(0.0, math.sin(a)) ** (1 / sharp)


def sooner(u, by=0.35, at=0.0):
    """A turn that goes faster around `at` and slower across from it: a stroke, then what it gives."""
    return u + by * (math.sin(u - at) + math.sin(at))


# How a fish goes on: how many strokes before it does it again, how much is left of them as it glides, and how wide they are.
STROKES = {"trout": (4, 0.14, 1.0)}
# The same of those on trial (`beast.tried`): a salmon hardly rests, a sardine quivers, one that has no eyes feels its way.
TRIED = {"salmon": (4, 0.34, 1.12), "sardine": (6, 0.25, 0.8), "cave_fish": (3, 0.45, 1.2)}


def fish_ways(a, wave):
    beat = a.gait["swims"]["beat"]

    def bends(length, front, rear, tail, roll=0.0, turns=1, lift=0.0, steps=16):
        t = {"body": {"rotation": wave(length, lambda u: (0, front * math.sin(turns * u), roll), steps), "position": wave(length, lambda u: (0, lift + (0.12 * math.sin(u) if not roll else 0.9 * abs(math.sin(turns * u))), 0), steps)},
             "rear": {"rotation": wave(length, lambda u: (0, rear * math.sin(turns * u - 1.0), 0), steps)}, "tail": {"rotation": wave(length, lambda u: (0, tail * math.sin(turns * u - 2.0), 0), steps)}}
        for s, sign in (("r", 1), ("l", -1)):
            t[f"fin_{s}"] = {"rotation": wave(length, lambda u, k=sign: (0, 0, k * (8 + 12 * math.sin(2 * u + (k < 0)))), steps)}
        return t
    # On its side on the ground: what is left of it is to beat its tail.
    down = -0.12 * max(b.b[3] for b in a.boxes)
    flop = lambda length, k: bends(length, 12 * k, 20 * k, 26 * k, roll=84, turns=2, lift=down, steps=24)
    clips = [("idle", 4.0, bends(4.0, 2, 6, 10, turns=2, steps=32)), ("walk", 0.9, flop(0.9, 1.0)), ("run", 0.7, flop(0.7, 1.2)),
             ("swim", beat, bends(beat, -6, 13, 24)), ("tread", 2.0, bends(2.0, 2.5, 7, 12, steps=20))]
    if how := {**STROKES, **(TRIED if getattr(a, "tried", False) else {})}.get(a.name):
        # A few strokes, then it goes on by what they gave it, straight, its fins held out.
        n, left, wide = how
        long, strokes, steps = n * beat, lambda u: left + (1.2 - left) * (0.5 - 0.5 * math.cos(u - 0.2)) ** 1.5, 16 * n
        way = lambda most, late, u: most * wide * strokes(u - late / n) * math.sin(n * u - late)
        spurts = {"body": {"rotation": wave(long, lambda u: (0, way(-6, 0.0, u), 1.5 * math.sin(u)), steps), "position": wave(long, lambda u: (0, 0.14 * math.sin(u), 0), steps)},
                  "rear": {"rotation": wave(long, lambda u: (0, way(13, 1.0, u), 0), steps)}, "tail": {"rotation": wave(long, lambda u: (0, way(25, 2.1, u), 0), steps)}}
        for s, sign in (("r", 1), ("l", -1)):
            spurts[f"fin_{s}"] = {"rotation": wave(long, lambda u, k=sign: (0, -k * 14 * (strokes(u) - left), k * (20 - 18 * strokes(u) + 4 * math.sin(n * u + (k < 0)))), steps)}
        clips[3] = ("swim", long, spurts)
    eats = bends(1.2, 3, 8, 14)
    eats["body"]["rotation"] = wave(1.2, lambda u: (-18 + 10 * math.sin(u), 3 * math.sin(u), 0))
    acts = [("graze", 1.2, True, eats), ("lie", 4.0, True, flop(4.0, 0.25)), ("sleep", 4.0, True, bends(4.0, 0.8, 4, 9))]
    return clips, acts


def jelly_ways(a, wave):
    if getattr(a, "tried", False):
        plain = wave
        # Its bell shuts in a third of the time and throws it up; then it opens, and sinks a little: all that hangs from it comes after.
        wave = lambda length, fn, steps=24: plain(length, lambda u: fn(sooner(u, 0.55, 0.9)), steps)

    def pulses(length, wide, rises):
        t = {"body": {"position": wave(length, lambda u: (0, rises * math.sin(u - 1.2), 0))}}
        for k, (sx, sz) in enumerate(((0, -1), (1, 0), (0, 1), (-1, 0))):
            # Shut quickly, open slowly.
            turn = lambda u: 24 - wide * pulse(u + 0.6, 1.4)
            t[f"flap{k}"] = {"rotation": wave(length, lambda u, x=sx, z=sz: (-z * turn(u), 0, x * turn(u)))}
        for k in range(4):
            t[f"arm{k}"] = {"rotation": wave(length, lambda u, k=k: (5 * math.sin(u - 1 + k), 0, 5 * math.cos(u - 1 + 2 * k)))}
            t[f"arm_end{k}"] = {"rotation": wave(length, lambda u, k=k: (10 * math.sin(u - 2.2 + k), 0, 8 * math.cos(u - 2.2 + 2 * k)))}
        for k in range(8):
            out = (k + 0.5) * math.pi / 4
            t[f"line{k}"] = {"rotation": wave(length, lambda u, o=out: ((-6 - 7 * math.sin(u - 1.2)) * math.cos(o), 0, (6 + 7 * math.sin(u - 1.2)) * math.sin(o)))}
            t[f"line_end{k}"] = {"rotation": wave(length, lambda u, k=k: (12 * math.sin(u - 2.6 + 0.4 * k), 0, 9 * math.cos(u - 2.6 + 0.7 * k)))}
        return t
    clips = [("idle", 3.0, pulses(3.0, 22, 0.4)), ("walk", 2.0, pulses(2.0, 34, 0.7)), ("run", 1.4, pulses(1.4, 40, 0.8)), ("swim", 1.6, pulses(1.6, 40, 1.0)), ("tread", 2.6, pulses(2.6, 28, 0.6))]
    return clips, [("graze", 2.6, True, pulses(2.6, 28, 0.6)), ("lie", 4.0, True, pulses(4.0, 8, 0.1)), ("sleep", 4.0, True, pulses(4.0, 14, 0.3))]


def turtle_ways(a, wave):
    plain = wave
    def rows(length, sweep, lift, beats, nod, bob, both):
        """`both`: its two oars together, as in the water; else one after the other."""
        wave = plain
        if getattr(a, "tried", False):
            # Down with all its strength, then slowly up again, going on by it; over the sand, a heave and a rest.
            wave = lambda length, fn, steps=24: plain(length, lambda u: fn(sooner(u, 0.45, math.pi if both else 0.0)), steps)
        t = {"body": {"position": wave(length, lambda u: (0, bob * math.sin(u - 0.8), 0)), "rotation": wave(length, lambda u: (0, 0 if both else 3 * math.sin(u), 0))}, "head": {"rotation": wave(length, lambda u: (nod * math.sin(u), 0, 0))}}
        for s, sign in (("r", 1), ("l", -1)):
            late = 0 if both or s == "r" else math.pi
            t[f"oar_{s}"] = {"rotation": wave(length, lambda u, k=sign, l=late: (0, k * sweep * math.cos(u + l), k * (lift + beats * math.sin(u + l))))}
            t[f"oar_end_{s}"] = {"rotation": wave(length, lambda u, k=sign, l=late: (0, 0, k * 0.8 * beats * math.sin(u + l - 0.9)))}
            t[f"rudder_{s}"] = {"rotation": wave(length, lambda u, k=sign, l=late: (0, k * 9 * math.sin(u + l), k * 6 * math.sin(u + l)))}
        return t
    clips = [("idle", 4.0, rows(4.0, 1.5, 0, 1.0, 3, 0.06, True)), ("walk", 1.6, rows(1.6, 24, 6, 9, 3, 0.25, False)), ("run", 1.1, rows(1.1, 30, 7, 11, 4, 0.4, False)),
             ("swim", 1.8, rows(1.8, 12, 4, 34, 3, 0.7, True)), ("tread", 3.0, rows(3.0, 6, 0, 14, 4, 0.4, True))]
    eats = rows(2.4, 2, 0, 1.5, 0, 0.05, True)
    eats["head"] = {"rotation": wave(2.4, lambda u: (-20 + 8 * math.sin(2 * u), 6 * math.sin(u), 0))}
    # Its head drawn in, its oars along its shell.
    rests = {"body": {"position": wave(4.0, lambda u: (0, -1.1 + 0.08 * math.sin(u), 0))}, "head": {"rotation": still((-8, 0, 0)), "position": still((0, -0.2, 2.0))}}
    for s, sign in (("r", 1), ("l", -1)):
        rests[f"oar_{s}"] = {"rotation": still((0, -sign * 34, 0))}
        rests[f"rudder_{s}"] = {"rotation": still((0, -sign * 12, 0))}
    return clips, [("graze", 2.4, True, eats), ("lie", 4.0, True, rests), ("sleep", 4.0, True, rests)]


def seal_ways(a, wave):
    plain = wave

    def heaves(length, deep, bob):
        """Its chest forward and down, then its rear drawn after it."""
        wave = plain
        if getattr(a, "tried", False):
            # Thrown forward at once; it lets itself down, and gathers.
            wave = lambda length, fn, steps=24: plain(length, lambda u: fn(sooner(u, 0.45, 0.4)), steps)
        t = {"body": {"rotation": wave(length, lambda u: (deep * math.sin(u), 0, 0)), "position": wave(length, lambda u: (0, bob * (0.5 + 0.5 * math.sin(u)), 0))},
             "rear": {"rotation": wave(length, lambda u: (-1.7 * deep * math.sin(u - 0.9), 0, 0))}, "tail": {"rotation": wave(length, lambda u: (-deep * math.sin(u - 1.6), 0, 0))},
             "neck": {"rotation": wave(length, lambda u: (-0.7 * deep * math.sin(u) + 2, 0, 0))}}
        for s, sign in (("r", 1), ("l", -1)):
            t[f"oar_{s}"] = {"rotation": wave(length, lambda u, k=sign: (0, k * 20 * math.cos(u), k * 9 * math.sin(u)))}
        return t

    def swims(length, wide):
        # Its body a line, its neck level, its rear from side to side.
        if getattr(a, "tried", False) and wide > 10:
            # Three strokes, and a long way on them.
            deep, n = wide, 3
            push = lambda u: 0.22 + 0.95 * (0.5 - 0.5 * math.cos(u - 0.2)) ** 1.4
            way = lambda most, late, u: most * deep * push(u - late / n) * math.sin(n * u - late)
            line = lambda fn: plain(n * length, fn, 48)
            t = {"body": {"rotation": line(lambda u: (0, way(-0.25, 0.0, u), 5 * math.sin(u))), "position": line(lambda u: (0, 0.3 * math.sin(u), 0))}, "neck": {"rotation": line(lambda u: (-40, way(0.2, 0.0, u), 0))},
                 "head": {"rotation": still((32, 0, 0), n * length)}, "rear": {"rotation": line(lambda u: (0, way(0.8, 0.9, u), 0))}, "tail": {"rotation": line(lambda u: (0, way(1.3, 1.8, u), 0))}}
            for s, sign in (("r", 1), ("l", -1)):
                t[f"oar_{s}"] = {"rotation": line(lambda u, k=sign: (0, -k * (22 + 12 * push(u)), k * (-6 + 5 * math.sin(u))))}
                t[f"rudder_{s}"] = {"rotation": still((0, 0, sign * 58), n * length)}
            return t
        t = {"body": {"rotation": wave(length, lambda u: (0, -0.25 * wide * math.sin(u), 0)), "position": wave(length, lambda u: (0, 0.3 * math.sin(u), 0))}, "neck": {"rotation": wave(length, lambda u: (-40, 0.2 * wide * math.sin(u), 0))},
             "head": {"rotation": still((32, 0, 0), length)}, "rear": {"rotation": wave(length, lambda u: (0, 0.8 * wide * math.sin(u - 0.9), 0))}, "tail": {"rotation": wave(length, lambda u: (0, 1.3 * wide * math.sin(u - 1.8), 0))}}
        for s, sign in (("r", 1), ("l", -1)):
            t[f"oar_{s}"] = {"rotation": wave(length, lambda u, k=sign: (0, -k * 34, k * (-6 + 8 * math.sin(u))))}
            t[f"rudder_{s}"] = {"rotation": still((0, 0, sign * 58), length)}
        return t
    rest = {"body": {"position": wave(4.0, lambda u: (0, 0.08 * math.sin(u), 0))}, "neck": {"rotation": [(0, (0, 0, 0)), (1.0, (0, 0, 0)), (1.5, (4, 18, 0)), (2.5, (4, 18, 0)), (3.1, (0, 0, 0)), (4.0, (0, 0, 0))]},
            "tail": {"rotation": wave(4.0, lambda u: (6 * max(0.0, math.sin(2 * u)), 0, 0))}}
    clips = [("idle", 4.0, rest), ("walk", 1.0, heaves(1.0, 8, 0.7)), ("run", 0.7, heaves(0.7, 11, 1.1)), ("swim", 3.0 if getattr(a, "tried", False) else 1.0, swims(1.0, 16)), ("tread", 2.6, swims(2.6, 7))]
    # Like a banana: its head and its tail up.
    basks = {"body": {"position": wave(4.0, lambda u: (0, 0.06 * math.sin(u), 0))}, "neck": {"rotation": wave(4.0, lambda u: (10 + 2 * math.sin(u), 0, 0))}, "rear": {"rotation": still((-9, 0, 0))}, "tail": {"rotation": wave(4.0, lambda u: (-16 - 3 * math.sin(u), 0, 0))}}
    sleeps = {"body": {"position": wave(4.0, lambda u: (0, 0.1 * math.sin(u), 0))}, "neck": {"rotation": still((-26, 0, 0)), "position": still((0, -1.2, 0))}, "head": {"rotation": still((14, 12, 0))}}
    eats = {"neck": {"rotation": wave(1.6, lambda u: (-22 + 10 * math.sin(2 * u), 5 * math.sin(u), 0))}}
    return clips, [("graze", 1.6, True, eats), ("lie", 4.0, True, basks), ("sleep", 4.0, True, sleeps)]


WAYS = {"fish": fish_ways, "jelly": jelly_ways, "turtle": turtle_ways, "seal": seal_ways}


def own_ways(a, wave):
    """(clips, acts) of one without legs, or `None`."""
    return next((ways(a, wave) for kind, ways in WAYS.items() if a.gait.get(kind)), None)


def kicked(s):
    """How straight the legs of a frog are, 0 to 1, at `s` of its stroke."""
    ease = lambda v: min(max(v, 0.0), 1.0) ** 2 * (3 - 2 * min(max(v, 0.0), 1.0))
    return ease(s / 0.26) * (1 - ease((s - 0.52) / 0.48))


def legged_swims(a, wave):
    """`swim` and `tread` of one with legs: [(name, seconds, loops, tracks)]."""
    g, names = a.gait, {b for b, *_ in a.bones}

    def legs(length, wide, fold, both=False, mean=0.0):
        t = {}
        for name, _, _, back in a.legs:
            for s in "rl":
                late = (0 if s == "r" else math.pi) if not both else 0
                late += math.pi / 2 if back else 0
                t[f"{name}_{s}"] = {"rotation": wave(length, lambda u, l=late: (mean + wide * math.cos(u + l), 0, 0))}
                t[f"{name}_low_{s}"] = {"rotation": wave(length, lambda u, l=late: (-fold * (0.5 + 0.5 * math.sin(u + l)), 0, 0))}
                t[f"{name}_bend_{s}"] = {"rotation": wave(length, lambda u, l=late: (-fold / 2 * (0.5 + 0.5 * math.sin(u + l)), 0, 0))}
        return t
    if g.get("floats"):
        # It sits on the water, its feet under it.
        def sits(length, wide, nod):
            t = legs(length, wide, 40)
            t["body"] = {"position": wave(length, lambda u: (0, 0.18 * math.sin(2 * u), 0)), "rotation": wave(length, lambda u: (1.5 * math.sin(2 * u), 0, 0))}
            t["neck"] = {"rotation": wave(length, lambda u: (nod * math.sin(2 * u), 0, 0))}
            t["tail"] = {"rotation": wave(length, lambda u: (0, 8 * math.sin(3 * u), 0))}
            return t
        # Head down, tail up: it feeds on the bottom.
        dabbles = legs(2.4, 30, 40)
        dabbles["body"] = {"rotation": wave(2.4, lambda u: (-74 + 4 * math.sin(2 * u), 0, 0)), "position": still((0, -1.2, 0), 2.4)}
        dabbles["neck"] = {"rotation": wave(2.4, lambda u: (-66 + 12 * math.sin(2 * u), 0, 0))}
        dabbles["head"] = {"rotation": still((44, 0, 0), 2.4)}
        return [("swim", 1.0, True, sits(1.0, 34, 5)), ("tread", 3.0, True, sits(3.0, 14, 3)), ("dabble", 2.4, True, dabbles)]
    if g.get("frog"):
        def kicks(length, wide):
            # Both hind legs drawn up, then thrown straight behind.
            t = {"body": {"rotation": still((-8, 0, 0), length), "position": wave(length, lambda u: (0, 0.5 * math.sin(u), 0))}, "head": {"rotation": still((8, 0, 0), length)}}
            for s, sign in (("r", 1), ("l", -1)):
                # 0 drawn up, 1 straight behind it.
                far = lambda u: 0.5 + 0.5 * wide / 34 * math.sin(u)
                if getattr(a, "tried", False):
                    # Thrown at once, held straight as it goes on by it, then slowly drawn up.
                    far = lambda u: 0.5 + 0.5 * wide / 34 * (2 * kicked(u / (2 * math.pi)) - 1)
                t[f"hind_{s}"] = {"rotation": wave(length, lambda u, k=sign: (-30 - 58 * far(u), 0, k * (16 - 12 * far(u))))}
                t[f"thigh_{s}"] = {"rotation": wave(length, lambda u: (-5 - 78 * far(u), 0, 0))}
                t[f"foot_{s}"] = {"rotation": wave(length, lambda u: (-20 - 62 * far(u), 0, 0))}
                t[f"front_{s}"] = {"rotation": still((-58, 0, sign * 10), length)}
            return t
        croaks = {"sac": {"position": wave(1.6, lambda u: (0, -0.5 * pulse(u), -0.5 * pulse(u)))}, "head": {"rotation": wave(1.6, lambda u: (7 * pulse(u), 0, 0))}}
        # Flat on its belly, its legs folded as they are.
        rest = {"body": {"position": wave(4.0, lambda u: (0, -0.9 + 0.06 * math.sin(2 * u), 0)), "rotation": still((-9, 0, 0))}, "sac": {"position": wave(4.0, lambda u: (0, -0.15 * pulse(4 * u), 0), 48)}}
        for s, sign in (("r", 1), ("l", -1)):
            rest[f"hind_{s}"] = {"position": still((0, 0.9, 0)), "rotation": still((9, 0, 0))}
            rest[f"front_{s}"] = {"position": still((0, 0.6, 0)), "rotation": still((9, 0, sign * 12))}
        return [("lie", 4.0, True, rest), ("sleep", 4.0, True, rest), ("swim", 0.9, True, kicks(0.9, 34)), ("tread", 2.4, True, kicks(2.4, 14)), ("croak", 1.6, True, croaks)]
    s_ = g["swims"]

    def goes(length, wide):
        if s_.get("rolls"):
            # A wave from its head to the end of its tail.
            t = legs(length, 10 * wide, 20, both=True, mean=-52)
            t["body"] = {"rotation": wave(length, lambda u: (7 * wide * math.sin(u), 0, 0)), "position": wave(length, lambda u: (0, 0.8 * wide * math.sin(u), 0))}
            t["neck"] = {"rotation": wave(length, lambda u: (-14 - 6 * wide * math.sin(u), 0, 0))}
            t["head"] = {"rotation": still((12, 0, 0), length)}
            t["rear"] = {"rotation": wave(length, lambda u: (12 * wide * math.sin(u - 1.0), 0, 0))}
            t["tail"] = {"rotation": wave(length, lambda u: (16 * wide * math.sin(u - 1.8), 0, 0))}
            t["tail_end"] = {"rotation": wave(length, lambda u: (20 * wide * math.sin(u - 2.6), 0, 0))}
            return t
        t = legs(length, s_["paddle"] * wide, 34)
        t["body"] = {"rotation": still((3, 0, 0), length), "position": wave(length, lambda u: (0, 0.25 * math.sin(2 * u), 0))}
        t["head"] = {"rotation": still((9, 0, 0), length)}
        t["tail"] = {"rotation": wave(length, lambda u: (15 * wide * math.sin(u), 5 * math.sin(u + 1), 0))}
        return t
    out = [("swim", s_["beat"], True, goes(s_["beat"], 1.0)), ("tread", 2.4 * s_["beat"], True, goes(2.4 * s_["beat"], 0.5))]
    if a.name == "beaver":
        # Its tail flat on the water: the others dive.
        slap = lambda *keys: [(0, (0, 0, 0)), *((t, (v, 0, 0)) for t, v in keys), (1.0, (0, 0, 0))]
        out.append(("slap", 1.0, True, {"tail": {"rotation": slap((0.25, -46), (0.38, 16), (0.5, 12), (0.75, 0))}, "body": {"rotation": slap((0.25, -5), (0.38, 4), (0.75, 0))}}))
        gnaw = {"head": {"rotation": wave(1.2, lambda u: (-6 + 6 * math.sin(4 * u), 16 + 4 * math.sin(u), 0), 32)}}
        out.append(("gnaw", 1.2, True, gnaw))
    if a.name == "otter":
        # On its back in the water, its paws on its belly. Never past half a turn: from there the shortest way back is by its
        # other side, and it would change sides while it turns over.
        floats = {"body": {"rotation": wave(4.0, lambda u: (0, 0, 174 + 4 * math.sin(u))), "position": wave(4.0, lambda u: (0, 0.4 * math.sin(u), 0))}, "neck": {"rotation": still((-22, 0, 0))},
                  "tail": {"rotation": wave(4.0, lambda u: (0, 8 * math.sin(u), 0))}}
        for s, sign in (("r", 1), ("l", -1)):
            floats[f"front_{s}"] = {"rotation": still((22, 0, -sign * 26))}
            floats[f"hind_{s}"] = {"rotation": still((-50, 0, 0))}
        out.append(("float", 4.0, True, floats))
    return out


def on_grid(beast):
    """Its boxes brought to whole texels, about their middles: every texel is then the size of a block's."""
    stems = list(dict.fromkeys(box.name.removesuffix("_r").removesuffix("_l") for box in beast.boxes))
    for box in beast.boxes:
        b = []
        for low_, high in zip(box.b[::2], box.b[1::2]):
            half = max(1, round((high - low_) * FINE)) / FINE / 2
            b += [(low_ + high) / 2 - half, (low_ + high) / 2 + half]
        box.b = tuple(b)
        box.w, box.h, box.d = (high - low_ for low_, high in zip(b[::2], b[1::2]))
        # Two that now end in the same place are kept a hair apart.
        box.grow += 0.025 * (stems.index(box.name.removesuffix("_r").removesuffix("_l")) % 5 - 2)
    return beast


def all_waters():
    return [on_grid(a) for a in (salmon(), trout(), sardine(), cave_fish(), jellyfish(), duck(), frog(), beaver(), otter(), sea_turtle(), seal())]
