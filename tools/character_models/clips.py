"""Animation clips of the player character, keyed in degrees per bone (Blockbench convention).

Ported from the voxel humanoid's generator (tools/voxel_models/humanoid.py, retired at step CH5 of
docs/specs/characters.md). A rotation (x, y, z) is the quaternion qz * qy * qx of those angles, a
position is in Blockbench units (1/16 block) added to the bone's rest translation: what the old
Blockbench export wrote (checked on its body.glb). Signs: +X on a hanging limb swings it forward
(-Z), -X on `body` leans it forward, +Z on `arm_r` lifts it outward.
"""
import math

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


def walk(p):
    s, c = math.sin(p), math.cos(p)
    return {"root": {"position": (0, -0.5 * s * s, 0)}, "body": {"rotation": (-2, 5 * s, 2 * s)},
            "head": {"rotation": (2, -5 * s, -1.5 * s)},
            "leg_r": {"rotation": (38 * s, 0, 0)}, "leg_l": {"rotation": (-38 * s, 0, 0)},
            "shin_r": {"rotation": (-40 * pos(c), 0, 0)}, "shin_l": {"rotation": (-40 * pos(-c), 0, 0)},
            # a forward-swinging arm also comes in across the body (z), the torso rolls over the
            # stance leg and the head counter-rolls (workshop study: walk cycles)
            "arm_r": {"rotation": (-30 * s, 0, 3 + 6 * s)}, "arm_l": {"rotation": (30 * s, 0, -3 + 6 * s)},
            "forearm_r": {"rotation": (12 + 18 * pos(-s), 0, 0)}, "forearm_l": {"rotation": (12 + 18 * pos(s), 0, 0)}}


def run(p):
    s, c = math.sin(p), math.cos(p)
    return {"root": {"position": (0, 0.8 - 1.6 * s * s, 0)}, "body": {"rotation": (-14, 8 * s, 0)},
            "head": {"rotation": (12, -8 * s, 0)},
            "leg_r": {"rotation": (52 * s, 0, 0)}, "leg_l": {"rotation": (-52 * s, 0, 0)},
            "shin_r": {"rotation": (-15 - 75 * pos(c), 0, 0)}, "shin_l": {"rotation": (-15 - 75 * pos(-c), 0, 0)},
            "arm_r": {"rotation": (-55 * s, 0, 6)}, "arm_l": {"rotation": (55 * s, 0, -6)},
            "forearm_r": {"rotation": (80, 0, 0)}, "forearm_l": {"rotation": (80, 0, 0)}}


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
# Right arm only: layered over locomotion with a bone mask. Fast wind-up, a held beat at the top,
# a snappy strike (contact at 0.24 s = the server's break tick) and a slower recovery.
BREAK = keyed([
    (0.0, {"arm_r": {"rotation": (40, 0, 0)}, "forearm_r": {"rotation": (20, 0, 0)}}),
    (0.08, {"arm_r": {"rotation": (150, 8, 0)}, "forearm_r": {"rotation": (35, 0, 0)}}),
    (0.16, {"arm_r": {"rotation": (155, 8, 0)}, "forearm_r": {"rotation": (38, 0, 0)}}),
    (0.24, {"arm_r": {"rotation": (25, -12, 0)}, "forearm_r": {"rotation": (0, 0, 0)}}),
    (0.45, {"arm_r": {"rotation": (40, 0, 0)}, "forearm_r": {"rotation": (20, 0, 0)}}),
])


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
SMOOTH_CLIPS = {"idle", "jump_start", "jump_loop", "land", "break"}  # few keys: catmullrom curves
ANIMS = [("idle", 2.5, "loop", IDLE), ("walk", 0.45, "loop", sampled(0.45, walk)),
         ("run", 0.45, "loop", sampled(0.45, run)), ("jump_start", 0.2, "once", JUMP_START),
         ("jump_loop", 0.6, "loop", JUMP_LOOP), ("land", 0.35, "once", LAND), ("break", 0.45, "loop", BREAK)]
