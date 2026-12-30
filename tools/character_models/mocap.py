"""Fits the motions of another humanoid (motion capture, an animation library) to the player's body.

Any `.glb` whose bones have the names of Mixamo's, Unreal's or Rigify's skeleton, resting in a T. The
trunk, the arms and the head take the turns of the source's bones. The legs take the path of its ankles,
at the scale of ours, and bend at the knee as far as that asks: feet that hold the ground there hold it
here, whatever the proportions. Fingers, toes and the neck are left out: the hand, the foot and the head
take where they end up.

With `--glb`, the clip goes in a `.glb` of its own, for the `assets/animations/` of any pack: our bones and
the clip, nothing else. Mixamo gives FBX files: open one in Blender and export it as glTF binary.

Without it, a clip is kept as JSON in `motions/`, which `blocky.py` writes in the model. Only motions that may
be shared go there (their source and licence are in the pack's `CREDITS.md`): Mixamo's may not.

Usage: python tools/character_models/mocap.py FILE.glb CLIP NAME [options]
`python tools/character_models/mocap.py all UAL1.glb UAL2.glb` fits those of the shipped player again, from
the two libraries the credits name.
"""
import argparse, json, math, os, sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from gltf import clip_glb, read_glb  # noqa: E402
from play import Model  # noqa: E402

MOTIONS = os.path.join(HERE, "motions")
OURS = os.path.join(HERE, "../../content/mossholm_survival/assets/models/player/slim.glb")
FPS = 30
GAIT_FPS = 120  # between two keys the game goes straight: a foot on the ground slides less
BB = 16.0

# Our bone: the source's, as each family of skeletons names it (`{}`: the side).
RIGS = {
    "mixamo": (("Left", "Right"), {
        "hips": "Hips", "body": "Spine1", "chest": "Spine2", "head": "Head", "shoulder": "{}Shoulder", "arm": "{}Arm",
        "forearm": "{}ForeArm", "hand": "{}Hand", "leg": "{}UpLeg", "shin": "{}Leg", "foot": "{}Foot"}),
    "unreal": (("l", "r"), {
        "hips": "pelvis", "body": "spine_02", "chest": "spine_03", "head": "Head", "shoulder": "clavicle_{}",
        "arm": "upperarm_{}", "forearm": "lowerarm_{}", "hand": "hand_{}", "leg": "thigh_{}", "shin": "calf_{}",
        "foot": "foot_{}"}),
    "rigify": (("L", "R"), {
        "hips": "DEF-hips", "body": "DEF-spine.002", "chest": "DEF-spine.003", "head": "DEF-head",
        "shoulder": "DEF-shoulder.{}", "arm": "DEF-upper_arm.{}", "forearm": "DEF-forearm.{}", "hand": "DEF-hand.{}",
        "leg": "DEF-thigh.{}", "shin": "DEF-shin.{}", "foot": "DEF-foot.{}"}),
}
# Our body, in texels (`BONES` in blocky.py).
HIP, KNEE, ANKLE = 11.0, 5.5, 2.0
LEG_X, SOLE = 2.0, 2.0
THIGH, SHIN = HIP - KNEE, KNEE - ANKLE
PARENT = {"hips": None, "body": "hips", "chest": "body", "head": "chest"}
for _s in "rl":
    PARENT |= {f"shoulder_{_s}": "chest", f"arm_{_s}": f"shoulder_{_s}", f"forearm_{_s}": f"arm_{_s}",
               f"hand_{_s}": f"forearm_{_s}", f"leg_{_s}": "hips", f"shin_{_s}": f"leg_{_s}", f"foot_{_s}": f"shin_{_s}"}
# A character faces +Z in a `.glb`, ours faces -Z.
ROUND = np.diag([-1.0, 1.0, -1.0])
unit = lambda v: v / np.linalg.norm(v)


def bones_of(model):
    """{our bone: its node}, by the first family of names that fits."""
    plain = {name.split(":")[-1].removeprefix("mixamorig"): i for name, i in model.index.items()}
    for (left, right), names in RIGS.values():
        found = {}
        for ours, theirs in names.items():
            if "{}" in theirs:
                found |= {f"{ours}_l": plain.get(theirs.format(left)), f"{ours}_r": plain.get(theirs.format(right))}
            else:
                found[ours] = plain.get(theirs)
        if None not in found.values():
            return found
    sys.exit("its bones are named neither as Mixamo's, Unreal's nor Rigify's")


def turning(m):
    """The rotation of a place, its scale put aside."""
    u, _, v = np.linalg.svd(m[:3, :3])
    return u @ v


