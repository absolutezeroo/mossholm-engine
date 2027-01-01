"""Animation clips of the player character, keyed in degrees per bone (Blockbench convention).

Ported from the voxel humanoid's generator (tools/voxel_models/humanoid.py, retired at step CH5 of
docs/specs/characters.md). A rotation (x, y, z) is the quaternion qz * qy * qx of those angles, a
position is in Blockbench units (1/16 block) added to the bone's rest translation: what the old
Blockbench export wrote (checked on its body.glb). Signs: +X on a hanging limb swings it forward
(-Z), -X on `body` leans it forward, +Z on `arm_r` lifts it outward.


What people do comes from motions fitted to this body (`motions/`, written by `mocap.py`): their tracks give
quaternions (`quat`) in place of angles.
"""
import json, math, os

import numpy as np

import gait

HERE = os.path.dirname(os.path.abspath(__file__))

def sampled(length, fn, step=0.05):
    n = round(length / step)
    tracks = {}
    for k in range(n + 1):
        for g, chans in fn(2 * math.pi * (k % n) / n).items():
            for ch, val in chans.items():
                tracks.setdefault(g, {}).setdefault(ch, []).append((round(k * step, 4), val))
    return tracks


def keyed(frames):
    pairs = {(g, ch) for _, fr in frames for g, chs in fr.items() for ch in chs}
    tracks = {}
    for g, ch in pairs:
        for t, fr in frames:
            tracks.setdefault(g, {}).setdefault(ch, []).append((t, fr.get(g, {}).get(ch, (0, 0, 0))))
    return tracks


pos = lambda v: max(0.0, v)


def motion(name):
    """(length, tracks) of a fitted motion."""
    with open(os.path.join(HERE, "motions", name + ".json"), encoding="utf-8") as fh:
        doc = json.load(fh)
    tracks = {bone: {chan: [(t, tuple(v)) for t, v in keys] for chan, keys in chans.items()}
              for bone, chans in doc["tracks"].items()}
    STRIDES[name] = doc["stride"]
    return doc["length"], tracks


STRIDES = {}  # blocks a cycle, of the motions that go somewhere


def times(a, b):
    """The quaternion `a` after `b`."""
    (ax, ay, az, aw), (bx, by, bz, bw) = a, b
    return np.array([aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
                     aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz])


# Layered over whatever the body does: the right arm is taken over, the trunk and the head turned from where
# the clip below holds them, the legs left alone. A fitted stroke, its time drawn again: back up, a fast
# strike, a short hold. The game fits the pace so that the contact, at 0.24 s (`SWING_CONTACT`, written in
# `assets/animations/player.ron`), is the block's break.
STROKE = [(0.0, 0.62), (0.15, 1.0), (0.24, 1.135), (0.3, 1.31), (0.45, 1.587)]  # ours, the motion's
TRUNK_SHARE = 0.55  # a miner that walks turns less than one that stands


def stroke():
    length, tracks = motion("chop")

    def held(bone, t):
        keys = tracks[bone]["quat"]
        t %= length
        k = max(i for i, (at, _) in enumerate(keys) if at <= t)
        (t0, a), (t1, b) = keys[k], keys[min(k + 1, len(keys) - 1)]
        a, b = np.array(a), np.array(b)
        b = -b if a @ b < 0 else b
        q = a + (b - a) * (0 if t1 == t0 else (t - t0) / (t1 - t0))
        return q / np.linalg.norm(q)

    def less(q):
        q = q if q[3] > 0 else -q
        q = np.array([0, 0, 0, 1.0]) * (1 - TRUNK_SHARE) + q * TRUNK_SHARE
        return q / np.linalg.norm(q)

    out = {}
    for k in range(31):
        t = 0.015 * (k % 30)
        (t0, s0), (t1, s1) = next(pair for pair in zip(STROKE, STROKE[1:]) if pair[0][0] <= t < pair[1][0])
        at = s0 + (s1 - s0) * (t - t0) / (t1 - t0)
        # The trunk takes the turn of the hips, which stay with the legs.
        pose = {"body": less(times(held("hips", at), held("body", at))), "chest": less(held("chest", at)),
                "head": less(held("head", at))}
        pose.update({bone: held(bone, at) for bone in ("shoulder_r", "arm_r", "forearm_r", "hand_r")})
        for bone, q in pose.items():
            keys = out.setdefault(bone, {}).setdefault("quat", [])
            if keys and q @ np.array(keys[-1][1]) < 0 and k < 30:
                q = -q
            keys.append((round(0.015 * k, 5), tuple(round(float(v), 5) for v in q)))
    for chans in out.values():
        chans["quat"][-1] = (0.45, chans["quat"][0][1])
    return out


