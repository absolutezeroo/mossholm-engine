"""The wings of the animals that fly, and their clips. A wing is two plates: the arm, and the hand with its long feathers,
which lies under the arm while the wing is folded along the flank and slides out as it opens. `wings` makes them, `flights`
the clips `fly` and `glide`, `perched` what such an animal does where it stands. The game knows nothing of this: clips move bones.
"""
import math

import numpy as np

from gltf import quat


def times(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz)


def back(q):
    return (-q[0], -q[1], -q[2], q[3])


def turned(q, v):
    return np.array(times(times(q, (*v, 0.0)), back(q))[:3])


def wings(a, at, arm, hand, paint, lean=0.0, fingers=(), shown=0.35, thin=1.0, roll=0.0):
    """A wing on each side of the bone `body`, folded: `at` its shoulder, `arm` and `hand` how long and how wide each is,
    `lean` how far its end hangs below its shoulder and `roll` how flat it lies on the back, in degrees, `fingers` how far each long feather goes past the hand, the first
    at the front edge. `shown`: the share of the arm that the hand begins at."""
    x, y, z = at
    turn, begin = quat(lean, 0, roll), shown * arm[0]
    wrist = np.array(at) + turned(turn, (0, 0, begin))
    for side, s in (("r", 1), ("l", -1)):
        a.bone(f"wing_{side}", "body", (s * x, y, z))
        a.bone(f"hand_{side}", f"wing_{side}", (s * wrist[0], *wrist[1:]))
    tilt = dict(tilt=(lean, 0, roll), about=at)
    front, rear = 0.35 * arm[1], 0.65 * arm[1]
    a.pair("armplate", "wing_r", (x, x + thin, y - front, y + rear, z - 0.6, z + arm[0]), paint, **tilt)
    lead, trail = 0.3 * hand[1], 0.7 * hand[1]
    inner = (x - 0.1, x + thin - 0.12)
    a.pair("handplate", "hand_r", (*inner, y - lead, y + trail, z + begin, z + begin + hand[0]), paint, **tilt)
    wide = hand[1] / max(len(fingers), 1)
    for k, long in enumerate(fingers):
        low = y - lead + k * wide
        a.pair(f"feather{k}", "hand_r", (*inner, low, low + wide - 0.12, z + begin + hand[0] - 0.4, z + begin + hand[0] + long), paint, **tilt)
    a.wing = dict(slide=arm[0] - begin - 0.6, turn={s: quat(lean, 0, s * roll) for s in (1, -1)}, at=at, arm=arm, hand=hand, begin=begin)


def place(a, t):
    """Where a texel of a wing is: 0 to 1 from the shoulder to the end of its plate, and from the front edge to the rear one."""
    w, name = a.wing, t.box.name
    x, y, z = w["at"]
    long, wide, begin, front = (*w["arm"], 0.0, 0.35) if name.startswith("arm") else (*w["hand"], w["begin"], 0.3)
    return (t.z - z - begin) / long, (t.y - y + front * wide) / wide


def spread(a, side, level, beat, sweep, bend, lift):
    """The keys of one wing that is open: `beat` its angle above the horizon, `bend` that of its hand on it, in degrees."""
    s = 1 if side == "r" else -1
    w, turn = a.wing, a.wing["turn"][s]
    body = back(quat(level, 0, 0))
    wing = times(times(body, quat(90 - sweep, 0, s * (90 + beat))), back(turn))
    hand = times(times(turn, quat(0, s * bend, 0)), back(turn))
    return wing, tuple(turned(body, (0, lift, 0))), hand, tuple(turned(turn, (0, 0, w["slide"])))