def between(a, b):
    """The shortest turn from the direction `a` to `b`."""
    a, b = unit(a), unit(b)
    axis, cos = np.cross(a, b), float(a @ b)
    if np.linalg.norm(axis) < 1e-9:
        return np.eye(3)
    k = np.array([[0, -axis[2], axis[1]], [axis[2], 0, -axis[0]], [-axis[1], axis[0], 0]])
    return np.eye(3) + k + k @ k / (1 + cos)


def quaternion(m):
    w = math.sqrt(max(0.0, 1 + m[0, 0] + m[1, 1] + m[2, 2])) / 2
    if w > 0.1:
        q = [(m[2, 1] - m[1, 2]) / (4 * w), (m[0, 2] - m[2, 0]) / (4 * w), (m[1, 0] - m[0, 1]) / (4 * w), w]
    else:
        i = int(np.argmax(np.diag(m)))
        j, k = (i + 1) % 3, (i + 2) % 3
        s = 2 * math.sqrt(max(1e-12, 1 + m[i, i] - m[j, j] - m[k, k]))
        q = [0.0] * 4
        q[i], q[j], q[k] = s / 4, (m[j, i] + m[i, j]) / s, (m[k, i] + m[i, k]) / s
        q[3] = (m[k, j] - m[j, k]) / s
    return unit(np.array(q))


class Source:
    """A humanoid at rest, and in the poses of its clips, seen as ours is: facing -Z, in texels at the
    scale of our legs."""

    def __init__(self, model):
        self.model, self.nodes = model, bones_of(model)
        rest = self.at(None, 0)
        self.scale = (THIGH + SHIN) / sum(
            np.linalg.norm(rest[a][1] - rest[b][1]) for a, b in (("leg_r", "shin_r"), ("shin_r", "foot_r")))
        self.rest = {b: (r, p * self.scale) for b, (r, p) in rest.items()}
        for side, x in (("r", 1), ("l", -1)):
            arm = unit(self.rest[f"hand_{side}"][1] - self.rest[f"arm_{side}"][1])
            assert arm[0] * x > 0.9, f"it does not rest in a T: an arm points to {arm.round(2)}"
        # How ours is held in the source's rest.
        self.ours = {b: np.eye(3) for b in PARENT}
        for side in "rl":
            for bone, end in (("arm", "forearm"), ("forearm", "hand")):
                along = self.rest[f"{end}_{side}"][1] - self.rest[f"{bone}_{side}"][1]
                self.ours[f"{bone}_{side}"] = between(np.array([0, -1.0, 0]), along)
            self.ours[f"hand_{side}"] = self.ours[f"forearm_{side}"]

    def at(self, clip, time):
        places = self.model.places(clip, time)
        return {b: (ROUND @ turning(places[i]) @ ROUND, ROUND @ places[i][:3, 3]) for b, i in self.nodes.items()}

    def pose(self, clip, time):
        """{bone: how it is turned in the world}, the hips' place, {side: (ankle, knee)}."""
        now = {b: (r, p * self.scale) for b, (r, p) in self.at(clip, time).items()}
        turns = {b: now[b][0] @ self.rest[b][0].T @ self.ours[b] for b in PARENT}
        # Heights are counted from the ankles at rest, on the ground in both.
        low = self.rest["foot_r"][1][1] - ANKLE
        over = lambda p: p - [0, low, 0]
        return turns, over(now["hips"][1]), {s: (over(now[f"foot_{s}"][1]), over(now[f"shin_{s}"][1]),
                                                over(now[f"leg_{s}"][1])) for s in "rl"}


def bent(hip, ankle, forward):
    """How the thigh and the shin are turned to go from `hip` to `ankle`, the knee towards `forward`."""
    way = ankle - hip
    far = min(max(np.linalg.norm(way), abs(THIGH - SHIN) + 0.05), THIGH + SHIN - 1e-3)
    way = unit(way)
    forward = unit(forward - way * (forward @ way))
    cos = (far**2 + THIGH**2 - SHIN**2) / (2 * far * THIGH)
    knee = way * cos * THIGH + forward * math.sqrt(max(0.0, 1 - cos * cos)) * THIGH
    side = unit(np.cross(forward, -way))  # +X when hanging and facing -Z
    out = []
    for along in (knee, way * far - knee):
        y = -unit(along)
        x = unit(side - y * (side @ y))
        out.append(np.stack([x, y, np.cross(x, y)], axis=1))
    return out


