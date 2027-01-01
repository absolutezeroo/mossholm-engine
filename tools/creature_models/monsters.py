"""The beasts that hunt players, drawn and painted as the animals of `beasts.py` and `wilds.py` are: each has the coat of a real one, in a few plain
areas whose borders follow the hair. Nothing glows, and nothing grows on them. Our own shapes. Written by `creatures.py`.
"""
import math

from beasts import FINE, Beast, across, chance, eye, hair, plain, ragged, side, soft
from wilds import INK, gaze, jagged, paws


def chain(a, name, bone, start, parts, wide, paint):
    """A horn of boxes one after the other from `start`: each is so long, leans so far back and so far out, in degrees. Gives its joints."""
    x, y, z = start
    joints = [start]
    for k, (long, back, out) in enumerate(parts):
        w = max(wide - 0.5 * k, 1) / 2
        a.pair(f"{name}{k}", bone, (x - w, x + w, y - 0.3, y + long, z - w, z + w), paint, tilt=(back, 0, -out), about=(x, y, z))
        u, v = math.radians(back), math.radians(out)
        x, y, z = x + long * math.cos(u) * math.sin(v), y + long * math.cos(u) * math.cos(v), z + long * math.sin(u)
        joints.append((x, y, z))
    return joints


def stripes(t, every, wide, reach=1.0, seed=0):
    """Whether the texel is in one of the dark bands that go down a flank: each broken, bent by the hair, thinner as it goes down."""
    at = t.z + 0.9 * math.sin(0.55 * t.y + seed) + 0.5 * jagged(t, 1.6)
    band = math.floor(at / every)
    within = at / every - band
    down = (t.box.b[3] - t.y) / max(t.box.h, 1)
    return within * every < wide * (1.15 - 0.7 * down) and down < reach * (0.65 + 0.5 * chance(band, seed, 17))