BREAK = stroke()
# A block goes down in front: the hand reaches out at half height, and comes back.
PLACE = keyed([
    (0.0, {"arm_r": {"rotation": (30, 0, 0)}, "forearm_r": {"rotation": (45, 0, 0)}}),
    (0.12, {"arm_r": {"rotation": (72, 6, 0)}, "forearm_r": {"rotation": (8, 0, 0)},
            "body": {"rotation": (-4, 7, 0)}, "head": {"rotation": (3, -6, 0)}}),
    (0.3, {"arm_r": {"rotation": (30, 0, 0)}, "forearm_r": {"rotation": (45, 0, 0)}}),
])
# Added to what the arm does: the forearm up, so that what the hand holds clears the leg.
HOLD = keyed([(0.0, {"arm_r": {"rotation": (2, 0, 4)}, "forearm_r": {"rotation": (14, 0, 0)}}),
              (1.0, {"arm_r": {"rotation": (2, 0, 4)}, "forearm_r": {"rotation": (14, 0, 0)}})])


# ---- What the player sees of its own arm in first person: held from the eyes, as a character that
# stands and looks ahead sees its own arm. As long as the clip the others see, touching at the same time.
def seen(arm, moved, forearm):
    return {"arm_r": {"rotation": arm, "position": moved}, "forearm_r": {"rotation": forearm}}


HOLD_SEEN = seen((62, -6, 0), (1, -1.5, -5), (38, 0, 0))
HOLD_FP = keyed([(0.0, HOLD_SEEN), (1.0, HOLD_SEEN)])
# Up to the right, then down to the middle of the view.
BREAK_LOW = seen((60, -2, 8), (1, -1.8, -5), (36, 0, 0))
BREAK_FP = keyed([(0.0, BREAK_LOW), (0.08, seen((82, -8, -14), (2, -0.5, -5), (48, 0, 0))),
                  (0.16, seen((84, -8, -16), (2, -0.4, -5), (50, 0, 0))),
                  (0.24, seen((66, 12, 30), (0.5, -1.8, -5.5), (18, 0, 0))),
                  (0.31, seen((58, 14, 40), (0.3, -2.3, -5.7), (14, 0, 0))), (0.45, BREAK_LOW)])
PLACE_FP = keyed([(0.0, HOLD_SEEN), (0.12, seen((66, 12, 10), (0.5, -2, -7), (10, 0, 0))), (0.3, HOLD_SEEN)])

# ---- Blows of a blade (ADR 0101), layered as the stroke above: each touches at its contact, which the game fits to
# when the blow lands. The arm is out in front, turned about the shoulder by its second angle, to the left when it is
# above 0; the wrist lays the blade along the arm. The body goes ahead of the arm and the head stays on the target.
def blow(arm, forearm, wrist, turn, lean=-4):
    return {"arm_r": {"rotation": arm}, "forearm_r": {"rotation": (forearm, 0, 0)}, "hand_r": {"rotation": (wrist, 0, 0)},
            "body": {"rotation": (lean, turn * 0.55, 0)}, "chest": {"rotation": (0, turn * 0.45, 0)},
            "head": {"rotation": (-lean * 0.6, -turn * 0.8, 0)}}


# From the upper right to the lower left.
CUT_READY = blow((58, -28, 0), 48, -10, -8, -2)
CUT = keyed([(0.0, CUT_READY), (0.08, blow((104, -62, 0), 52, -8, -24)), (0.16, blow((78, 6, 0), 8, -58, 12, -7)),
             (0.23, blow((52, 52, 0), 14, -48, 26, -7)), (0.31, blow((48, 48, 0), 26, -30, 20, -5)), (0.46, CUT_READY)])