def sole(foot, at):
    """The corners of a sole."""
    return np.array([foot @ np.array([x, -ANKLE, z]) + at for x in (-LEG_X, LEG_X) for z in (-SOLE, SOLE)])


def lowest(foot, at):
    return sole(foot, at)[:, 1].min()


def touching(soles):
    """The frames of a cycle where a foot carries the body: the longest time in a row it is near the ground."""
    low = [s[:, 1].min() < 0.5 for s in soles]
    n = len(low)
    if all(low) or not any(low):
        return [k for k in range(n) if low[k]]
    runs = [[k] for k in range(n) if low[k] and not low[k - 1]]
    for run in runs:
        while low[(run[-1] + 1) % n]:
            run.append((run[-1] + 1) % n)
    return max(runs, key=len)


def ground_speed(soles, frames):
    """How far what touches the ground goes back in a frame: the ground's own speed. The part that touches,
    not the ankle: a foot rolls."""
    out = []
    for a, b in zip(frames, frames[1:]):
        low = int(soles[a][:, 1].argmin())
        out.append(soles[b][low, 2] - soles[a][low, 2])
    return out


def planted(feet, ankles):
    """Feet that hold the ground: `ankles` moved so that a foot that carries the body stays where it
    landed, and one that does not is off the ground. Gives how far the ground goes in a frame."""
    count = len(feet["r"])
    soles = {s: [sole(f, a) for f, a in zip(feet[s], ankles[s])] for s in "rl"}
    down = {s: touching(soles[s]) for s in "rl"}
    # Near the ground but still on its way to it, or already leaving, a foot does not go with it.
    speeds = [d for s in "rl" for d in ground_speed(soles[s], down[s])]
    most = np.percentile(speeds, 80)
    with_ground = lambda d: abs(d / most - 1) < 0.25
    speed = float(np.median([d for d in speeds if with_ground(d)]))
    for side in "rl":
        goes = ground_speed(soles[side], down[side])
        first = next(k for k, d in enumerate(goes) if with_ground(d))
        last = max(k for k, d in enumerate(goes) if with_ground(d))
        down[side] = down[side][first:last + 2]
    for side in "rl":
        frames, ahead = down[side], [0.0]
        for a, b in zip(frames, frames[1:]):
            # The corner that touches in both.
            low = int((soles[side][a][:, 1] + soles[side][b][:, 1]).argmin())
            ahead.append(ahead[-1] + speed - (soles[side][b][low, 2] - soles[side][a][low, 2]))
        ahead = [c - np.mean(ahead) for c in ahead]
        # Just before it lands and just after it leaves, it already goes with the ground.
        for edge, sign in ((frames[0], -1), (frames[-1], 1)):
            beside = (edge + sign) % count
            low = int(soles[side][edge][:, 1].argmin())
            by = sign * speed - (soles[side][beside][low, 2] - soles[side][edge][low, 2])
            ahead = [ahead[0] + by, *ahead] if sign < 0 else [*ahead, ahead[-1] + by]
        frames = [(frames[0] - 1) % count, *frames, (frames[-1] + 1) % count]
        # In the air, from where it left to where it lands.
        air = [(frames[-1] + 1 + k) % count for k in range(count - len(frames))]
        for k, frame in enumerate(air):
            t = (k + 1) / (len(air) + 1)
            t = t * t * (3 - 2 * t)
            up = max(0.0, 0.8 - soles[side][frame][:, 1].min())
            ankles[side][frame] = ankles[side][frame] + [0, up, ahead[-1] * (1 - t) + ahead[0] * t]
        for k, (frame, by) in enumerate(zip(frames, ahead)):
            low = soles[side][frame][:, 1].min()
            up = max(0.0, 0.4 - low) if k in (0, len(frames) - 1) else -low
            ankles[side][frame] = ankles[side][frame] + [0, up, by]
    return speed


def look_down(turns):
    """How far down a clip's head looks on the whole, in radians."""
    return float(np.mean([math.asin(max(-1.0, min(1.0, -t["head"][1, 2]))) for t in turns])) * -1


def raised(turns, by):
    """The heads of a clip raised by `by`: the game turns the head to where its player looks, from
    looking straight ahead."""
    c, s = math.cos(by), math.sin(by)
    for t in turns:
        t["head"] = t["head"] @ np.array([[1, 0, 0], [0, c, -s], [0, s, c]])


