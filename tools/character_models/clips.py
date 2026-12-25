"""Animation clips of the player character, keyed in degrees per bone (Blockbench convention).

Ported from the voxel humanoid's generator (tools/voxel_models/humanoid.py, retired at step CH5 of
docs/specs/characters.md). A rotation (x, y, z) is the quaternion qz * qy * qx of those angles, a
position is in Blockbench units (1/16 block) added to the bone's rest translation: what the old
Blockbench export wrote (checked on its body.glb). Signs: +X on a hanging limb swings it forward
(-Z), -X on `body` leans it forward, +Z on `arm_r` lifts it outward.
"""
import math

import gait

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


def idle(p):
    s = math.sin(p)
    return {"body": {"rotation": (1.2 * s, 0, 0)}, "head": {"rotation": (-1.5 * s, 0, 0)},
            "arm_r": {"rotation": (0, 0, 3 + 1.5 * s)}, "arm_l": {"rotation": (0, 0, -3 - 1.5 * s)},
            "forearm_r": {"rotation": (10, 0, 0)}, "forearm_l": {"rotation": (10, 0, 0)}}


# Jump in three clips (start / airborne loop / land): the air time is set by the simulation.
CROUCH = {"root": {"position": (0, -2, 0)}, "body": {"rotation": (-18, 0, 0)}, "head": {"rotation": (10, 0, 0)},
        "leg_r": {"rotation": (40, 0, 0)}, "leg_l": {"rotation": (40, 0, 0)},
        "shin_r": {"rotation": (-70, 0, 0)}, "shin_l": {"rotation": (-70, 0, 0)},
        "arm_r": {"rotation": (-45, 0, 6)}, "arm_l": {"rotation": (-45, 0, -6)},
        "forearm_r": {"rotation": (15, 0, 0)}, "forearm_l": {"rotation": (15, 0, 0)}}
TAKEOFF = {"root": {"position": (0, 0.5, 0)}, "body": {"rotation": (4, 0, 0)}, "head": {"rotation": (-6, 0, 0)},
           "leg_r": {"rotation": (-6, 0, 0)}, "leg_l": {"rotation": (-6, 0, 0)},
           "shin_r": {"rotation": (-6, 0, 0)}, "shin_l": {"rotation": (-6, 0, 0)},
           "arm_r": {"rotation": (150, 0, 12)}, "arm_l": {"rotation": (150, 0, -12)},
           "forearm_r": {"rotation": (10, 0, 0)}, "forearm_l": {"rotation": (10, 0, 0)}}


def airborne(lift):
    return {"body": {"rotation": (-6, 0, 0)},
            "leg_r": {"rotation": (50 + lift, 0, 0)}, "leg_l": {"rotation": (-12 + lift / 2, 0, 0)},
            "shin_r": {"rotation": (-80, 0, 0)}, "shin_l": {"rotation": (-35 - lift, 0, 0)},
            "arm_r": {"rotation": (95 + lift, 0, 28)}, "arm_l": {"rotation": (70 - lift, 0, -28)},
            "forearm_r": {"rotation": (25, 0, 0)}, "forearm_l": {"rotation": (25, 0, 0)}}


JUMP_START = keyed([(0.0, {}), (0.1, CROUCH), (0.2, TAKEOFF)])
JUMP_LOOP = keyed([(0.0, airborne(0)), (0.3, airborne(6)), (0.6, airborne(0))])
# Land: absorb, overshoot slightly up, then settle (workshop study: ends of motions settle).
SETTLE = {"root": {"position": (0, 0.4, 0)}, "body": {"rotation": (3, 0, 0)},
          "leg_r": {"rotation": (-4, 0, 0)}, "leg_l": {"rotation": (-4, 0, 0)},
          "shin_r": {"rotation": (-3, 0, 0)}, "shin_l": {"rotation": (-3, 0, 0)},
          "arm_r": {"rotation": (5, 0, 4)}, "arm_l": {"rotation": (5, 0, -4)}}
LAND = keyed([(0.0, airborne(0)), (0.08, CROUCH), (0.2, SETTLE), (0.35, {})])
# Layered over whatever the body does: the arm is taken over, the trunk (`body`, `head`) turned from
# where the clip below holds it. The chest winds up and strikes with the arm, the head looks on.
# Fast wind-up, a held beat at the top, a snappy strike and a slower recovery. The game fits the pace
# so that the contact, at 0.24 s (`SWING_CONTACT`, written in `assets/animations/player.ron`), is the block's break.
BREAK = keyed([
    (0.0, {"arm_r": {"rotation": (40, 0, 0)}, "forearm_r": {"rotation": (20, 0, 0)}}),
    (0.08, {"arm_r": {"rotation": (150, 8, 0)}, "forearm_r": {"rotation": (35, 0, 0)},
            "body": {"rotation": (3, -10, 0)}, "head": {"rotation": (-2, 9, 0)}}),
    (0.16, {"arm_r": {"rotation": (155, 8, 0)}, "forearm_r": {"rotation": (38, 0, 0)},
            "body": {"rotation": (3.5, -11, 0)}, "head": {"rotation": (-2.5, 10, 0)}}),
    (0.24, {"arm_r": {"rotation": (25, -12, 0)}, "forearm_r": {"rotation": (0, 0, 0)},
            "body": {"rotation": (-6, 10, 0)}, "head": {"rotation": (4, -9, 0)}}),
    (0.45, {"arm_r": {"rotation": (40, 0, 0)}, "forearm_r": {"rotation": (20, 0, 0)}}),
])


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


