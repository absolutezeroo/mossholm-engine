"""The clips of an animal, made of all the rest: its two gaits, how it stands, what it does now and then; and the clips it had before
(`tools/creature_models/creatures.py`), its feet held where they stand."""
import math
from dataclasses import replace

import numpy as np

from . import behaviors, body_motion, clearance, curves, foot_ik, foot_lock, gaits, leaps, secondary_motion
from .skeleton import Rig, quaternion, turn

KEYS = 32   # of a stride
FOLDS = 158.0    # degrees a joint folds from how it stands, at most: well under a half turn, where the shortest way there changes side as the animal breathes
MOST_FOOT = 150.0   # and a foot in the air
MOST_GAZE = 11.0   # degrees a neck turns by, at most, to hold its head still
SEESAW = 0.11   # how much higher one end of a back goes than the other, of its length


def finished(tracks):
    """Rotations as quaternions, each on the side of the one before it: the game goes the short way."""
    for said in tracks.values():
        if "matrix" in said:
            out, before = [], None
            for t, m in said.pop("matrix"):
                q = quaternion(m)
                if before is not None and q @ before < 0:
                    q = -q
                out.append((t, tuple(float(v) for v in q)))
                before = q
            said["quat"] = out
        if "position" in said and all(max(map(abs, v)) < 1e-4 for _, v in said["position"]) and len(said) > 1:
            del said["position"]
    return tracks


def _eased(need, blurs=3):
    """A loop that goes softly and is never less than `need`."""
    soft = lambda v: (np.roll(v, 1) + 2 * v + np.roll(v, -1)) / 4
    out = need.copy()
    for _ in range(40):
        out = np.maximum(need, soft(out))
    for _ in range(blurs):
        out = soft(out)
    return out


def _round(need, waves):
    """`_eased`, without a corner: as far as the legs ask for it, by a few harmonics."""
    return curves.over(np.maximum(need, 0.0), waves)