def bramblehound():
    """A great night hound, built as a hyena is: high at the shoulder, low behind, striped, with a crest of thorns down its back."""
    a = Beast("bramblehound", {**INK, "coat": "#857059", "deep": "#2f2725", "pale": "#b9a486", "tan": "#8f6a48", "mask": "#3a302d", "iris": "#d99a35", "ear": "#6b5145",
                               "fang": "#e8dcc2", "thorn": "#4b3a31", "tip": "#c9b48c", "claw": "#2a2321"}, hair(0.085, 3))
    a.bone("body", "root", (0, 15, 0)), a.bone("neck", "body", (0, 19, -8)), a.bone("head", "neck", (0, 20, -13))
    a.bone("tail", "body", (0, 17, 10)), a.bone("tail_end", "tail", (0, 13, 15))

    def coat(t):
        low = t.box.b[2]
        if t.face == "up":
            return ("deep" if abs(t.x) < 2.2 - ragged(t, 1) else "coat"), 0.55
        if t.face == "down" or t.y < low + 1 + ragged(t, 1.8):
            return "pale", 0.46
        if t.y > t.box.b[3] - 0.6 - ragged(t, 2.2):
            return "deep", 0.62
        if side(t) and stripes(t, 4.4, 1.3, 0.8):
            return "deep", 0.7
        return ("tan" if t.y < low + 3 + ragged(t, 1.6) else "coat"), 0.54
    a.box("chest", "body", (-4, 4, 11, 21.5, -9, 1), coat)
    a.box("loins", "body", (-3, 3, 12.5, 19.5, 1, 7.5), coat, tilt=(7, 0, 0), about=(0, 19, 1))
    a.box("rump", "body", (-3.5, 3.5, 10.5, 18, 6, 11.5), coat)

    def ruff(t):
        if t.face == "up" or t.y > 21 - ragged(t, 2):
            return "deep", 0.6
        if t.face == "north" or t.y < 15 + ragged(t, 2):
            # A black throat.
            return "mask", 0.55
        return ("deep" if side(t) and stripes(t, 3.6, 1.0, 0.7, 5) else "coat"), 0.57
    a.box("throat", "neck", (-3.4, 3.4, 13, 22, -15, -8), ruff, tilt=(-14, 0, 0))

    # The crest: thorns among stiff hair, the tallest over the shoulders.
    a.box("crest", "body", (-1, 1, 20.5, 23.5, -8.7, 0.4), lambda t: ("deep", 0.7 if t.row == 0 else 0.5))
    a.box("crest_low", "body", (-1, 1, 18, 20, 0.5, 8), lambda t: ("deep", 0.64 if t.row == 0 else 0.5), tilt=(9, 0, 0), about=(0, 19, 0.5))

    def thorn(t):
        up = (t.y - t.box.b[2]) / t.box.h
        return ("tip" if up > 0.72 else "thorn"), 0.42 + 0.3 * up
    for k, (z, y, long) in enumerate(((-8.3, 22, 4.5), (-6, 22.6, 5.5), (-3.6, 22.4, 5.5), (-1.2, 21.8, 5), (1.4, 19.8, 4.5), (3.8, 19, 4), (6.2, 18, 3.5))):
        x = 0.7 * (-1) ** k
        a.box(f"thorn{k}", "body", (x - 0.5, x + 0.5, y, y + long, z - 0.5, z + 0.5), thorn, tilt=(40 + 2 * k, 0, 12 * (-1) ** k), about=(x, y, z))

    def head(t):
        if found := gaze(t, 2, "iris"):
            return found
        if t.face == "north":
            # Dark between the eyes, its brows pale.
            if t.row == 1 and t.col in (0, 1, 4, 5):
                return "pale", 0.58
            return ("mask", 0.62) if t.row > 1 or t.col in (2, 3) else ("coat", 0.5)
        if side(t):
            if t.row > 2 and t.front < 3 - ragged(t, 1.4):
                return "mask", 0.62
            return ("deep" if t.row == 0 else "pale" if t.row == 4 else "coat"), 0.58
        return ("deep" if abs(t.x) < 1.2 or t.face == "down" else "coat"), 0.6
    a.box("face", "head", (-3, 3, 17, 23, -19, -13), head)

    def muzzle(t):
        if t.face == "north":
            return ("nose", 0.75 if t.row == 0 else 0.45) if t.row < 2 else ("mask", 0.4)
        if t.face == "up" and t.row == 0:
            return "nose", 0.6
        if side(t) and t.row == 2 and t.front < 5:
            return "nose", 0.5
        return "mask", 0.72 if t.face == "up" else 0.62
    a.box("muzzle", "head", (-2, 2, 17, 20.5, -25, -19), muzzle)
    a.pair("fang", "head", (1.3, 2.3, 16.2, 18.2, -24, -23), plain("fang", 0.6))
    a.pair("ear", "head", (1, 3.5, 22.3, 25.8, -15.2, -14.2), lambda t: ("ear", 0.38 + 0.05 * t.row) if t.face == "north" and t.row > 0 and 0 < t.fcol < t.fw - 1 else ("deep", 0.62),
           tilt=(4, 0, -14), about=(2.2, 22.5, -14.7))
    brush = lambda t: ("deep" if t.face == "up" or t.z > 15 - jagged(t, 2) else "coat", 0.55)
    a.box("brush", "tail", (-1.3, 1.3, 15.5, 18, 10, 16), brush, tilt=(50, 0, 0), about=(0, 17, 10))
    a.box("brush_end", "tail_end", (-1.6, 1.6, 11, 13.6, 13.6, 19), plain("deep", 0.56), tilt=(62, 0, 0), about=(0, 12.4, 14))

    def leg(t):
        if t.y < 1:
            return ("fang", 0.4) if t.face == "north" and t.fcol % 2 else ("claw", 0.5)
        if t.y < 3 + ragged(t, 1.6):
            return "mask", 0.55
        # Two or three rings above, as the stripes of its flank.
        ring = t.y > 5.5 and (t.y + 0.5 * ragged(t, 1.4)) % 3.6 < 0.9
        return ("deep" if ring and side(t) else "coat"), 0.5 if t.face != "south" else 0.42
    a.leg("front", 2.7, -6, 13, 6.5, leg, w=3, d=3), a.leg("hind", 2.4, 8.5, 12, 6, leg, w=3, d=3, back=True)
    a.gait = dict(walk=26, run=50, bob=0.6)
    return a