# Back from the lower left to the upper right.
BACK_READY = blow((52, 30, 0), 42, -20, 10, -2)
CUT_BACK = keyed([(0.0, BACK_READY), (0.08, blow((50, 62, 0), 46, -20, 28)), (0.16, blow((80, 8, 0), 8, -58, -2, -6)),
                  (0.23, blow((100, -48, 0), 16, -44, -24, -3)), (0.31, blow((96, -44, 0), 30, -28, -20, -2)), (0.46, BACK_READY)])
# Drawn far back, then all the way around at the height of the chest.
SWEEP_READY = blow((62, -40, 0), 44, -12, -12, -2)
SWEEP = keyed([(0.0, SWEEP_READY), (0.16, blow((84, -92, 0), 34, -30, -44, 2)), (0.21, blow((84, -84, 0), 26, -40, -40, -2)),
               (0.3, blow((82, 8, 0), 4, -66, 16, -9)), (0.39, blow((86, 56, 0), 10, -56, 44, -8)),
               (0.5, blow((78, 50, 0), 24, -34, 36, -5)), (0.8, SWEEP_READY)])
# The same as its own player sees them.
CUT_SEEN = seen((64, -10, -6), (1.5, -1.4, -5), (40, 0, 0))
CUT_FP = keyed([(0.0, CUT_SEEN), (0.08, seen((84, -26, -28), (3.2, -0.5, -5), (46, 0, 0))),
                (0.16, seen((70, 14, 26), (0.4, -1.4, -6), (16, 0, 0))), (0.23, seen((58, 38, 48), (-1.8, -2.4, -5.6), (14, 0, 0))),
                (0.31, seen((54, 34, 46), (-1.4, -3, -5.4), (22, 0, 0))), (0.46, CUT_SEEN)])
BACK_SEEN = seen((60, 20, 26), (-0.4, -1.8, -5), (38, 0, 0))
CUT_BACK_FP = keyed([(0.0, BACK_SEEN), (0.08, seen((58, 42, 48), (-2.2, -2, -5.2), (42, 0, 0))),
                     (0.16, seen((70, 8, 6), (0.6, -1.4, -6), (16, 0, 0))), (0.23, seen((80, -26, -34), (3.2, -0.8, -5.4), (20, 0, 0))),
                     (0.31, seen((78, -24, -30), (3, -1.2, -5.2), (30, 0, 0))), (0.46, BACK_SEEN)])
SWEEP_SEEN = seen((66, -14, -14), (2, -1.2, -5), (40, 0, 0))
SWEEP_FP = keyed([(0.0, SWEEP_SEEN), (0.16, seen((76, -40, -44), (4.4, -0.6, -4.6), (40, 0, 0))),
                  (0.21, seen((76, -38, -42), (4.2, -0.6, -4.8), (34, 0, 0))), (0.3, seen((72, 12, 34), (0.2, -1.2, -6.4), (12, 0, 0))),
                  (0.39, seen((66, 52, 58), (-3, -1.8, -5.6), (12, 0, 0))), (0.5, seen((60, 46, 54), (-2.4, -3, -5.2), (24, 0, 0))),
                  (0.8, SWEEP_SEEN)])



# ---- What is held is consumed (ADR 0086): over whatever the body does, for as long as the item takes. The
# angles put the middle of what the hand holds at the mouth, its top up (eaten) or towards the face (drunk).
def taken(head, chest, arm, forearm, hand):
    return {bone: {"rotation": turn} for bone, turn in
            (("head", head), ("chest", chest), ("arm_r", arm), ("forearm_r", (forearm, 0, 0)), ("hand_r", hand))}


EAT_UP = taken((-6, 8, 0), (-3, 8, 0), (55, 24, 6), 48, (3, 7, -3))
EAT = keyed([(0.0, EAT_UP), (0.2, taken((-12, 8, 0), (-3, 8, 0), (50, 24, 2), 43, (5, 6, -3))), (0.4, EAT_UP)])
DRINK_UP = taken((12, 5, 0), (2, 6, 0), (66, 18, 13), 45, (11, 17, -3))
DRINK = keyed([(0.0, DRINK_UP), (0.4, taken((17, 5, 0), (3, 6, 0), (69, 15, 16), 46, (11, 20, -2))), (0.8, DRINK_UP)])