def going(rig, how, speed, runs):
    """(seconds, tracks, blocks in a stride, the gait) of a walk or of a run."""
    legs = foot_ik.prepared(rig)
    long = float(np.mean([leg.long for leg in legs]))
    size = long / 10
    style = how.runs if runs else how.walks
    gait, stride = gaits.paced(how.run if runs else how.walk, long, speed, runs, how.rushed if runs else how.hurried,
                               float(np.mean([foot_ik.glides(leg) for leg in legs])))
    length = stride / 16 / max(speed, 0.1)
    fore = [leg for leg in legs if not leg.back]
    hind = [leg for leg in legs if leg.back]
    apart = abs(np.mean([leg.top[2] for leg in hind]) - np.mean([leg.top[2] for leg in fore])) if hind else 6.0
    nod = "neck" if rig.has("neck") else "head"
    first = gait.lands[False, "r"]
    lift = max(gait.lift * long, 0.4)

    even, lowered = np.arange(64) / 64, {False: np.zeros(64), True: np.zeros(64)}

    def pose(t):
        said = weight(t)
        low, rear = (float(np.interp(t, even, lowered[back], period=1.0)) for back in (False, True))
        rear = rear if hind else low
        pitch = said["pitch"] + math.degrees(math.atan2(rear - low, max(apart, 4.0)))
        out = {"body": ((pitch, said.get("yaw", 0.0), said["roll"]), (said["x"], said["y"] - (low + rear) / 2, 0.0))}
        if rig.has("pelvis"):
            out["pelvis"] = ((said.get("hips_pitch", 0.0), said.get("hips_yaw", 0.0), said.get("hips_roll", 0.0)), (0, 0, 0))
            if style.arch:
                # A back of two boxes opens like a book as it bends: its rear goes into its front by as much, and none is seen.
                out["pelvis"] = (out["pelvis"][0], (0, 0, -_opens(*out["pelvis"][0][:2])))
        elif hind:
            # A trunk of one piece turns as a whole, and less.
            (p, _, r), at = out["body"]
            out["body"] = ((p + 0.45 * said["hips_pitch"], 0.5 * said["hips_yaw"], r), at)
        return out

    def posed(t):
        return rig.places({b: (turn(*r), p) for b, (r, p) in pose(t).items()})

    def foot(leg, t):
        return foot_lock.step(leg, t, gait.lands[leg.back, leg.side], gait.duty, stride, lift, rolls=gait.folds * (36 if runs else 26),
                              wide=0.8 if runs else 0.9, shift=0.05 * stride * gait.duty, tuck=gait.folds * (40 if runs else 10), throws=gait.throws, softly=gait.softly)
    # Evenly, and at the moments a foot lands or leaves: between two keys the game goes straight.
    times = sorted({round(k / KEYS, 5) for k in range(KEYS)}
                   | {round((c + d) % 1.0, 5) for c in gait.lands.values() for d in (0.0, 0.009, 0.022, 0.04, gait.duty * (1 - foot_lock.ROLLS), gait.duty, gait.duty + 0.012, -0.012)} - {1.0})
    if style.waves:
        # Two keys in one place would ask a joint to turn in no time.
        times = [t for k, t in enumerate(times) if k == 0 or t - times[k - 1] > 0.004]
    trunk = clearance.body_of(rig)
    behind = [box.b for box in rig.beast.boxes if box.bone == "pelvis"]
    high, wide = ((max(b[2 * k + 1] for b in behind) - min(b[2 * k] for b in behind)) / 2 for k in (1, 0)) if behind else (0.0, 0.0)

    def _opens(pitch, yaw):
        """How far apart the two halves of its back are where they are the farthest, its rear turned by so much."""
        return math.hypot(high * math.sin(math.radians(pitch)), wide * math.sin(math.radians(yaw)))
    for _ in range(14):
        weight = body_motion.rounds(gait, style, size, apart)
        # Each end of the body is carried by its legs: as high as they reach at each moment, so that they are all but straight under it.
        for back in lowered:
            lowered[back] = np.zeros(64)
        for _ in range(3):
            need = {back: np.zeros(64) for back in lowered}
            for k, t in enumerate(even):
                places = posed(t)
                for leg in legs:
                    ankle, sole, down = foot(leg, t)
                    if down:
                        need[leg.back][k] = max(need[leg.back][k], foot_ik.short(leg, places[leg.parent], ankle, sole, style.straight))
            if max(float(v.max()) for v in need.values()) < 0.01:
                break
            for back in lowered:
                lowered[back] = _round(lowered[back] + need[back], style.waves) if style.waves else _eased(lowered[back] + need[back])
            if hind:
                # One end takes some of the other with it: a back is not a seesaw.
                fore_, rear_ = lowered[False], lowered[True]
                most = SEESAW * apart
                lowered[False], lowered[True] = np.maximum(fore_, np.maximum(0.55 * rear_, rear_ - most)), np.maximum(rear_, np.maximum(0.55 * fore_, fore_ - most))
        if min(clearance.lowest(posed(t), trunk) for t in times) > clearance.OVER:
            break
        # Its belly or its rump is near the ground: it goes more stiffly, then in shorter steps.
        style = replace(style, flex=0.72 * style.flex, sink=0.5 * style.sink, bounce=0.85 * style.bounce)
        if max(float(v.max()) for v in lowered.values()) > 0.06 * long:
            stride *= 0.95
    length = stride / 16 / max(speed, 0.1)
    poses = [pose(t) for t in times]
    heights = np.array([p["body"][1][1] for p in poses]) / size
    tracks = {b: {"rotation": [], "position": []} for b in poses[0]}
    for t, said in zip(times, poses):
        for b, (r, p) in said.items():
            tracks[b]["rotation"].append((t * length, tuple(float(v) for v in r)))
            tracks[b]["position"].append((t * length, tuple(float(v) for v in p)))
        places = rig.places({b: (turn(*r), p) for b, (r, p) in said.items()})
        for leg in legs:
            ankle, sole, down = foot(leg, t)
            if gait.throws > 1.5 and not down:
                ankle = foot_ik.above(leg, foot_ik.within(leg, places[leg.parent], ankle), sole, 0.0)
            turned, _, slid = foot_ik.folded(leg, places[leg.parent], ankle, sole, straight=style.straight)
            if leg.meat:
                turned[leg.meat] = foot_ik.carried(turned, leg, 1.0)
            for b, m in turned.items():
                tracks.setdefault(b, {}).setdefault("matrix", []).append((t * length, m))
            tracks[leg.bones()[0]].setdefault("position", []).append((t * length, tuple(map(float, slid))))
    if rig.has("pelvis") and not style.arch:
        del tracks["pelvis"]["position"]
    for leg in legs:
        foot_ = tracks[leg.bones()[3]]
        foot_["matrix"] = _short_of_a_half_turn(foot_["matrix"])
    pitch = np.array([p["body"][0][0] for p in poses])
    if rig.beast.gait.get("biped"):
        tracks.update(_steady_head(rig, gait, style, stride, times, length, heights * size, pitch, runs))
    else:
        beats = 1 if runs else 2
        waves = np.array([math.cos(2 * math.pi * beats * (t - first - 0.5 * gait.duty + 0.06)) for t in times])
        carried = style.head - 0.7 * (pitch - pitch.mean()) - style.nod * waves
        if style.gaze:
            carried += _gaze(rig, nod, poses, carried, style.gaze)
        tracks[nod] = {"rotation": [(t * length, (float(v), 0.0, 0.0)) for t, v in zip(times, carried)]}
        if nod == "neck" and style.steady:
            tracks["head"] = {"rotation": [(t * length, (float(-style.steady * (v + p)), -said["body"][0][1] * style.steady, 0.0)) for t, v, p, said in zip(times, carried, pitch, poses)]}
        elif nod == "neck":
            # Its face stays level under it.
            tracks["head"] = {"rotation": [(t * length, (float(-0.75 * v), 0.0, 0.0)) for t, v in zip(times, np.interp(np.array(times) - 0.03, times, carried, period=1.0))]}
    # What follows is worked out at even moments.
    even = np.arange(64) / 64
    shaken = np.interp(even, times, heights - heights.mean(), period=1.0)
    sides = [4.0 * math.sin(2 * math.pi * (t - gait.lands.get((True, "r"), first))) * (0.5 if runs else 1.0) for t in even]
    loose = {**secondary_motion.tail(rig, shaken, sides, length, size, how.tail if runs else 0.3 * how.tail, runs),
             **secondary_motion.ears(rig, shaken, length, size, 16.0 if runs else 0.0)}
    for b, turns in loose.items():
        tracks[b] = {"rotation": [(float(t) * length, tuple(float(v) for v in r)) for t, r in zip(even[::2], turns[::2])]}
    for said in tracks.values():
        for keys in said.values():
            keys.append((length, keys[0][1]))
    if any(rig.has(b) for b in clearance.TAILS):
        tracks = clearance.tails(rig, tracks, length)
    return length, finished(tracks), round(stride / 16, 3), gait