def thornback():
    """A porcupine as large as a boar, its quills ringed black and white: it throws them."""
    a = Beast("thornback", {**INK, "coat": "#4f4038", "deep": "#2b2322", "pale": "#9b8771", "grey": "#77685b", "white": "#e6dbc4", "ring": "#30282a", "snout": "#75604f", "claw": "#b9a789"},
              hair(0.09, 4))
    a.bone("body", "root", (0, 9, 0)), a.bone("head", "body", (0, 9, -9)), a.bone("tail", "body", (0, 8, 10))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < 5 + ragged(t, 1.8):
            return "deep", 0.6
        # The pale crescent of its shoulder.
        if side(t) and -7.6 < t.z + 0.35 * (t.y - 9) - jagged(t, 1.2) < -5.6 and t.y < 13:
            return "white", 0.48
        return ("deep" if side(t) and t.z > 3 - jagged(t, 4) or t.face == "up" else "coat"), 0.58
    a.box("trunk", "body", (-5.5, 5.5, 4, 14, -9, 9), coat)
    a.box("back", "body", (-4.5, 4.5, 13.5, 16.5, -6, 8), plain("deep", 0.6))

    def quill(t):
        # Rings, the same on each: white at the foot and at the point, dark between.
        up = (t.y - t.box.b[2]) / t.box.h
        return ("white" if up < 0.18 or 0.42 < up < 0.58 or up > 0.84 else "ring"), 0.5 + 0.12 * up
    for r, (z, y) in enumerate(((-5, 15), (-2, 15.6), (1, 15.6), (4, 15.2), (6.8, 14))):
        for c in range(3 if r % 2 else 4):
            x = (c - (1 if r % 2 else 1.5)) * 2.5
            long, lean = 9 + r % 3 + 2 * chance(r, c, 5), 42 + 7 * r + 6 * chance(c, r, 9)
            a.box(f"quill{r}{c}", "body", (x - 0.5, x + 0.5, y, y + long, z - 0.5, z + 0.5), quill, tilt=(lean, 0, -5 * x), about=(x, y, z))
    for r, (z, y) in enumerate(((-1.5, 12), (2, 11.4), (5.5, 10.8))):
        a.pair(f"flank{r}", "body", (4.9, 5.9, y, y + 8, z - 0.5, z + 0.5), quill, tilt=(58 + 5 * r, 0, -34), about=(5.4, y, z))

    def head(t):
        if side(t):
            if found := eye(t, 2, 2, "deep"):
                return found
            if t.row > 4 or t.front < 1 + ragged(t, 1.2) and t.row > 2:
                return "grey", 0.5
        return ("deep" if t.face in ("up", "down") else "grey" if t.face == "north" and t.row > 3 else "coat"), 0.6
    a.box("face", "head", (-3, 3, 5.5, 12, -15, -8.5), head)

    def snout(t):
        if t.face == "north":
            return ("nose", 0.3) if t.row == 1 and t.col in (0, 3) else ("snout", 0.55)
        return ("snout" if t.front == 0 and side(t) else "grey"), 0.52
    a.box("snout", "head", (-2, 2, 5.5, 9.5, -18, -15), snout)
    a.box("gnaw", "head", (-1, 1, 4.3, 6, -17.6, -16.6), lambda t: ("pale", 0.75 if t.fcol % 2 else 0.6))
    a.pair("ear", "head", (2.3, 4.1, 10.3, 12.3, -11, -10), lambda t: ("snout", 0.4) if t.face == "north" and t.row else ("deep", 0.7), tilt=(0, 0, -20), about=(3, 10.6, -10.5))
    # The long hair of its nape.
    for k, (x, z, long) in enumerate(((0, -13, 5), (1.2, -11.4, 6), (-1.2, -11.2, 6), (0, -9.6, 7))):
        a.box(f"nape{k}", "head", (x - 0.5, x + 0.5, 11.5, 11.5 + long, z - 0.5, z + 0.5), lambda t: ("white" if t.y > t.box.b[2] + 0.6 * t.box.h else "grey", 0.52), tilt=(54 + 4 * k, 0, -7 * x), about=(x, 11.5, z))
    a.box("stub", "tail", (-2, 2, 6, 9.5, 9, 12), plain("deep"), tilt=(-20, 0, 0))
    for k, x in enumerate((-1.3, 0, 1.3)):
        a.box(f"switch{k}", "tail", (x - 0.5, x + 0.5, 8, 13, 11, 12), plain("white", 0.5), tilt=(74, 0, -12 * x), about=(x, 8, 11.5))
    p = paws("coat", "deep", 0.7, "claw")
    a.leg("front", 3.6, -5.5, 6, 3, p, w=3.5, d=4), a.leg("hind", 3.6, 5.5, 6, 3, p, w=3.5, d=4, back=True)
    a.gait = dict(walk=24, run=34, bob=0.4)
    return a


