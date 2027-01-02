"""The animals that go up what stands: squirrel and spider, drawn as those of `beasts.py` are. On a trunk or a wall the game
lays the whole body along it, so that they climb by the clips they walk by, or by `climb` and `cling` where they have them.
"""
import math

from beasts import COATS, Beast, across, bead, chance, hair, ragged, side
from waters import on_grid
from wilds import INK, blobs, paws

COATS.update({
    "squirrel": {"grey": {"coat": "#8f8b85", "deep": "#625e5a", "tip": "#b9b5ad", "belly": "#efeae0"},
                 "dark": {"coat": "#4f382d", "deep": "#33251f", "tip": "#5d4436", "belly": "#e6d8c2"}},
    "spider": {"black": {"coat": "#38343a", "deep": "#211e23", "pale": "#75504a", "mark": "#b23a2c"},
               "sand": {"coat": "#b08d62", "deep": "#755a3d", "pale": "#ddc49a", "mark": "#5d4630"}},
})


def still(turn, length=4.0):
    return [(0, turn), (length, turn)]


# ------------------------------------------------------------------ squirrel
def squirrel():
    a = Beast("squirrel", {**INK, "coat": "#b4582c", "deep": "#7c3b20", "tip": "#d9803f", "belly": "#f3e6cf", "paw": "#6d3520"}, hair(0.10, 2))
    a.bone("body", "root", (0, 3.4, 0)), a.bone("head", "body", (0, 5.4, -3)), a.bone("tail", "body", (0, 4.2, 3.8))
    a.bone("tail_high", "tail", (0, 7.2, 5)), a.bone("tail_end", "tail_high", (0, 11.2, 6))

    def coat(t):
        if t.face == "down" or t.face == "north" and t.box.name == "chest" or t.face != "up" and t.y < 2.9 + ragged(t, 0.9):
            return "belly", 0.62
        return ("deep" if t.face == "up" and abs(t.x) < 0.8 else "coat"), 0.6
    a.box("chest", "body", (-1.75, 1.75, 1.5, 5.5, -3.5, 0.5), coat, tilt=(6, 0, 0))
    a.box("rump", "body", (-2.25, 2.25, 1.4, 6.4, 0, 4.5), coat, tilt=(-4, 0, 0))

    def head(t):
        if side(t):
            if found := bead(t, 1, 1):
                return found
            # A thin pale ring around its eye, open before and behind it.
            if t.ffront in (2, 3) and t.frow in (1, 4):
                return "belly", 0.52
            return ("belly" if t.frow > 4 + (t.ffront > 3) else "coat"), 0.6
        if t.face == "north":
            return ("belly" if t.frow > 3 else "coat"), 0.62
        return ("belly" if t.face == "down" else "coat"), 0.62
    a.box("face", "head", (-1.75, 1.75, 4.5, 8, -6.5, -3), head)

    def muzzle(t):
        if t.face == "north" and t.frow == 0 and 0 < t.fcol < t.fw - 1 or t.face == "up" and t.frow == 0 and 0 < t.fcol < t.fw - 1:
            return "nose", 0.5
        return ("coat", 0.62) if t.face == "up" else ("belly", 0.64)
    a.box("muzzle", "head", (-1, 1, 4.7, 6.2, -7.75, -6.25), muzzle)
    a.pair("ear", "head", (0.6, 2.1, 7.6, 9.6, -4.6, -3.6), lambda t: ("belly", 0.5) if t.face == "north" and t.frow > 1 and 0 < t.fcol < t.fw - 1 else ("coat", 0.52),
           tilt=(0, 0, -12), about=(1.3, 8, -4.1))
    # The tufts of its ears, narrow at their ends.
    a.pair("tuft", "head", (0.85, 1.85, 9.2, 10.7, -4.6, -3.6), lambda t: ("deep", 0.6),
           tilt=(0, 0, -12), about=(1.3, 8, -4.1), grow=-0.22)

    def plume(t):
        # Dark along its middle, light where its hair ends, the border from one lock to the next.
        edge = 1 + 2 * chance(t.frow // 2, t.fcol // 3, 31)
        if t.face == "south":
            return ("tip" if min(t.fcol, t.fw - 1 - t.fcol) < edge else "coat"), 0.6
        if side(t):
            return ("tip" if t.fw - 1 - t.ffront < edge + 0.5 else "coat"), 0.6
        return ("deep" if t.face == "north" and 1 < t.fcol < t.fw - 2 else "tip" if t.face == "up" else "coat"), 0.56
    a.box("stem", "tail", (-1.25, 1.25, 3, 7.5, 3, 5.5), plume, tilt=(-14, 0, 0), about=(0, 4.2, 3.8))
    a.box("brush", "tail_high", (-1.75, 1.75, 5.6, 12.1, 4, 7), plume, tilt=(6, 0, 0), about=(0, 7.4, 5.4))
    a.box("puff", "tail_high", (-2.25, 2.25, 6.6, 11.1, 4.4, 7.9), plume, tilt=(6, 0, 0), about=(0, 7.4, 5.4))
    # It turns away from its back at the top.
    a.box("curl", "tail_end", (-1.5, 1.5, 10.6, 13.6, 5.2, 8.7), plume, tilt=(26, 0, 0), about=(0, 11.2, 6))
    p = paws("coat", "paw", 0.4)
    a.leg("front", 1.4, -2.3, 2.6, 1.3, p, w=1, d=1), a.leg("hind", 1.8, 2.8, 2.6, 1.2, p, w=1, d=2, back=True)
    a.pair("ham", "hind_r", (1.4, 2.9, 1.4, 4.4, 1, 4.5), lambda t: ("coat", 0.62), grow=-0.05)
    a.gait = dict(walk=30, run=46, bob=0.7, hops=True, rears=62, squirrel=True)
    return a


def squirrel_ways(a, wave, nod, sits, sleeps):
    """Those of a squirrel alone; `sits` is how it stands up. It sleeps under its tail."""
    for bone, turn in (("tail", -46), ("tail_high", -40), ("tail_end", -34)):
        sleeps[bone] = {"rotation": still((turn, 0, 0))}
    # It eats sitting up, what it holds between its paws, turned a little, fast.
    nibbles = {bone: {way: list(keys) for way, keys in ways.items()} for bone, ways in sits.items()}
    deg = a.gait["rears"]
    nibbles[nod] = {"rotation": wave(1.6, lambda u: (-1.02 * deg + 4 * math.sin(6 * u), 3 * math.sin(u), 0), 48)}
    for s, sign in (("r", 1), ("l", -1)):
        nibbles[f"front_{s}"] = {"rotation": wave(1.6, lambda u, k=sign: (4 + 4 * math.sin(6 * u), 0, -k * 14), 48)}
        nibbles[f"front_low_{s}"] = {"rotation": still((-72, 0, 0), 1.6)}
        nibbles[f"front_bend_{s}"] = {"rotation": still((-36, 0, 0), 1.6)}
        nibbles[f"hind_{s}"] = {"rotation": still((-deg, 0, 0), 1.6)}
    nibbles["body"] = {"rotation": still((deg, 0, 0), 1.6), "position": still(sits["body"]["position"][0][1], 1.6)}
    # Its tail along its back.
    up = {"tail": -0.95 * deg, "tail_high": 4, "tail_end": 8}
    for bone, turn in up.items():
        nibbles[bone] = {"rotation": still((turn, 0, 0), 1.6)}
        sits[bone] = {"rotation": wave(4.0, lambda u, t=turn: (t + 2 * math.sin(u), 0, 0))}
    # Its tail jerks as it scolds.
    jerk = lambda u, late: max(0.0, math.sin(3 * u - late)) ** 3
    flicks = {bone: {"rotation": wave(1.2, lambda u, k=k, l=late: (k * jerk(u, l), 0, 0), 36)} for bone, k, late in (("tail", -26, 0), ("tail_high", -30, 0.5), ("tail_end", -36, 1.0))}
    flicks["body"] = {"rotation": wave(1.2, lambda u: (4 * jerk(u, 0), 0, 0), 36)}

    def spread(length, swing, bob):
        # Its legs out to both sides around the trunk, its belly near it, its tail behind it.
        t = {"body": {"position": wave(length, lambda u: (0, -1.0 + bob * math.sin(u), 0))}, nod: {"rotation": still((14, 0, 0), length)},
             "tail": {"rotation": wave(length, lambda u: (52 + 6 * bob * math.sin(u), 0, 0))}, "tail_high": {"rotation": still((20, 0, 0), length)}, "tail_end": {"rotation": still((-16, 0, 0), length)}}
        for name, _, _, back in a.legs:
            for s, sign in (("r", 1), ("l", -1)):
                late = 0.0 if not back else math.pi * 0.85
                t[f"{name}_{s}"] = {"rotation": wave(length, lambda u, l=late, k=sign: (swing * math.cos(u + l) + (18 if name == "front" else -18), 0, k * 34))}
                t[f"{name}_low_{s}"] = {"rotation": still((0, 0, -sign * 16), length)}
                t[f"{name}_bend_{s}"] = {"rotation": still((0, 0, -sign * 8), length)}
        return t
    return [("nibble", 1.6, True, nibbles), ("flick", 1.2, True, flicks), ("climb", 0.45, True, spread(0.45, 34, 0.5)), ("cling", 3.0, True, spread(3.0, 0.8, 0.08))]


# ------------------------------------------------------------------ spider
# Each pair of legs: how far it points from straight ahead, how long its two parts are, in units.
LEGS = ((34, 6.0, 8.0), (68, 5.5, 7.5), (108, 5.5, 7.5), (146, 6.5, 9.0))
UP, DOWN = 42, 62  # how steep the first part goes up, and the second down, in degrees


def spider():
    a = Beast("spider", {**INK, "coat": "#6b4a34", "deep": "#3f2b20", "pale": "#a67f58", "mark": "#d2b083", "fang": "#1d1718"}, hair(0.11, 1))
    y = 5.0
    a.bone("body", "root", (0, y, 0)), a.bone("tail", "body", (0, y + 0.3, 1.8)), a.bone("head", "body", (0, y - 0.2, -3))

    def fore(t):
        # A groove down the middle of its shield, and pale rays from it.
        if t.face == "up":
            ray = abs(math.sin(3 * math.atan2(t.x, t.z + 0.8))) < 0.28
            return ("deep", 0.45) if abs(t.x) < 0.5 and t.z > -1.4 else ("pale" if ray else "coat", 0.6)
        return ("deep" if t.face == "down" else "coat"), 0.55
    a.box("shield", "body", (-2.5, 2.5, y - 1.5, y + 1.5, -3, 2), fore)

    def brow(t):
        # Eight eyes: two large ones ahead, two small beside, and four above them.
        if t.face == "north":
            f = min(t.fcol, t.fw - 1 - t.fcol)
            if f in (1, 2) and t.frow in (1, 2):
                return ("glint", 0.95) if (f, t.frow) == (2, 1) else ("eye", 0.25)
            if f == 0 and t.frow == 1:
                return "eye", 0.3
        if t.face == "up" and t.frow in (1, 3) and min(t.fcol, t.fw - 1 - t.fcol) == (1 if t.frow == 1 else 0):
            return "eye", 0.35
        return ("deep" if t.face == "down" else "coat"), 0.62
    a.box("brow", "head", (-1.75, 1.75, y - 1.2, y + 1.8, -4.5, -2.5), brow)
    a.pair("jaw", "head", (0.1, 1.6, y - 2.4, y + 0.1, -5.6, -4.1), lambda t: ("deep" if t.frow > 2 else "coat", 0.55))
    a.pair("fang", "head", (0.35, 1.35, y - 3.6, y - 2.1, -5.5, -4.5), lambda t: ("gone", 0) if t.frow > 1 and t.fcol == 0 else ("fang", 0.45), grow=-0.15)
    # Feelers beside its jaws, shorter than any leg.
    for s, sign in (("r", 1), ("l", -1)):
        a.bone(f"palp_{s}", "head", (sign * 1.7, y - 0.4, -3.8))
    a.pair("feeler", "palp_r", (1.4, 2.4, y - 0.9, y + 0.1, -7.4, -3.9), lambda t: ("pale" if t.ffront < 2 else "coat", 0.56), tilt=(-26, -12, 0), about=(1.7, y - 0.4, -3.8), grow=-0.05)

    def back(t):
        b_ = t.z - 1.8
        if t.face == "up" or side(t) and t.y > y + 1.2:
            # A row of arrows down its middle, its flanks spotted.
            x = abs(t.x)
            if t.face == "up" and x < 2.4 and abs(((b_ + x) % 2.6) - 0.9) < 0.42 and 1 < b_ < 8:
                return "mark", 0.6
            if x < 0.4 and t.face == "up":
                return "deep", 0.5
        if blobs(t, 5, 1.8, 41):
            return "pale", 0.5
        return ("deep" if t.face in ("down", "south") or t.y < y - 1 else "coat"), 0.58
    a.box("waist", "tail", (-1, 1, y - 0.8, y + 0.9, 1.4, 3), lambda t: ("deep", 0.5))
    a.box("belly", "tail", (-3, 3, y - 1.6, y + 3.4, 3, 9.5), back, tilt=(8, 0, 0), about=(0, y, 2))
    a.box("bulge", "tail", (-3.75, 3.75, y - 0.7, y + 2.6, 3.9, 8.4), back, tilt=(8, 0, 0), about=(0, y, 2))
    a.box("round", "tail", (-2.25, 2.25, y - 0.8, y + 2.7, 2.4, 10.4), back, tilt=(8, 0, 0), about=(0, y, 2))
    a.pair("spinner", "tail", (0.1, 1.1, y - 1.2, y - 0.2, 9.6, 11.1), lambda t: ("deep", 0.5), tilt=(8, 0, 0), about=(0, y, 2), grow=-0.15)

    rad = math.radians
    for k, (turn, first, second) in enumerate(LEGS):
        hip = (2.2 * min(1.0, 0.75 + 0.25 * math.sin(rad(turn))), y - 0.2, (-2.1, -0.8, 0.5, 1.5)[k])
        out, along = math.sin(rad(turn)), -math.cos(rad(turn))
        knee = (hip[0] + first * math.cos(rad(UP)) * out, hip[1] + first * math.sin(rad(UP)), hip[2] + first * math.cos(rad(UP)) * along)
        for s, sign in (("r", 1), ("l", -1)):
            a.bone(f"leg{k}_{s}", "body", (sign * hip[0], *hip[1:]))
            a.bone(f"shin{k}_{s}", f"leg{k}_{s}", (sign * knee[0], *knee[1:]))
        band = lambda t, n: ("pale" if (t.ffront if side(t) else t.frow) < 2 or n and (t.ffront if side(t) else t.frow) in (7, 8) else "coat", 0.56)
        # Each part lies along -Z, then is raised, or lowered, and turned to its side.
        a.pair(f"thigh{k}", f"leg{k}_r", (hip[0] - 0.75, hip[0] + 0.75, hip[1] - 0.75, hip[1] + 0.75, hip[2] - first - 0.4, hip[2] + 0.4),
               lambda t: band(t, False), tilt=(UP, -turn, 0), about=hip)
        a.pair(f"shin{k}_", f"shin{k}_r", (knee[0] - 0.5, knee[0] + 0.5, knee[1] - 0.5, knee[1] + 0.5, knee[2] - second * 0.62, knee[2] + 0.5),
               lambda t: band(t, True), tilt=(-DOWN, -turn, 0), about=knee)
        a.pair(f"tip{k}", f"shin{k}_r", (knee[0] - 0.5, knee[0] + 0.5, knee[1] - 0.5, knee[1] + 0.5, knee[2] - second, knee[2] - second * 0.5),
               lambda t: ("deep", 0.5), tilt=(-DOWN, -turn, 0), about=knee, grow=-0.12)
    a.gait = dict(spider=True, walk=20, run=26, bob=0)
    return a


def treads(u, holds=0.6):
    """(how far ahead a foot is, 1 to -1, how high, 0 to 1) of one that lands at 0 and holds the ground for `holds` of a turn: it goes back evenly, and
    comes forward by a curve."""
    s = u / (2 * math.pi) % 1.0
    if s < holds:
        return 1 - 2 * s / holds, 0.0
    s = (s - holds) / (1 - holds)
    back = -2 * (1 - holds) / holds
    return (2 * s ** 3 - 3 * s ** 2 + 1) * -1 + (s ** 3 - 2 * s ** 2 + s) * back + (3 * s ** 2 - 2 * s ** 3) + (s ** 3 - s ** 2) * back, math.sin(math.pi * s) ** 1.2


def spider_ways(a, wave):
    def steps(length, swing, lift, bob):
        # Four feet on the ground, four in the air: each leg against the one before it and the one across.
        t = {"body": {"position": wave(length, lambda u: (0, bob * math.sin(2 * u), 0))}, "tail": {"rotation": wave(length, lambda u: (2 * math.sin(2 * u), 2 * math.sin(u), 0))}}
        for k in range(4):
            for s, sign in (("r", 1), ("l", -1)):
                late = math.pi * ((k + (s == "l")) % 2) + 0.25 * k
                up = lambda u, l=late: max(0.0, -math.sin(u + l))
                if getattr(a, "tried", False):
                    # A foot on the ground goes back as fast as the body goes on.
                    up = lambda u, l=late: treads(u + l)[1]
                    t[f"leg{k}_{s}"] = {"rotation": wave(length, lambda u, l=late, g=sign: (0, g * swing * treads(u + l)[0], g * lift * treads(u + l)[1]), 30)}
                    t[f"shin{k}_{s}"] = {"rotation": wave(length, lambda u, g=sign, h=up: (0, 0, g * 0.7 * lift * h(u)), 30)}
                    continue
                t[f"leg{k}_{s}"] = {"rotation": wave(length, lambda u, l=late, g=sign, h=up: (0, g * swing * math.cos(u + l), g * lift * h(u)))}
                t[f"shin{k}_{s}"] = {"rotation": wave(length, lambda u, g=sign, h=up: (0, 0, g * 0.7 * lift * h(u)))}
        for s, sign in (("r", 1), ("l", -1)):
            t[f"palp_{s}"] = {"rotation": wave(length, lambda u, g=sign: (8 * math.sin(2 * u + g), 6 * g, 0))}
        return t
    breath = lambda deep, low=0.0: {"position": wave(4.0, lambda u: (0, low + deep * math.sin(u), 0))}
    idle = {"body": breath(0.12), "tail": {"rotation": wave(4.0, lambda u: (1.5 * math.sin(2 * u), 0, 0))}}
    for s, sign in (("r", 1), ("l", -1)):
        idle[f"palp_{s}"] = {"rotation": wave(4.0, lambda u, g=sign: (16 * max(0.0, math.sin(3 * u + (g < 0) * 2)), 0, 0), 32)}
        idle[f"leg0_{s}"] = {"rotation": wave(4.0, lambda u, g=sign: (0, 0, g * 14 * max(0.0, math.sin(u + (g < 0) * math.pi)) ** 4), 32)}
    clips = [("idle", 4.0, idle), ("walk", 0.8, steps(0.8, 17, 20, 0.15)), ("run", 0.45, steps(0.45, 23, 24, 0.25))]

    # Drawn in, its legs folded over it.
    def folded(low, much, deep):
        t = {"body": breath(deep, low)}
        for k in range(4):
            for s, sign in (("r", 1), ("l", -1)):
                t[f"leg{k}_{s}"] = {"rotation": still((0, 0, sign * much))}
                t[f"shin{k}_{s}"] = {"rotation": still((0, 0, -sign * 1.35 * much))}
        return t
    # Up on its rear legs, its front ones high, its fangs shown: it warns.
    rears = {"body": {"rotation": wave(1.6, lambda u: (24 + 2 * math.sin(3 * u), 0, 0)), "position": still((0, 1.9, 0), 1.6)}, "tail": {"rotation": still((-24, 0, 0), 1.6)}}
    for s, sign in (("r", 1), ("l", -1)):
        for k, high in ((0, 52), (1, 34)):
            rears[f"leg{k}_{s}"] = {"rotation": wave(1.6, lambda u, g=sign, h=high: (0, g * 10, g * (h + 6 * math.sin(3 * u + g))))}
            rears[f"shin{k}_{s}"] = {"rotation": still((0, 0, sign * 0.9 * high), 1.6)}
        for k in (2, 3):
            rears[f"leg{k}_{s}"] = {"rotation": still((-22, 0, 0), 1.6)}
        rears[f"palp_{s}"] = {"rotation": still((26, 0, 0), 1.6)}
    # Thrown forward on what is before it, its fangs down, then back.
    keys = lambda *said: [(0, (0, 0, 0)), *said, (1.0, (0, 0, 0))]
    bites = {"body": {"rotation": keys((0.18, (16, 0, 0)), (0.3, (-10, 0, 0)), (0.42, (-10, 0, 0)), (0.7, (0, 0, 0))), "position": keys((0.18, (0, 0.6, 1.4)), (0.3, (0, -0.2, -3)), (0.42, (0, -0.2, -3)), (0.7, (0, 0, -0.4)))}}
    for s, sign in (("r", 1), ("l", -1)):
        bites[f"leg0_{s}"] = {"rotation": keys((0.18, (0, 0, sign * 44)), (0.3, (0, sign * 12, sign * 6)), (0.42, (0, sign * 12, sign * 4)), (0.75, (0, 0, 0)))}
    eats = {"head": {"rotation": wave(1.2, lambda u: (-8 + 5 * math.sin(2 * u), 0, 0))}, "body": {"rotation": still((-7, 0, 0), 1.2)}}
    for s, sign in (("r", 1), ("l", -1)):
        eats[f"palp_{s}"] = {"rotation": wave(1.2, lambda u, g=sign: (-12 + 20 * math.sin(2 * u + g), 0, 0))}
    # On its thread: its legs drawn up around it, turning slowly.
    hangs = folded(0.0, 30, 0.1)
    hangs["body"] = {"rotation": wave(4.0, lambda u: (-80, 12 * math.sin(u), 0)), "position": wave(4.0, lambda u: (0, 0.3 * math.sin(u), 0))}
    return clips, [("graze", 1.2, True, eats), ("lie", 4.0, True, folded(-1.6, 16, 0.05)), ("sleep", 4.0, True, folded(-2.2, 30, 0.04)), ("warn", 1.6, True, rears), ("bite", 1.0, True, bites), ("hang", 4.0, True, hangs)]


def all_climbers():
    return [on_grid(a) for a in (squirrel(), spider())]