def _short_of_a_half_turn(keys):
    """The turns of a foot over a stride, folded under its leg by `MOST_FOOT` degrees at most: nearer to a half turn from how it stands, the game would
    bring it back by one side, then by the other, as its gait gives way to another."""
    pitch = np.degrees(np.unwrap([math.atan2(m[2, 1], m[2, 2]) for _, m in keys]))
    # By the way it went there, from where it is the flattest.
    pitch -= 360 * round(pitch[np.argmin(np.abs((pitch + 180) % 360 - 180))] / 360)
    return [(t, m @ turn(float(np.clip(p, -MOST_FOOT, MOST_FOOT) - p))) for (t, m), p in zip(keys, pitch)]


def _gaze(rig, nod, poses, carried, share):
    """What its neck turns by, more than `carried`, for its face to stay at its height while its body goes up and down under it."""
    arm = rig.joint["head"] - rig.joint["neck"] if nod == "neck" else np.array((0.0, 0.0, -4.0))
    far = max(float(np.hypot(arm[1], arm[2])), 2.0)
    more = np.zeros(len(poses))
    for _ in range(6):
        highs = []
        for said, v in zip(poses, carried + more):
            places = rig.places({**{b: (turn(*r), p) for b, (r, p) in said.items()}, nod: (turn(float(v)), None)})
            highs.append((places[nod] @ np.append(arm, 1.0))[1])
        # A neck that rises gains little by turning: no more than it can, and it is seen to move.
        more = more - 0.6 * share * np.degrees(np.asarray(highs) - np.mean(highs)) / far
        more = MOST_GAZE * np.tanh(more / MOST_GAZE)
    return more - more.mean()