def taken_seen(arm, moved, forearm, hand):
    return {**seen(arm, moved, (forearm, 0, 0)), "hand_r": {"rotation": hand}}


EAT_SEEN = taken_seen((63, 24, 2), (-1, -1.5, -5), 48, (-3, 0, -6))
EAT_FP = keyed([(0.0, EAT_SEEN), (0.2, taken_seen((64, 24, 5), (-1, -1, -4.5), 53, (-2, 0, -6))), (0.4, EAT_SEEN)])
DRINK_SEEN = taken_seen((76, 22, 12), (-1, -1, -4.5), 40, (8, 0, -6))
DRINK_FP = keyed([(0.0, DRINK_SEEN), (0.4, taken_seen((84, 17, 22), (-1, -0.5, -4), 37, (18, 0, -5))), (0.8, DRINK_SEEN)])


def rots(root=None, **bones):
    frame = {bone: {"rotation": turn} for bone, turn in bones.items()}
    if root:
        frame["root"] = {"position": root}
    return frame


# ---- What is held is drawn before it is let go (ADR 0106): from the start of the clip to its end as it gathers its
# power, which it then keeps. A bow is held out by the right hand while the left one pulls to the cheek; anything
# else goes back over the shoulder, to be thrown.
def drawn(head, chest, arm, forearm, **others):
    return rots(head=head, chest=chest, arm_r=arm, forearm_r=(forearm, 0, 0), **others)


PULL_BOW = keyed([
    (0.0, drawn((0, -6, 0), (0, 6, 0), (70, 8, 0), 12, arm_l=(62, -34, 0), forearm_l=(26, 0, 0))),
    (0.25, drawn((0, -16, 0), (0, 16, 0), (82, -12, 0), 4, arm_l=(76, -30, -8), forearm_l=(46, 0, 0))),
    (1.0, drawn((2, -30, 0), (0, 30, 0), (87, -28, 0), 0, arm_l=(74, 34, -34), forearm_l=(118, 0, 0))),
])
PULL_BOW_FP = keyed([
    (0.0, seen((66, 2, 0), (0, -1.5, -5), (30, 0, 0))),
    (0.25, seen((76, 6, 2), (-1.4, -1, -6), (16, 0, 0))),
    (1.0, seen((79, 8, 3), (-2.2, -0.8, -5.4), (13, 0, 0))),
])
AIM = keyed([
    (0.0, drawn((0, 4, 0), (0, -4, 0), (60, 0, 8), 40)),
    (0.3, drawn((0, 20, 0), (4, -20, 0), (128, 0, 20), 62, arm_l=(38, 14, -6), forearm_l=(20, 0, 0))),
    (1.0, drawn((-2, 28, 0), (8, -28, 0), (140, 0, 26), 74, arm_l=(52, 18, -6), forearm_l=(14, 0, 0))),
])
AIM_FP = keyed([
    (0.0, seen((66, -4, -2), (1, -1.5, -5), (40, 0, 0))),
    (0.3, seen((88, -6, -8), (2.4, -0.4, -4.2), (58, 0, 0))),
    (1.0, seen((93, -7, -10), (2.8, -0.2, -3.4), (64, 0, 0))),
])


# ---- Emotes (ADR 0074): over whatever the body does, on the bones they key alone.
#
# The arm goes up beside the head (raised sideways: a head is wide), the forearm waves from the elbow,
# the head leans away: the legs may walk.
WAVE_UP = dict(arm_r=(0, 0, 118), head=(2, -6, 5))
WAVE = keyed([
    (0.0, rots(forearm_r=(0, 0, 18), **WAVE_UP)),
    (0.25, rots(forearm_r=(0, 0, 66), **WAVE_UP)),
    (0.5, rots(forearm_r=(0, 0, 18), **WAVE_UP)),
])

# Gathers low, leaps to the tips of its feet with both arms up, pumps them twice, settles.
CHEER_LOW = rots((0, -1.0, 0), body=(-14, 0, 0), head=(8, 0, 0), arm_r=(-30, 0, 14), arm_l=(-30, 0, -14),
                 forearm_r=(40, 0, 0), forearm_l=(40, 0, 0), leg_r=(38, 0, 0), leg_l=(38, 0, 0),
                 shin_r=(-66, 0, 0), shin_l=(-66, 0, 0))