def landing(source, clip, length, count):
    """When the right foot comes down for as long as it ever does: where the game's gaits begin."""
    low = [source.pose(clip, k * length / count) for k in range(count)]
    down = [lowest(turns["foot_r"], legs["r"][0]) < 0.35 for turns, _, legs in low]
    if all(down) or not any(down):
        return 0.0
    stays = lambda k: next(n for n in range(count + 1) if not down[(k + n) % count])
    first = max((k for k in range(count) if down[k] and not down[k - 1]), key=stays)
    return first * length / count


def fit(source, clip, start=0.0, end=None, still=False, gait=False, head=None, speed=1.0, height=None,
        apart=LEG_X):
    """(length, tracks, the stride in texels) of `clip` on our body, from `start` to `end`. `still`: the
    hips stay over the same place on the ground. `gait`: a cycle, begun where the right foot lands.
    `head`: how much the head is raised, in degrees; None: until it looks ahead on the whole. `speed`: how
    much faster it plays. `height`: the hips' on the whole, for a body that lies. `apart`: how near the
    middle a leg may come."""
    length = source.model.clips[clip][0]
    end = min(end or length, length)
    count = max(1, round((end - start) / speed * (GAIT_FPS if gait else FPS)))
    moments = [k * (end - start) / count for k in range(count + 1)]
    times = [round(t / speed, 5) for t in moments]
    if gait:
        start = landing(source, clip, length, count)
    poses = [source.pose(clip, (start + t) % length if gait else start + t) for t in moments]
    turned = [turns for turns, *_ in poses]
    raised(turned, look_down(turned) if head is None else math.radians(head))
    rest_hips = source.rest["hips"][1]
    tracks = {b: {"quat": []} for b in PARENT}
    tracks["hips"]["position"] = []
    # From the source's hips joint to where its legs hang: ours hang from the hips themselves.
    drop = (source.rest["leg_r"][1] + source.rest["leg_l"][1]) / 2 - rest_hips
    hips, feet, ankles = [], {"r": [], "l": []}, {"r": [], "l": []}
    for turns, _, legs in poses:
        at = (legs["r"][2] + legs["l"][2]) / 2 - (rest_hips + drop) * [1, 0, 1]
        hips.append(at * [0, 1, 0] if still or gait else at)
        for side, x in (("r", 1), ("l", -1)):
            ankle, _, hip = legs[side]
            # As far from its own hip as the source's from its own; a leg is as wide as it is far from the
            # middle: closer, they would be in one another.
            at = hips[-1] + turns["hips"] @ np.array([x * LEG_X, 0, 0]) + (ankle - hip)
            across = unit(turns["hips"][:, 0] * [1, 0, 1])
            at = at + across * x * max(0.0, apart - (at - hips[-1]) @ across * x)
            foot = turns[f"foot_{side}"]
            feet[side].append(foot)
            ankles[side].append(at if height is not None else at + [0, max(0.0, -lowest(foot, at)), 0])
    if height is not None:
        up = np.array([0, height - np.mean([at[1] for at in hips]), 0])
        hips = [at + up for at in hips]
        ankles = {s: [at + up for at in there] for s, there in ankles.items()}
    stride = 0.0
    if gait:
        # The last frame is the first one again.
        stride = planted({s: f[:-1] for s, f in feet.items()}, ankles) * count
        for side in "rl":
            ankles[side][-1] = ankles[side][0]
    joints = [[at + turns["hips"] @ np.array([x * LEG_X, 0, 0]) for x in (1, -1)] for at, (turns, *_) in zip(hips, poses)]
    if gait:
        # Low enough for both feet to be reached.
        short = max(np.linalg.norm(ankles[s][k] - joints[k][i]) for k in range(count) for i, s in enumerate("rl")
                    if lowest(feet[s][k], ankles[s][k]) < 0.1) - (THIGH + SHIN) * 0.995
        if short > 0:
            hips = [at - [0, 1.15 * short, 0] for at in hips]
            joints = [[at - [0, 1.15 * short, 0] for at in both] for both in joints]
    last = {}
    for k, (t, (turns, _, legs)) in enumerate(zip(times, poses)):
        for i, side in enumerate("rl"):
            ankle, knee, hip = legs[side]
            pole = (knee - hip) - unit(ankle - hip) * ((knee - hip) @ unit(ankle - hip))
            forward = -(feet[side][k][:, 2] + turns["hips"][:, 2])
            turns[f"leg_{side}"], turns[f"shin_{side}"] = bent(joints[k][i], ankles[side][k], pole * 2 + forward * 0.25)
        tracks["hips"]["position"].append((t, [round(float(v), 4) for v in hips[k] - [0, HIP, 0]]))
        for bone, parent in PARENT.items():
            q = quaternion(turns[parent].T @ turns[bone] if parent else turns[bone])
            if bone in last and q @ last[bone] < 0:
                q = -q
            last[bone] = q
            tracks[bone]["quat"].append((t, [round(float(v), 5) for v in q]))
    return times[-1], tracks, stride