def _steady_head(rig, gait, style, stride, times, length, heights, pitch, runs):
    """A bird's head stays where it is in the world while its body goes on under it, then is thrown forward: twice a stride, or once as it hops."""
    beats = 1 if gait.name in ("hop", "leap") else 2
    held = 0.62
    # No farther than its neck lets it.
    far = min(stride / beats * held, 0.16 * rig.legs[0].long + 0.9) * (0.45 if runs else 1.0)
    bob = []
    for t in times:
        u = (t * beats - gait.lands[False, "r"] + 0.1) % 1.0
        bob.append(-far / 2 + far * u / held if u < held else far / 2 - far * foot_lock.smooth((u - held) / (1 - held)))
    nod = "neck" if rig.has("neck") else "head"
    keys = lambda values: [(t * length, v) for t, v in zip(times, values)]
    out = {nod: {"position": keys([(0.0, float(-0.8 * (h - heights.mean())), float(b)) for h, b in zip(heights, bob)]),
                 "rotation": keys([(float(style.head - 1.0 * p), 0.0, 0.0) for p in pitch])}}
    return out


def planted(rig, tracks, length, free=()):
    """A clip written by hand whose body moves over its feet: every leg that is not in `free` keeps its foot where it stands."""
    zero, keys = [(0.0, (0.0, 0.0, 0.0))], ("rotation", "position")
    carry = [b for b in ("body", "pelvis") if b in tracks]
    if not carry or not rig.legs:
        return tracks
    legs = {b for leg in rig.legs if f"{leg.name}_{leg.side}" not in free for b in leg.bones()}
    moved = lambda t: {b: tuple(clearance.said(tracks[b].get(k, zero), t) for k in keys) for b in carry}
    n = max(12, round(40 * length))
    also = [t for b in tracks for keys in tracks[b].values() for t, _ in keys] if all(len(k) < 20 for b in carry for k in tracks[b].values()) else ()
    held = behaviors.standing(rig, length, moved, free=free, n=n, also=also)
    for leg in rig.legs:
        bones = leg.bones()
        if f"{leg.name}_{leg.side}" not in free or bones[0] not in tracks:
            continue
        # A leg that is up goes as it was written, and stops at the ground.
        legs |= set(bones)
        for t in behaviors.moments(length, n, also):
            pose = {**{b: (turn(*r), p) for b, (r, p) in moved(t).items()}, **clearance.posed({b: tracks[b] for b in bones if b in tracks}, t)}
            places = rig.places(pose)
            ankle = places[bones[3]][:3, 3]
            up = max(0.0, ankle[1] - leg.ankle[1])
            ankle = np.array((ankle[0], leg.ankle[1] + up, ankle[2]))
            sole = turn(-min(45.0, 90.0 * up / leg.long))
            ankle = foot_ik.above(leg, ankle, sole)
            turned, _, slid = foot_ik.folded(leg, places[leg.parent], ankle, sole)
            for b, m in turned.items():
                held.setdefault(b, {}).setdefault("matrix", []).append((t, m))
            held[bones[0]].setdefault("position", []).append((t, tuple(map(float, slid))))
    return finished({**{b: said for b, said in tracks.items() if b not in legs}, **{b: said for b, said in held.items() if b in legs}})


def _folds(stands, low):
    """How far the joint `low` may fold, in degrees: `stands` is how its animal stands."""
    said = stands.get(low, {})
    bent = [r[0] for _, r in said.get("rotation", ())] + [2 * math.degrees(math.atan2(q[0], q[3])) for _, q in said.get("quat", ())]
    return max(((b + 180) % 360 - 180 for b in bent), default=0.0) - FOLDS