def flights(a, wave):
    """[(name, seconds, loops, tracks)]: `fly`, its wings beating, and `glide`, held out."""
    g = a.gait["flight"]
    level, lift = -g.get("level", 0), g.get("lift", 0)
    names = {b for b, *_ in a.bones}

    tried = getattr(a, "tried", False)

    def clip(length, beat, sweep, bend, bob, steps):
        tracks = {}
        plain = wave
        if tried:
            # Down with the weight of the animal on its wings, slower than they come up.
            goes, steps = lambda u: u + 0.22 * (math.cos(u) - 1), steps + 4
            beat, sweep, bend = (lambda u, f=f: f(goes(u)) for f in (beat, sweep, bend))
        for side in "rl":
            keys = [spread(a, side, level, beat(u), sweep(u), bend(u), lift) for u in (2 * math.pi * k / steps for k in range(steps + 1))]
            at = [round(length * k / steps, 5) for k in range(steps + 1)]
            tracks[f"wing_{side}"] = {"quat": [(t, k[0]) for t, k in zip(at, keys)], "position": [(t, k[1]) for t, k in zip(at, keys)]}
            tracks[f"hand_{side}"] = {"quat": [(t, k[2]) for t, k in zip(at, keys)], "position": [(t, k[3]) for t, k in zip(at, keys)]}
        rise = g.get("rise", 0)
        tracks["body"] = {"rotation": [(0, (level, 0, 0)), (length, (level, 0, 0))], "position": wave(length, lambda u: (0, rise + bob * math.sin(u), 0))}
        if tried:
            # It is lifted as they go down: lowest in the middle of a stroke, highest as they come up.
            rides = lambda u: -1.2 * bob * math.sin(goes(u) - 0.35)
            tracks["body"]["position"] = plain(length, lambda u: (0, rise + rides(u), 0), steps)
        # Its head stays level, its neck drawn in.
        neck = g.get("neck", 0)
        held = {"head": -level - neck, "neck": neck} if "neck" in names else {"head": -level}
        for bone, turn in held.items():
            if bone in names:
                tracks[bone] = {"rotation": [(0, (turn, 0, 0)), (length, (turn, 0, 0))]}
                if bone == "neck":
                    tracks[bone]["position"] = [(0, g["drawn"]), (length, g["drawn"])]
        if tried and held:
            # Its eyes stay where they are as it is carried up and down.
            bone, at = ("neck", g["drawn"]) if "neck" in names else ("head", (0, 0, 0))
            if bone in names:
                tracks[bone]["position"] = plain(length, lambda u: (at[0], at[1] - 0.75 * rides(u), at[2]), steps)
        if "tail" in names:
            tracks["tail"] = {"rotation": wave(length, lambda u: (g.get("tail", 0) + 3 * math.sin(u), 0, 0))}
        for name, *_ in a.legs:
            for side in "rl":
                # Trailing behind it, or folded under it.
                high, low = (-82 - level, 0) if g.get("trails") else (62 - level, -150)
                tracks[f"{name}_{side}"] = {"rotation": [(0, (high, 0, 0)), (length, (high, 0, 0))]}
                tracks[f"{name}_low_{side}"] = {"rotation": [(0, (low, 0, 0)), (length, (low, 0, 0))]}
                tracks[f"{name}_bend_{side}"] = {"rotation": [(0, (low / 2, 0, 0)), (length, (low / 2, 0, 0))]}
                if f"foot_{side}" in names:
                    toes = -70 if g.get("trails") else 40
                    tracks[f"foot_{side}"] = {"rotation": [(0, (toes, 0, 0)), (length, (toes, 0, 0))]}
        return tracks
    up, down = g["up"], g["down"]
    middle, wide = (up - down) / 2, (up + down) / 2
    # The hand trails the arm: it hangs behind each stroke, and is drawn back as the wing goes up.
    beats = clip(g["beat"], lambda u: middle + wide * math.cos(u), lambda u: g.get("sweep", 4) + 9 * max(0.0, -math.sin(u)) * -1 + 9,
                 lambda u: -0.55 * wide * math.cos(u - 0.9) * -1 - (0.6 if tried else 0.35) * wide * max(0.0, -math.sin(u)), g.get("bob", 0.4), 20)
    held = g.get("held", 7)
    glides = clip(3.0, lambda u: held + 1.5 * math.sin(u), lambda u: g.get("sweep", 4) + 1.0 * math.sin(u), lambda u: 4 + 1.5 * math.sin(u + 1), 0.15, 12)
    return [("fly", g["beat"], True, beats), ("glide", 3.0, True, glides)]