CHEER_UP = rots((0, 1.4, 0), body=(4, 0, 0), head=(10, 0, 0), arm_r=(0, 0, 146), arm_l=(0, 0, -146),
                forearm_r=(0, 0, 4), forearm_l=(0, 0, -4), leg_r=(-4, 0, 3), leg_l=(-4, 0, -3),
                shin_r=(-8, 0, 0), shin_l=(-8, 0, 0))
CHEER_PUMP = rots((0, 0, 0), body=(0, 0, 0), head=(8, 0, 0), arm_r=(0, 0, 98), arm_l=(0, 0, -98),
                  forearm_r=(0, 0, 78), forearm_l=(0, 0, -78), leg_r=(10, 0, 3), leg_l=(10, 0, -3),
                  shin_r=(-18, 0, 0), shin_l=(-18, 0, 0))
CHEER = keyed([(0.0, rots(arm_r=(0, 0, 4), arm_l=(0, 0, -4), forearm_r=(10, 0, 0), forearm_l=(10, 0, 0))),
               (0.22, CHEER_LOW), (0.42, CHEER_UP), (0.72, CHEER_PUMP), (0.92, CHEER_UP),
               (1.2, CHEER_PUMP), (1.4, CHEER_UP), (1.8, CHEER_UP)])

# On the ground, the legs out in front and a little apart, leaning back on the hands. The hips are
# 11 units up and a thigh 4 thick: 9 down, it rests.
def sit(p):
    s = math.sin(p)
    return rots((0, -8.8, 2), body=(12 + 1.2 * s, 0, 0), head=(-8 - 1.5 * s, 0, 0),
                arm_r=(-42, 0, 14), arm_l=(-42, 0, -14), forearm_r=(4, 0, 0), forearm_l=(4, 0, 0),
                leg_r=(98, 0, 9), leg_l=(110, 0, -9), shin_r=(-10, 0, 0), shin_l=(-38, 0, 0))


def fly(p):
    """Hovering upright: the legs trail, one a little behind the other, the arms hold the balance."""
    s = math.sin(p)
    return {"root": {"position": (0, 0.6 * s, 0)}, "body": {"rotation": (-7, 0, 0)}, "head": {"rotation": (6, 0, 0)},
            "arm_r": {"rotation": (-10, 0, 20 + 4 * s)}, "arm_l": {"rotation": (-10, 0, -20 - 4 * s)},
            "forearm_r": {"rotation": (18, 0, 0)}, "forearm_l": {"rotation": (18, 0, 0)},
            "leg_r": {"rotation": (4 + 3 * s, 0, 2)}, "leg_l": {"rotation": (-12 - 3 * s, 0, -2)},
            "shin_r": {"rotation": (-26 - 4 * s, 0, 0)}, "shin_l": {"rotation": (-16 + 4 * s, 0, 0)}}


def climb(p):
    """Up a wall in front: a hand reaches over the head as the foot of the other side steps up. The
    game moves it on by the height climbed, back when going down (`CLIMB_STRIDE`)."""
    s = math.sin(p)
    return {"root": {"position": (0, 0.3 * math.sin(2 * p), 0)}, "body": {"rotation": (-3, -5 * s, 0)},
            "head": {"rotation": (10, 5 * s, 0)},
            "arm_r": {"rotation": (128 + 30 * s, 0, 4)}, "arm_l": {"rotation": (128 - 30 * s, 0, -4)},
            "forearm_r": {"rotation": (34 - 22 * s, 0, 0)}, "forearm_l": {"rotation": (34 + 22 * s, 0, 0)},
            "leg_r": {"rotation": (34 - 26 * s, 0, 2)}, "leg_l": {"rotation": (34 + 26 * s, 0, -2)},
            "shin_r": {"rotation": (-46 + 34 * s, 0, 0)}, "shin_l": {"rotation": (-46 - 34 * s, 0, 0)}}