def pose(**over):
    """Idle base pose with attitude (head down and turned, asymmetric arms, toes out), plus overrides."""
    base = {"head": (3, -4, 0), "body": (0, 0, 1), "arm_r": (0, 0, 4), "arm_l": (2, 0, -6),
            "forearm_r": (12, 0, 0), "forearm_l": (8, 0, 0), "leg_r": (0, -6, 0), "leg_l": (0, 8, 0)}
    base.update(over)
    return {g: {"rotation": r} for g, r in base.items()}


# Breathing with irregular key times and a near-hold, so it never reads as a metronome.
IDLE = keyed([
    (0.0, pose()),
    (1.1, pose(body=(-1.5, 0, 1), head=(1.5, -4, 0), arm_r=(0, 0, 5.5), arm_l=(2, 0, -7.5))),
    (1.6, pose(body=(-1.2, 0, 1), head=(2, -3.5, 0), arm_r=(0, 0, 5), arm_l=(2, 0, -7))),
    (2.5, pose()),
])


def swim(p):
    """A front crawl, face down: the whole body lies along its movement (`root` leans, its pivot at
    the feet, and is moved back so the body stays over its feet at hip height). Each arm goes
    round once: overhead, down under the body, back over the water with the elbow bent."""
    s, c = math.sin(p), math.cos(p)
    turn = math.degrees(p)
    return {"root": {"rotation": (-82, 0, 0), "position": (0, 7 + 0.3 * math.sin(2 * p), 13)},
            "body": {"rotation": (0, 14 * c, 0)}, "head": {"rotation": (48, -10 * c, 0)},
            "arm_r": {"rotation": (-turn, 0, 4)}, "arm_l": {"rotation": (180 - turn, 0, -4)},
            "forearm_r": {"rotation": (10 + 50 * pos(s), 0, 0)}, "forearm_l": {"rotation": (10 + 50 * pos(-s), 0, 0)},
            "leg_r": {"rotation": (-4 + 16 * math.sin(3 * p), 0, 0)}, "leg_l": {"rotation": (-4 - 16 * math.sin(3 * p), 0, 0)},
            "shin_r": {"rotation": (-10 - 12 * pos(math.cos(3 * p)), 0, 0)},
            "shin_l": {"rotation": (-10 - 12 * pos(-math.cos(3 * p)), 0, 0)}}


def tread(p):
    """Upright in a fluid, going nowhere: the arms scull, the legs pedal in turn."""
    s, c = math.sin(p), math.cos(p)
    return {"root": {"rotation": (-6, 0, 0), "position": (0, 0.6 * math.sin(2 * p), 0)},
            "body": {"rotation": (-4, 0, 0)}, "head": {"rotation": (8, 0, 0)},
            "arm_r": {"rotation": (28 + 14 * c, 0, 52 + 14 * s)}, "arm_l": {"rotation": (28 + 14 * c, 0, -52 - 14 * s)},
            "forearm_r": {"rotation": (35, 0, 0)}, "forearm_l": {"rotation": (35, 0, 0)},
            "leg_r": {"rotation": (24 + 20 * s, 0, 8)}, "leg_l": {"rotation": (24 - 20 * s, 0, -8)},
            "shin_r": {"rotation": (-48 - 26 * c, 0, 0)}, "shin_l": {"rotation": (-48 + 26 * c, 0, 0)}}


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


SMOOTH_CLIPS = {"idle", "sneak_idle", "jump_start", "jump_loop", "land", "break", "place"}  # few keys: catmullrom curves
# The gaits go one stride forward a cycle (`gait.py`): the game moves them on by the distance
# travelled, with the strides `blocky.py` writes in `assets/animations/player.ron`.
SWING_CONTACT = 0.24
PLACE_CONTACT = 0.12
CLIMB_STRIDE = 1.2
WALK_LENGTH, WALK = gait.cycle("walk")
RUN_LENGTH, RUN = gait.cycle("run")
SNEAK_LENGTH, SNEAK = gait.cycle("sneak")
ANIMS = [("idle", 2.5, "loop", IDLE), ("walk", WALK_LENGTH, "loop", WALK), ("run", RUN_LENGTH, "loop", RUN),
         ("sneak", SNEAK_LENGTH, "loop", SNEAK), ("sneak_idle", 2.5, "loop", keyed(gait.crouched())),
         ("jump_start", 0.2, "once", JUMP_START),
         ("jump_loop", 0.6, "loop", JUMP_LOOP), ("land", 0.35, "once", LAND), ("break", 0.45, "loop", BREAK),
         ("swim", 1.2, "loop", sampled(1.2, swim)), ("tread", 1.6, "loop", sampled(1.6, tread)),
         ("fly", 2.4, "loop", sampled(2.4, fly, 0.1)), ("climb", 0.6, "loop", sampled(0.6, climb)),
         ("place", 0.3, "loop", PLACE), ("hold", 1.0, "loop", HOLD)]
MASKED_CLIPS = {"break", "place", "hold"}  # layered over another clip on the bones they key only


def complete(anims):
    """Every full-body clip keys what any other does, at rest where it said nothing: a bone it does
    not key shows how the clip it fades over holds it (a walker would keep swimming flat)."""
    full = [tracks for name, _, _, tracks in anims if name not in MASKED_CLIPS]
    keyed_channels = {(bone, chan) for tracks in full for bone, chans in tracks.items() for chan in chans}
    for name, length, _, tracks in anims:
        if name not in MASKED_CLIPS:
            for bone, chan in sorted(keyed_channels):
                tracks.setdefault(bone, {}).setdefault(chan, [(0.0, (0, 0, 0)), (length, (0, 0, 0))])
    return anims


ANIMS = complete(ANIMS)