# ------------------------------------------------------------------ where it stands
def still(turn, length=4.0):
    return [(0, turn), (length, turn)]


def looks_behind(length, far):
    """Its head round to one side, held there, then to the other."""
    turn = 0.4 * length
    # By the front: between two keys a bone takes the shortest way, which is over its back.
    return [(0, (0, 0, 0)), (0.5, (0, far, 0)), (turn, (0, far, 0)), (turn + 0.4, (0, 0, 0)), (turn + 0.8, (0, -far, 0)),
            (0.85 * length, (0, -far, 0)), (length, (0, 0, 0))]


def perched(a, wave):
    """{name: (seconds, tracks)} of its own: they go before those that every animal has."""
    g, names, out = a.gait["flight"], {b for b, *_ in a.bones}, {}
    nod = "neck" if "neck" in names else "head"
    low = g.get("crouch", 0.8)
    if a.legs and not g.get("hangs"):
        # It settles on its feet, its head drawn in: turned over its back, or straight ahead with its lids down.
        settled = {"body": {"position": wave(4.0, lambda u: (0, -low + 0.08 * math.sin(u), 0))}}
        for name, top, knee, _ in a.legs:
            # As much shorter as the body is lower.
            fold = math.degrees(math.acos(max(1 - low / max(top, 0.1), -1)))
            for side in "rl":
                settled[f"{name}_{side}"] = {"rotation": still((fold, 0, 0))}
                settled[f"{name}_low_{side}"] = {"rotation": still((-2 * fold, 0, 0))}
                settled[f"{name}_bend_{side}"] = {"rotation": still((-fold, 0, 0))}
                settled[f"foot_{side}"] = {"rotation": still((fold, 0, 0))}
        if "lids" in names:
            sleeps = {**settled, "head": {"rotation": still((-6, 0, 0)), "position": still((0, -0.5, 0))}, "lids": {"position": still((0, 0, -0.35))}}
        else:
            tucked = {"head": {"rotation": still((0, 158, 0)), "position": still((0, -0.8, 1.2))}}
            if nod == "neck":
                tucked = {"neck": {"rotation": still((26, 0, 0)), "position": still((0, -0.6, 0))}, "head": {"rotation": still((-26, 150, 0))}}
            sleeps = {**settled, **tucked}
        out["sleep"] = (4.0, sleeps)
        out["lie"] = (4.0, settled)
        out["preen"] = (2.4, {nod: {"rotation": wave(2.4, lambda u: (-14 - 8 * math.sin(4 * u), 118 * math.sin(u / 2) ** 0.5 if u < 6.28 else 0, 0), 24)}})
    if "lids" in names:
        out["swivel"] = (5.0, {"head": {"rotation": looks_behind(5.0, 150)}})
        out.pop("preen", None)
    if g.get("claws"):
        # Its talons thrown forward, its body thrown back.
        reach = lambda k: [(0, (0, 0, 0)), (0.22, (k, 0, 0)), (0.42, (k, 0, 0)), (0.8, (0, 0, 0)), (1.0, (0, 0, 0))]
        out["claw"] = (1.0, {"body": {"rotation": reach(24)}, "head": {"rotation": reach(-20)},
                             **{f"{name}_{side}": {"rotation": reach(48)} for name, *_ in a.legs for side in "rl"}})
    if g.get("drums"):
        def blow(u):
            # Bursts: six blows into the wood under its feet, then it listens; it begins as it ends, for it goes round.
            n = u / (2 * math.pi) * 16
            if n == 0:
                return -54, 0, 0
            return (-80 if int(n * 2) % 2 else -62, 0, 0) if n < 7 else (-54, 16 * math.sin((n - 7) / 9 * 2 * math.pi), 0)
        # Drawn along a trunk, which its feet are on: flat against it, held off by its tail.
        flat = 16 - g.get("rest", 45)

        def held(seconds, turn=0, hop=0):
            legs = {f"{name}_{side}": {"rotation": wave(seconds, lambda u: (-flat + turn * math.sin(u), 0, 0))} for name, *_ in a.legs for side in "rl"}
            return {"body": {"rotation": still((flat, 0, 0), seconds), "position": wave(seconds, lambda u: (0, hop * (1 - math.cos(u)) / 2, 0))},
                    "head": {"rotation": still((-flat - 8, 0, 0), seconds)}, "tail": {"rotation": wave(seconds, lambda u: (10 - turn / 3 * math.sin(u), 0, 0))}, **legs}
        out["drum"] = (2.0, {**held(2.0), "head": {"rotation": [(t, (r[0] - flat, r[1], 0)) for t, r in wave(2.0, blow, 64)]}})
        looks = {"head": {"rotation": wave(4.0, lambda u: (-flat - 8 + 5 * math.sin(2 * u), 26 * math.sin(u), 0))}}
        out["cling"] = (4.0, {**held(4.0), **looks})
        out["climb"] = (0.4, held(0.4, 24, 0.7))
    if g.get("stabs"):
        def shoot(k):
            return [(0, (0, 0, 0)), (0.25, (0.35 * k * -1, 0, 0)), (0.36, (k, 0, 0)), (0.5, (k, 0, 0)), (1.0, (0, 0, 0)), (1.2, (0, 0, 0))]
        out["stab"] = (1.2, {"neck": {"rotation": shoot(-66)}, "head": {"rotation": shoot(22)}, "body": {"rotation": shoot(-14)},
                             **{f"{name}_{side}": {"rotation": shoot(14)} for name, *_ in a.legs for side in "rl"}})
        out["one_leg"] = (4.0, {"foot_r": {"rotation": still((-50, 0, 0))}, "leg_r": {"rotation": still((70, 0, 0))}, "leg_low_r": {"rotation": still((-128, 0, 0))}, "leg_bend_r": {"rotation": still((-64, 0, 0))},
                                "body": {"position": wave(4.0, lambda u: (0, 0.06 * math.sin(u), 0))}, "neck": {"rotation": still((16, 0, 0))}, "head": {"rotation": still((-16, 0, 0))}})
    if g.get("hangs"):
        # Straight on its feet, its wings round it: drawn upside down under what it holds on to, it hangs head down.
        out["sleep"] = (4.0, {"body": {"rotation": wave(4.0, lambda u: (-16 + 2.5 * math.sin(u), 0, 0))}, "head": {"rotation": still((-22, 0, 0))}})
        out["lie"] = (4.0, {"body": {"rotation": still((-9, 0, 0)), "position": wave(4.0, lambda u: (0, -0.4 + 0.08 * math.sin(u), 0))},
                            "head": {"rotation": still((-12, 0, 0))}})
        out["graze"] = (1.4, {"head": {"rotation": wave(1.4, lambda u: (-24 + 14 * math.sin(3 * u), 0, 0))}})
    if g.get("sips"):
        out["graze"] = (1.2, {"body": {"rotation": still((-16, 0, 0), 1.2), "position": wave(1.2, lambda u: (0, -0.3 + 0.1 * math.sin(2 * u), 0))},
                              "head": {"rotation": wave(1.2, lambda u: (-16 + 8 * math.sin(3 * u), 0, 0))}})
        out["lie"] = out["sleep"] = (4.0, {"head": {"rotation": still((-14, 0, 0))}, "body": {"position": wave(4.0, lambda u: (0, -0.5 + 0.05 * math.sin(u), 0))}})
        out["sting"] = (0.8, {"body": {"rotation": [(0, (0, 0, 0)), (0.2, (34, 0, 0)), (0.35, (52, 0, 0)), (0.8, (0, 0, 0))],
                                       "position": [(0, (0, 0, 0)), (0.35, (0, 0.6, -1.4)), (0.8, (0, 0, 0))]}})
    return out