# ---- How a status is borne (ADR 0086): added to what the body does, so each angle is what it turns more.
def winded(p):
    """Bent over what it lacks, the shoulders rising with each gulp of air."""
    s = math.sin(p)
    return rots(body=(-9 - 2 * s, 0, 0), chest=(-4 + 5 * s, 0, 0), head=(5 + 3 * s, 0, 0),
                arm_r=(4 - 3 * s, 0, 5 + 3 * s), arm_l=(4 - 3 * s, 0, -5 - 3 * s),
                forearm_r=(12, 0, 0), forearm_l=(12, 0, 0))


def wounded(p):
    """Leaning over its left side, which the hand holds, breathing slowly."""
    s = math.sin(p)
    return rots(body=(-8 - 1.2 * s, 6, -4), chest=(-3 + 1.5 * s, 4, -2), head=(-3 + s, -4, 3),
                arm_l=(-6, -45, 6 - s), forearm_l=(72, 0, 0), arm_r=(3, 0, 2 + s))


SMOOTH_CLIPS = {"sneak_idle", "place", "break_fp", "place_fp", "wave", "cheer", "eat", "drink", "eat_fp", "drink_fp",
                "pull_bow", "pull_bow_fp", "aim", "aim_fp",
                *(clip + seen for clip in ("cut", "cut_back", "sweep") for seen in ("", "_fp"))}  # few keys: catmullrom curves
# The gaits go one stride forward a cycle (`gait.py`): the game moves them on by the distance
# travelled, with the strides `blocky.py` writes in `assets/animations/player.ron`.
SWING_CONTACT = 0.24
PLACE_CONTACT = 0.12
# The blows: their clip and its contact. A blade's first one, by the items that have it; the second and the third
# are for whatever has so many. All else, a bare hand included, strikes as it mines.
BLADES = [f"{metal}_sword" for metal in ("copper", "golden", "iron", "stone", "wooden")]
BLOWS = {1: ("cut", 0.16), 2: ("cut_back", 0.16), 3: ("sweep", 0.3)}
CLIMB_STRIDE = 1.2
SNEAK_LENGTH, SNEAK = gait.cycle("sneak")
ANIMS = [(name, length, how, tracks) for name, how in
         (("idle", "loop"), ("walk", "loop"), ("run", "loop"), ("jump_start", "once"), ("jump_loop", "loop"),
          ("land", "once"), ("swim", "loop"), ("tread", "loop"), ("dance", "loop"))
         for length, tracks in [motion(name)]]
ANIMS += [
         ("sneak", SNEAK_LENGTH, "loop", SNEAK), ("sneak_idle", 2.5, "loop", keyed(gait.crouched())),
         ("break", 0.45, "loop", BREAK),
         ("fly", 2.4, "loop", sampled(2.4, fly, 0.1)), ("climb", 0.6, "loop", sampled(0.6, climb)),
         ("place", 0.3, "loop", PLACE), ("hold", 1.0, "loop", HOLD),
         ("break_fp", 0.45, "loop", BREAK_FP), ("place_fp", 0.3, "loop", PLACE_FP), ("hold_fp", 1.0, "loop", HOLD_FP),
         ("cut", 0.46, "loop", CUT), ("cut_back", 0.46, "loop", CUT_BACK), ("sweep", 0.8, "loop", SWEEP),
         ("cut_fp", 0.46, "loop", CUT_FP), ("cut_back_fp", 0.46, "loop", CUT_BACK_FP), ("sweep_fp", 0.8, "loop", SWEEP_FP),
         ("eat", 0.4, "loop", EAT), ("drink", 0.8, "loop", DRINK),
         ("eat_fp", 0.4, "loop", EAT_FP), ("drink_fp", 0.8, "loop", DRINK_FP),
         ("pull_bow", 1.0, "once", PULL_BOW), ("aim", 1.0, "once", AIM),
         ("pull_bow_fp", 1.0, "once", PULL_BOW_FP), ("aim_fp", 1.0, "once", AIM_FP),
         ("wave", 0.5, "loop", WAVE), ("cheer", 1.8, "once", CHEER),
         ("sit", 3.0, "loop", sampled(3.0, sit, 0.1)),
         ("winded", 0.9, "loop", sampled(0.9, winded)), ("wounded", 2.2, "loop", sampled(2.2, wounded, 0.1))]