def scales(t):
    """Rows of scales that overlap backwards, all alike as a pangolin's are: a thin dark line round the edge of each, a lit middle."""
    if not t.box.name.startswith(("plate", "brow", "tail", "club")):
        return hair(0.07, 2)(t)
    face = 1 if t.face == "up" else 2
    a = math.floor(FINE * (t.y if side(t) else t.x))
    b = math.floor(FINE * (-t.y if t.face in ("north", "south") else t.z))
    row = b // 4
    a += 3 * (row % 2)
    x, y = a % 6, b % 4
    edge = y == 3 and x in (1, 2, 3, 4) or y == 2 and x in (0, 5)
    lit = y == 1 and x in (2, 3) or y == 0 and x in (1, 2, 3, 4)
    return (-0.16 if edge else 0.05 if lit else 0.0) + 0.05 * (chance(a // 6, row, face) - 0.5) + 0.04 * soft(a, b, face, 20)


def stonehide():
    """What digs in the deep: a blind mole as large as a cow, in the scales of a pangolin. It hears every step."""
    a = Beast("stonehide", {**INK, "scale": "#7a6c5c", "deep": "#62564a", "pale": "#94836c", "fur": "#4a403c", "skin": "#a07a6c", "pink": "#c08a7c", "claw": "#d2c4a6", "hole": "#4a2b29"}, scales)
    a.bone("body", "root", (0, 10, 0)), a.bone("head", "body", (0, 8, -11)), a.bone("tail", "body", (0, 8, 11)), a.bone("tail_end", "tail", (0, 7, 17))
    a.box("trunk", "body", (-6, 6, 4, 12, -11, 11), lambda t: ("skin" if t.face == "down" else "fur", 0.5))

    def plate(t):
        # Dark along the spine, pale towards the belly, as the light of the scales wears off.
        if t.face == "up":
            return ("deep" if abs(t.x) < 3 - ragged(t, 1) else "scale"), 0.56
        low = t.y - t.box.b[2]
        return ("pale" if low < 2 + ragged(t, 1.2) else "scale"), 0.55
    for k, (x, y0, y1, z0, z1) in enumerate(((6.6, 7.5, 14.5, -12, -6), (7.4, 6.5, 16.5, -6.8, -0.4), (7.6, 6.5, 17, -1, 5.6), (7, 7, 15.5, 5, 11.6))):
        a.box(f"plate{k}", "body", (-x, x, y0, y1, z0, z1), plate, tilt=(-5, 0, 0))

    def head(t):
        # No eye: a fold of skin where it was.
        if side(t) and t.row == 2 and t.front in (2, 3):
            return "fur", 0.3
        if side(t) and t.row > 4 or t.face == "down":
            return "skin", 0.5
        return ("skin" if t.face == "north" else "fur"), 0.56
    a.box("face", "head", (-4, 4, 3.5, 10.5, -18, -11), head)
    a.box("brow", "head", (-4.4, 4.4, 8.5, 11.6, -16.5, -10.5), plate, tilt=(8, 0, 0))

    def snout(t):
        if side(t) and t.row == t.h - 1 and t.front < 5:
            return "hole", 0.5
        return ("skin" if t.z < -19 - ragged(t, 1) or t.face == "down" else "fur"), 0.58
    a.box("snout", "head", (-2.5, 2.5, 3.5, 7.5, -22.5, -18), snout)
    a.box("nose", "head", (-1.5, 1.5, 4.6, 7.6, -23.8, -22.5), lambda t: ("hole", 0.45) if t.face == "north" and t.row == 1 and t.col != 1 else ("pink", 0.55))
    # The feelers of its nose, as a star-nosed mole has.
    a.box("feeler", "head", (-0.5, 0.5, 7.2, 9, -23.6, -22.6), plain("pink", 0.62))
    for k, (x, y, turn) in enumerate(((1.4, 6.8, -58), (1.4, 5.2, -116))):
        a.pair(f"feeler_{k}", "head", (x - 0.5, x + 0.5, y, y + 1.8, -23.6, -22.6), plain("pink", 0.62), tilt=(0, 0, turn), about=(x, y, -23.1))
    a.box("tail_root", "tail", (-3.5, 3.5, 4, 10, 10.5, 17.5), plate, tilt=(6, 0, 0))
    a.box("club", "tail_end", (-2.5, 2.5, 3.5, 8, 17, 24.5), plate, tilt=(4, 0, 0), about=(0, 7, 17))
    a.leg("front", 5.2, -7, 7, 3.5, lambda t: ("skin" if t.y < 2 + ragged(t, 1) else "fur", 0.5), w=5, d=5)
    # The claws it digs with.
    for k, x in enumerate((3.6, 5.2, 6.8)):
        a.pair(f"claw{k}", "front_low_r", (x - 0.5, x + 0.5, 0.1, 1.6, -12.4, -9.4), lambda t: ("claw", 0.4 + 0.1 * t.front if side(t) else 0.55), tilt=(0, 0, 0))
    a.leg("hind", 4.8, 7, 7, 3.5, paws("fur", "skin", 0.3, "claw"), w=4.5, d=5, back=True)
    a.gait = dict(walk=20, run=30, bob=0.4)
    return a


def elder():
    """The oldest stag of the wood, five times a man's weight and grey at the muzzle, under antlers that nothing ever broke."""
    a = Beast("elder", {**INK, "coat": "#6b4d39", "deep": "#35281f", "mane": "#4b392d", "grey": "#9a8c7a", "belly": "#a3907a", "hoof": "#241d1a", "antler": "#8b7152", "root": "#57422f",
                        "tip": "#dccba6", "velvet": "#6d4234", "lichen": "#8d9070", "ear": "#b0917c", "iris": "#a8742c", "scar": "#b08d78"}, hair(0.085, 4))
    a.bone("body", "root", (0, 30, 0)), a.bone("neck", "body", (0, 42, -14)), a.bone("head", "neck", (0, 50, -25)), a.bone("tail", "body", (0, 42, 18))

    def scar(t):
        # Three old claw marks, on one shoulder.
        if t.face != ("east" if t.x > 0 else "west") or t.x < 0 or not 32 < t.y < 41:
            return False
        along = t.z + 8 + 0.35 * (t.y - 36)
        return any(abs(along - 2.2 * k) < 0.3 and abs(t.y - 36.5 + k) < 3.6 - 0.5 * k for k in range(3))

    def coat(t):
        if t.face == "down" or t.face != "up" and t.y < t.box.b[2] + 3 + ragged(t, 4):
            return "belly", 0.42
        if scar(t):
            return "scar", 0.5
        if t.face == "up" and abs(t.x) < 3 - ragged(t, 1.4) or t.face != "up" and t.y > t.box.b[3] - 1 - ragged(t, 3.6):
            return "deep", 0.7
        # The mane falls over the shoulder, then the red of its flank.
        if side(t) and t.z < -10 + jagged(t, 6):
            return "mane", 0.58
        return "coat", 0.56

    def behind(t):
        if t.face == "south" and abs(t.x) < 6 - ragged(t, 1) and t.y > 31:
            return "belly", 0.55
        return coat(t)
    a.box("chest", "body", (-9, 9, 23, 47, -17, 2), coat)
    a.box("loins", "body", (-7.5, 7.5, 26, 45, 2, 18), behind)
    a.box("hump", "body", (-6.5, 6.5, 46.5, 50, -15, -2), lambda t: ("deep" if t.face == "up" else "mane", 0.62))

    # The neck, and a mane in three layers that hang one under the other.
    a.box("throat", "neck", (-4.5, 4.5, 35, 53, -24, -14), lambda t: ("deep" if t.face == "south" or t.z > -16 + jagged(t, 3) else "mane", 0.58), tilt=(-24, 0, 0), about=(0, 42, -14))
    # Dark at the throat, greyer as it goes down.
    lock = lambda t: ("grey" if t.box.name == "mane2" and t.y < 32 + ragged(t, 4) else "mane", 0.42 if t.y < t.box.b[2] + 1 + ragged(t, 1.5) else 0.58)
    for k, (x, y0, y1, z0, z1) in enumerate(((5.6, 40, 50, -28, -19), (6.3, 33, 43, -26.5, -17), (5.2, 27, 36, -23, -16))):
        a.box(f"mane{k}", "neck", (-x, x, y0, y1, z0, z1), lock, tilt=(-10, 0, 0), about=(0, 42, -16))

    def head(t):
        if side(t):
            r, c = t.frow - 3 * FINE, t.ffront - 2 * FINE
            if 0 <= r < 5 and 0 <= c < 6:
                drawn = ("llllll", "leeeel", "eggiie", "egeeie", ".eeee.")[r][c]
                if drawn != ".":
                    return {"l": ("deep", 0.5), "e": ("eye", 0.25), "g": ("glint", 0.9), "i": ("iris", 0.5)}[drawn]
            if t.row > 7 or t.front < 2 + ragged(t, 2) and t.row > 4:
                return "grey", 0.5
            return ("deep" if t.row == 0 else "coat"), 0.58
        if t.face == "north":
            return ("grey" if t.row > 5 - ragged(t, 1.5) else "deep" if 3 < t.col < 6 else "coat"), 0.58
        return ("deep" if t.face == "up" else "grey"), 0.58
    a.box("face", "head", (-4.5, 4.5, 46, 55.5, -35, -25), head)

    def muzzle(t):
        if t.face == "north":
            if t.row < 4:
                return "nose", 0.35 if t.row in (1, 2) and t.col in (0, 1, 5, 6) else 0.72
            return "grey", 0.6
        if t.face == "up" and t.row < 2:
            return "nose", 0.66
        if side(t):
            if t.front == 0 and t.row < 4:
                return "nose", 0.55
            if t.row == t.h - 2 and t.front < 8:
                return "deep", 0.35
            return ("grey" if t.row > 2 - ragged(t, 1) or t.front < 4 else "coat"), 0.58
        return ("deep" if t.face == "up" and abs(t.x) < 1.5 else "grey"), 0.58
    a.box("muzzle", "head", (-3.2, 3.2, 46, 52.5, -45, -35), muzzle)
    a.pair("ear", "head", (4, 12, 51, 54.2, -28, -26.6), lambda t: ("ear", 0.42) if t.face == "north" and 0 < t.row and t.x * (1 if t.x > 0 else -1) < 11 else ("coat", 0.6),
           tilt=(0, 0, 14), about=(4.4, 52.5, -27.3))

    def horn(t):
        up = (t.y - t.box.b[2]) / t.box.h
        end = t.box.name.startswith("tine") or t.box.name.startswith("beam4")
        groove = -0.10 if chance(t.fcol, t.box.b[0], 61) > 0.66 else 0.03
        if end and up > 0.7:
            return "tip", 0.55
        return ("root" if t.box.name.startswith("beam0") and up < 0.5 - 0.1 * ragged(t, 2) else "antler"), 0.46 + 0.1 * up + groove
    # The beam goes out and back, then up and in, a tine at each of its joints and a crown of three.
    joints = chain(a, "beam", "head", (2.8, 54.8, -28), ((8, 30, 46), (10, 34, 34), (11, 8, 14), (9, -12, -6), (6, -22, -14)), 3, horn)

    def tine(name, at, long, back, out, w=1.5):
        x, y, z = joints[at]
        a.pair(f"tine_{name}", "head", (x - w / 2, x + w / 2, y - 0.3, y + long, z - w / 2, z + w / 2), horn, tilt=(back, 0, -out), about=(x, y, z))
    tine("brow", 0, 9, -52, 20), tine("bez", 1, 9, -46, 30), tine("trez", 2, 10, -38, 44), tine("royal", 3, 9, 34, 46), tine("crown", 4, 7, 26, 32)
    # Shreds of velvet, and the grey beard of lichen it took from the branches.
    for k, (at, dx, dz, long, ramp) in enumerate(((1, 0.6, 0.4, 7, "velvet"), (2, -0.6, 0.6, 9, "lichen"), (3, 0.4, -0.4, 6, "lichen"))):
        x, y, z = joints[at]
        a.pair(f"shred{k}", "head", (x + dx - 0.5, x + dx + 0.5, y - long, y + 0.5, z + dz - 0.5, z + dz + 0.5), lambda t, ramp=ramp: (ramp, 0.4 + 0.25 * (t.y - t.box.b[2]) / t.box.h))
    a.box("scut", "tail", (-2, 2, 35, 43, 17.5, 20.5), lambda t: ("deep" if t.face in ("up", "south") else "belly", 0.56), tilt=(-10, 0, 0))

    def leg(t):
        if t.y < 3:
            return "hoof", 0.32 if t.face == "north" and abs(t.fcol - (t.fw - 1) / 2) < 1 else 0.55
        if t.y < 6 + ragged(t, 2.4):
            return "grey", 0.46
        return ("deep" if t.y < 0.62 * t.box.h + ragged(t, 4) or t.face == "south" else "coat"), 0.56
    a.leg("front", 5.2, -11, 25, 12, leg, w=5, d=6), a.leg("hind", 4.6, 12.5, 28, 13, leg, w=5, d=6, back=True)
    a.gait = dict(walk=20, run=36, bob=1.2)
    return a


# Drawn, and not in the game yet: written beside the sheets, never into the pack.
WAITING = {"thornback", "stonehide", "elder"}


def all_monsters():
    return [bramblehound(), thornback(), stonehide(), elder()]