def closed(tracks):
    """The clip's two ends brought together, for a loop: what they are apart is spread over it."""
    for chans in tracks.values():
        for chan, keys in chans.items():
            first, last, n = np.array(keys[0][1]), np.array(keys[-1][1]), len(keys) - 1
            if chan == "quat" and first @ last < 0:
                first = -first
            out = [(t, np.array(v) + (first - last) * k / n) for k, (t, v) in enumerate(keys)]
            keys[:] = [(t, [round(float(c), 5) for c in (unit(v) if chan == "quat" else v)]) for t, v in out]
            keys[-1] = (keys[-1][0], list(keys[0][1]))
    return tracks


# The shipped player's: (library, clip, name, options).
SHIPPED = [
    (0, "Idle_Loop", "idle", dict(still=True)),
    (0, "Jog_Fwd_Loop", "walk", dict(gait=True)),
    (0, "Sprint_Loop", "run", dict(gait=True)),
    (0, "Jump_Start", "jump_start", dict(end=0.45, speed=1.5, still=True)),
    (0, "Jump_Loop", "jump_loop", dict(still=True)),
    (0, "Jump_Land", "land", dict(speed=2.0, still=True, head=13)),
    (0, "Swim_Fwd_Loop", "swim", dict(height=7.0, still=True, head=30)),
    (0, "Swim_Idle_Loop", "tread", dict(height=10.5, still=True)),
    (0, "Dance_Loop", "dance", dict(head=0)),
    (1, "TreeChopping_Loop", "chop", dict(still=True)),
]


def keep(folder, name, source, length, tracks, stride, loop):
    if loop:
        closed(tracks)
    os.makedirs(folder, exist_ok=True)
    doc = {"source": source, "length": length, "loop": loop, "stride": round(stride / BB, 3), "tracks": tracks}
    with open(os.path.join(folder, name + ".json"), "w", encoding="utf-8") as fh:
        json.dump(doc, fh, separators=(",", ":"))
        fh.write("\n")
    print(f"{name}: {length:.2f} s, {stride / BB:.2f} blocks a cycle")


def main():
    if sys.argv[1:2] == ["all"]:
        sources = [Source(Model(path)) for path in sys.argv[2:4]]
        for library, clip, name, options in SHIPPED:
            source = f"Universal Animation Library {library + 1}: {clip}"
            keep(MOTIONS, name, source, *fit(sources[library], clip, **options), clip.endswith("_Loop"))
        return
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("file"), parser.add_argument("clip"), parser.add_argument("name")
    parser.add_argument("--from", dest="start", type=float, default=0.0)
    parser.add_argument("--to", type=float)
    parser.add_argument("--still", action="store_true", help="the hips stay over the same place")
    parser.add_argument("--gait", action="store_true", help="a cycle of steps, begun where the right foot lands")
    parser.add_argument("--head", type=float, help="how much its head is raised, in degrees (until it looks ahead)")
    parser.add_argument("--speed", type=float, default=1.0, help="how much faster it plays")
    parser.add_argument("--height", type=float, help="how high the hips of a body that lies are, in texels")
    parser.add_argument("--loop", action="store_true", help="it plays in a loop: its ends are joined")
    parser.add_argument("--out", default=MOTIONS, help="where the JSON goes")
    parser.add_argument("--glb", help="the `.glb` to write instead, for a pack")
    args = parser.parse_args()
    model = Model(args.file)
    if args.clip not in model.clips:
        sys.exit(f"no clip `{args.clip}`; it has: {', '.join(sorted(model.clips))}")
    length, tracks, stride = fit(Source(model), args.clip, args.start, args.to, args.still, args.gait, args.head, args.speed,
                                 args.height)
    if args.glb:
        if args.loop or args.gait:
            closed(tracks)
        ours, _ = read_glb(open(OURS, "rb").read())
        with open(args.glb, "wb") as fh:
            fh.write(clip_glb(ours["nodes"], args.name, tracks))
        going = f", stride: {stride / BB:.3f}" if args.gait else ""
        print(f"{args.glb}: (clip: \"{args.name}\", model: \"...\"{going}), {length:.2f} s")
        return
    keep(args.out, args.name, f"{os.path.basename(args.file)}: {args.clip}", length, tracks, stride,
         args.loop or args.gait)


if __name__ == "__main__":
    main()