# By clip, how it is played: `once`, and how long it takes to come in.
CONFETTI = ", ".join(f'(effect: "mossholm_survival:confetti", from: "hand_{side}", at_s: 0.4)' for side in "rl")
EMOTES = {"cheer": f", fade_ms: 100, once: true, particles: [{CONFETTI}]", "dance": ", fade_ms: 250", "sit": ", fade_ms: 350", "wave": ""}
# By status, how it is borne: its clip, how long that takes to come in, and what is heard on its beat.
STATUSES = {
    "winded": 'clip: "winded", fade_ms: 350, sounds: [(sound: "mossholm_survival:panting", from: "head", every_s: 0.9)]',
    "wounded": 'clip: "wounded", fade_ms: 600, sounds: [(sound: "mossholm_survival:heartbeat", from: "chest", every_s: 1.1)]',
}
STATUS_CLIPS = {"winded", "wounded"}
# How the player holds itself whatever clip plays (`game_content::animations::Poise` says what each is).
POISE = {
    "hips_most": 50, "feet_planted": 55, "torso_share": 0.4, "torso_most": 35,
    "head_most": 60, "head_up_most": 75, "head_rate": 2.5,
    "lean": 2.5, "lean_most": 9, "lean_in_rate": 18, "lean_out_rate": 7,
    "land_calm": 9.5, "land_hard": 25, "land_fold": 24, "land_fold_rate": 30, "land_rise_rate": 7,
    "head_keeps": 0.6, "hurry_most": 2.5, "eyes_ahead": 0.45,
}
# What is consumed, by what is in the hand (`None`: anything): its clip, what it gives off and is heard as it
# lasts, then as it is over. What is drunk is named here: an item says nothing of how it is taken.
DRUNK = ["honey_bottle", "milk_bucket"] + [f"potion_of_{name}" for name in
                            ("feather_fall", "fire_resistance", "leaping", "poison", "regeneration", "slowness", "swiftness")]
CRUMBS = '(effect: "mossholm_survival:crumbs", from: "item_r", every_s: 0.2)'
SWALLOWED = '(sound: "mossholm_survival:swallow", from: "head")'
EATEN = (f'clip: "eat", first_person: "eat_fp", fade_ms: 150, particles: [{CRUMBS}], '
         f'sounds: [(sound: "mossholm_survival:bite", from: "head", every_s: 0.2)], end_sounds: [{SWALLOWED}]')
SIPPED = ('clip: "drink", first_person: "drink_fp", fade_ms: 200, '
          'sounds: [(sound: "mossholm_survival:sip", from: "head", at_s: 0.2, every_s: 0.4)]')
CONSUMED = [(None, EATEN), *((name, SIPPED) for name in DRUNK)]
CONSUME_CLIPS = {"eat", "drink"}
# What is drawn, likewise.
DRAWN = [(None, 'clip: "aim", first_person: "aim_fp", fade_ms: 120'),
         *((bow, 'clip: "pull_bow", first_person: "pull_bow_fp", fade_ms: 120') for bow in ("bow", "antler_bow"))]
DRAW_CLIPS = {"pull_bow", "aim"}
BLOW_CLIPS = {clip for clip, _ in BLOWS.values()}
FIRST_PERSON = {"break_fp", "place_fp", "hold_fp", "eat_fp", "drink_fp", *(f"{clip}_fp" for clip in BLOW_CLIPS | DRAW_CLIPS)}
MASKED_CLIPS = {"break", "place", "hold", *BLOW_CLIPS, *CONSUME_CLIPS, *DRAW_CLIPS, *FIRST_PERSON, *EMOTES, *STATUS_CLIPS}  # layered over another clip on the bones they key only


def complete(anims, bones):
    """Every full-body clip keys each of `bones`, and the places of the root and the hips, at rest where
    it said nothing: a bone it does not key shows how the clip it fades over holds it (a walker would keep
    swimming flat)."""
    for name, length, _, tracks in anims:
        if name not in MASKED_CLIPS:
            for bone in bones:
                chans = tracks.setdefault(bone, {})
                if "quat" not in chans:
                    chans.setdefault("rotation", [(0.0, (0, 0, 0)), (length, (0, 0, 0))])
                if bone in ("root", "hips"):
                    chans.setdefault("position", [(0.0, (0, 0, 0)), (length, (0, 0, 0))])
    return anims