def settled(rig, tracks, length, asleep=False, stands=None):
    """One that lies: on its belly, its legs folded under it, none of it in the ground; one that `curls` keeps its legs as they are, drawn in.
    `stands`: how it stands, from where its joints fold by no more than `FOLDS`."""
    stands = stands or {}
    if rig.beast.gait.get("curls"):
        for leg in rig.legs:
            thigh = leg.bones()[0]
            tracks = {**tracks, thigh: {**tracks.get(thigh, {"rotation": [(0.0, (0.0, 0.0, 0.0)), (length, (0.0, 0.0, 0.0))]}),
                                        "position": [(0.0, (0.0, 1.0 * leg.long, 0.0)), (length, (0.0, 1.0 * leg.long, 0.0))]}}
            bend, low = leg.bones()[1:3]
            most = _folds(stands, low)
            tracks = {**tracks, **{b: {**tracks[b], "rotation": [(t, (max(x, part * most), y, z)) for t, (x, y, z) in tracks[b]["rotation"]]}
                                   for b, part in ((bend, 0.5), (low, 1.0)) if b in tracks}}
        return tracks
    tracks = clearance.laid(rig, tracks, length, asleep)
    legs = {b for leg in rig.legs for b in leg.bones()}
    pose = {b: v for b, v in clearance.posed(tracks, 0).items() if b not in legs}
    places, out = rig.places(pose), dict(tracks)
    for leg in foot_ik.prepared(rig):
        thigh, bend, low, foot = leg.bones()
        if thigh not in tracks:
            continue
        aside = tracks[thigh]["rotation"][0][1][2]
        most = _folds(stands, low)
        hangs, best = places[leg.parent], None
        for first in range(50, 131, 5):
            for second in np.arange(math.ceil(most), -79, 6):
                # Its foot lies flat along the ground, or nearly.
                turned = {thigh: turn(first, 0, aside), bend: turn(second / 2), low: turn(second), foot: turn(-50)}
                at = rig.places({**pose, **{b: (r, None) for b, r in turned.items()}})
                sole = float((leg.hoof @ at[foot][1, :3]).min() + at[foot][1, 3])
                ring = np.abs((hangs[:3, :3] @ turned[thigh])[1])
                top = at[thigh][1, 3] - ring[0] * leg.half[0] - ring[2] * leg.half[1]
                sunk = max(0.0, 0.1 - min(sole, top, foot_ik.knee(leg, hangs, turned)))
                cost = (round(sunk, 1), abs(first - 86) + 0.5 * abs(second - max(most, -164)))
                if best is None or cost < best[0]:
                    best = cost, first, second, sunk
        _, first, second, sunk = best
        for b, r in ((thigh, (first, 0, aside)), (bend, (second / 2, 0, 0)), (low, (second, 0, 0)), (foot, (-50, 0, 0))):
            out[b] = {"rotation": [(0, tuple(map(float, r))), (length, tuple(map(float, r)))]}
        # What is left goes up into the body, and out of it by a hair, for two faces never to be in one plane.
        slid = (foot_ik.beside(leg), float(sunk), 0.0)
        out[thigh]["position"] = [(0, slid), (length, slid)]
    return out


def written(beast, tracks):
    """The tracks of a clip as they go into its model: those of an animal whose clips are curves, by the fewest keys."""
    how = behaviors.of(beast)
    return curves.lighter(tracks) if how and how.flows else tracks


def lively(beast, down, before):
    """All the clips of an animal: [(name, seconds, loops, tracks)], the blocks of a stride of each gait, its fidgets, and its gaits. `before`: those
    it has from elsewhere; `down`: how its head comes to the ground."""
    how = behaviors.of(beast)
    rig = Rig(beast)
    if how is None or not rig.legs:
        # What goes otherwise blinks all the same.
        small = behaviors.fidgets(rig, None, down)
        return [*before, *[(name, one.length, False, one.tracks) for name, one in small.items()]], {}, small, {}
    walk, run = getattr(beast, "speeds", None) or gaits.speeds(beast.name)
    made, strides, used = [], {}, {}
    length, tracks = behaviors.idle(rig, how)
    made.append(("idle", length, True, finished(tracks)))
    for name, speed, runs in (("walk", walk, False), ("run", run, True)):
        length, tracks, strides[name], used[name] = going(rig, how, speed, runs)
        made.append((name, length, True, tracks))
    if how.leap and rig.has("body"):
        made += [(name, length, loops, finished(tracks)) for name, length, loops, tracks in leaps.clips(behaviors.standing, rig, how.leap)]
    small = behaviors.fidgets(rig, how, down)
    made += [(name, one.length, False, finished(one.tracks)) for name, one in small.items()]
    if how.flows:
        before = [(name, length, loops, curves.flowing(tracks, length)) for name, length, loops, tracks in before]
    there = {name for name, *_ in made}
    return made + [clip for clip in before if clip[0] not in there], strides, small, used
