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


# ---- Emotes (ADR 0074): over whatever the body does, on the bones they key alone.
def rots(root=None, **bones):
    frame = {bone: {"rotation": turn} for bone, turn in bones.items()}
    if root:
        frame["root"] = {"position": root}
    return frame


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


# Two beats a cycle: the knees give on each, the hips go from side to side, the fists swing across the
# chest in turn, and the head follows.
def dance(p):
    side, beat = math.sin(p), 0.5 - 0.5 * math.cos(2 * p)
    bend = 10 + 14 * beat
    return {"root": {"position": (1.4 * side, -0.1 - 0.5 * beat, 0), "rotation": (0, 14 * side, 0)},
            "body": {"rotation": (-4 - 4 * beat, 10 * side, -6 * side)},
            "head": {"rotation": (4 + 5 * beat, -8 * side, 6 * side)},
            "arm_r": {"rotation": (32 + 28 * side, 0, 26)}, "arm_l": {"rotation": (32 - 28 * side, 0, -26)},
            "forearm_r": {"rotation": (84, 0, 0)}, "forearm_l": {"rotation": (84, 0, 0)},
            "leg_r": {"rotation": (bend, 0, 4 + 4 * side)}, "leg_l": {"rotation": (bend, 0, -4 + 4 * side)},
            "shin_r": {"rotation": (-1.9 * bend, 0, 0)}, "shin_l": {"rotation": (-1.9 * bend, 0, 0)}}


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


SMOOTH_CLIPS = {"idle", "sneak_idle", "jump_start", "jump_loop", "land", "break", "place", "break_fp", "place_fp", "wave", "cheer"}  # few keys: catmullrom curves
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
         ("place", 0.3, "loop", PLACE), ("hold", 1.0, "loop", HOLD),
         ("break_fp", 0.45, "loop", BREAK_FP), ("place_fp", 0.3, "loop", PLACE_FP), ("hold_fp", 1.0, "loop", HOLD_FP),
         ("wave", 0.5, "loop", WAVE), ("cheer", 1.8, "once", CHEER),
         ("sit", 3.0, "loop", sampled(3.0, sit, 0.1)), ("dance", 1.2, "loop", sampled(1.2, dance))]
# By clip, how it is played: `once`, and how long it takes to come in.
EMOTES = {"cheer": ", fade_ms: 100, once: true", "dance": ", fade_ms: 250", "sit": ", fade_ms: 350", "wave": ""}
FIRST_PERSON = {"break_fp", "place_fp", "hold_fp"}
MASKED_CLIPS = {"break", "place", "hold", *FIRST_PERSON, *EMOTES}  # layered over another clip on the bones they key only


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
