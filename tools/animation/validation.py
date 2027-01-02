"""What is measured of a clip, on the model as the game draws it: read back from the `.glb`, so that a fault of the solver shows too.

The feet are looked at where they are in the world: in the model, and as far on as the body went."""
import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "pixel_art"))
from rules import Fault  # noqa: E402
from .runtime import Bones  # noqa: E402

SAMPLES = 96
DEEPEST = 0.01       # blocks into the ground: a sixth of a unit, which no eye sees
ACTS = 0.0125        # and in the middle of a blow
SNAPS = 1480.0       # degrees a second of a joint in what it does where it stands: past it, it is not seen to move but to be elsewhere
RAKES = {"scratch": 2000.0}   # but for a quick foot
SLIDES = 0.02        # blocks a foot may stray while it is down
TURNS = 3200.0       # degrees a second of a joint, beside the length of the stride: faster is a jump
NEAR = 0.0025        # blocks from the ground: it is down
FASTEST = {False: 4.2, True: 7.5}   # strides a second of an animal with legs of 10 units; small ones go quicker
# No ground is under these.
ALOFT = {"fly", "glide", "swim", "tread", "float", "dabble", "hide", "hang", "climb", "cling", "slap", "claw", "drum", "jump_start", "fall"}
ONCE = {"jump_start", "land"}   # played once, by a body that is no longer how it was: they have no end to join to their beginning
HALF_TURN = 166.0    # degrees from how it stands to any moment of an act: the game goes there by the shortest way, which near a half turn is now one side, now the other
RESTS = {"idle", "lie", "sleep", "curl"}   # where it stays, and its weight is on the ground
HANGS = 0.03         # blocks between the ground and the lowest of one that rests, as it breathes in: past it, it is seen to hang over its shadow
ENDS = 0.5           # degrees between the end of a loop and its beginning


def soles(model):
    """The vertices of the sole of each leg: {limb: [(joint, where from it)]}, from the skinned meshes."""
    out = {}
    for n in model.nodes:
        if "skin" not in n or "_limb_" not in n["name"]:
            continue
        skin = model.js["skins"][n["skin"]]
        back = model.read(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
        at = model.js["meshes"][n["mesh"]]["primitives"][0]["attributes"]
        pos, held = model.read(at["POSITION"]), model.read(at["JOINTS_0"])[:, 0].astype(int)
        low = pos[:, 1] < pos[:, 1].min() + 1e-4
        corners = np.unique(np.round(pos[low], 5), axis=0)
        joint = int(np.bincount(held[low]).argmax())
        out[n["name"]] = skin["joints"][joint], np.c_[corners, np.ones(len(corners))] @ back[joint].T
    return out


def walked(model, clip, samples=SAMPLES):
    """(seconds, the places of every node at each moment)."""
    long = model.clips[clip][0]
    bones = Bones(model)
    return long, bones.matrices(*bones.sampled(clip, [long * k / samples for k in range(samples + 1)])[:2])


def measures(model, clip, stride=None, every=None, free=()):
    """The numbers of a clip. `stride`: the blocks a turn of its legs goes, for a gait; `free`: the legs that are meant to scrape the ground."""
    long, places = every or walked(model, clip)
    n = len(places) - 1
    feet, out = soles(model), {}
    lowest, what, contacts, paths, slides = 0.0, "", {}, {}, 0.0
    for name, (joint, corners) in feet.items():
        at = np.array([(corners @ p[joint].T)[:, :3] for p in places])
        if at[..., 1].min() < lowest:
            lowest, what = float(at[..., 1].min()), name
        down = at[..., 1].min(axis=1) < NEAR
        contacts[name], paths[name] = down, at.mean(axis=1)
        # Of the corner that stays down the longest, as the foot rolls: how far it strays in the world.
        go = np.zeros((n + 1, 3))
        if stride:
            go[:, 2] = -stride * np.arange(n + 1) / n
        for c in range(len(corners)):
            world, on = at[:, c] + go, at[:, c, 1] < NEAR
            for a, b in spans(on):
                if b - a >= 4 and not name.replace("_limb_", "_") in free:
                    # The first moment and the last are those of a foot that comes or goes.
                    part = world[a + 1:b][:, (0, 2)]
                    slides = max(slides, float(np.abs(part - part.mean(axis=0)).max()))
    below, high = {}, 0.0
    everything = vertices(model)
    for p in places[:: 4]:
        least = math.inf
        for joint, points in everything:
            low, part = float((points @ p[joint].T)[:, 1].min()), model.nodes[joint]["name"]
            below[part], least = max(below.get(part, 0.0), -low), min(least, low)
            if low < lowest - 1e-6:
                lowest, what = low, part
        high = max(high, least) if everything else 0.0
    spins = {}
    for (node, path), (times, values) in model.clips[clip][1].items():
        if path != "rotation" or len(times) < 3:
            continue
        q = values / np.linalg.norm(values, axis=1)[:, None]
        by = np.degrees(2 * np.arccos(np.clip(np.abs((q[1:] * q[:-1]).sum(axis=1)), 0, 1))) / np.maximum(np.diff(times), 1e-4)
        spins[model.nodes[node]["name"]] = float(by.max())
        out.setdefault("ends", 0.0)
        out["ends"] = max(out["ends"], float(np.degrees(2 * np.arccos(min(1.0, abs(q[0] @ q[-1]))))))
    worst = max(spins, key=spins.get) if spins else ""
    out.update({"deep": -lowest, "what": what, "high": high, "below": below, "slides": slides, "seconds": long, "spin": spins.get(worst, 0.0), "spins": worst, "contacts": contacts, "paths": paths,
                "air": float(np.mean([not any(d[k] for d in contacts.values()) for k in range(n)])) if contacts else 0.0})
    return out


def turned(model, clip, stands="idle", samples=48):
    """(degrees, joint): the farthest a joint of `clip` is from any way it has as the animal stands."""
    if stands not in model.clips or clip == stands:
        return 0.0, ""
    (rest, still), (long, tracks) = model.clips[stands], model.clips[clip]
    worst = 0.0, ""
    for key, track in tracks.items():
        if key[1] != "rotation" or key not in still:
            continue
        a, b = (_turns(*t, np.linspace(0.0, s, samples)) for t, s in ((still[key], rest), (track, long)))
        far = float(np.degrees(2 * np.arccos(min(1.0, np.abs(a @ b.T).min()))))
        worst = max(worst, (far, model.nodes[key[0]]["name"]))
    return worst


def _turns(times, values, at):
    """The quaternions of a track at the moments `at`."""
    q = values / np.linalg.norm(values, axis=1)[:, None]
    if len(q) == 1:
        return np.repeat(q, len(at), axis=0)
    i = np.clip(np.searchsorted(times, at, side="right") - 1, 0, len(q) - 2)
    part = np.clip((at - times[i]) / np.maximum(times[i + 1] - times[i], 1e-9), 0, 1)[:, None]
    after = np.where((q[i] * q[i + 1]).sum(axis=1)[:, None] < 0, -q[i + 1], q[i + 1])
    out = q[i] + (after - q[i]) * part
    return out / np.linalg.norm(out, axis=1)[:, None]


def spans(on):
    """(first, last) of each run of `True`; one that goes over the end of a loop is two."""
    out, start = [], None
    for k, v in enumerate([*on, False]):
        if v and start is None:
            start = k
        elif not v and start is not None:
            out.append((start, k - 1))
            start = None
    return out


def vertices(model):
    """[(node, points from it)] of all that is drawn."""
    out = []
    for i, n in enumerate(model.nodes):
        if "mesh" not in n:
            continue
        for prim in model.js["meshes"][n["mesh"]]["primitives"]:
            pos = model.read(prim["attributes"]["POSITION"])
            pos = np.c_[pos, np.ones(len(pos))]
            if "skin" not in n:
                out.append((i, pos))
                continue
            skin = model.js["skins"][n["skin"]]
            back = model.read(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
            held = model.read(prim["attributes"]["JOINTS_0"])[:, 0].astype(int)
            out += [(j, pos[held == k] @ back[k].T) for k, j in enumerate(skin["joints"]) if (held == k).any()]
    return out


def faults(name, m, stride=None, runs=False, long=10.0, gait=None, digs=False):
    """What is wrong with a clip, in words; empty when nothing is. `long`: of its legs, in units."""
    found = []
    if not digs and name not in ALOFT:
        # Each part by itself: one that may go there hides no other.
        for part, deep in m.get("below", {m["what"]: m["deep"]}).items():
            if deep > (DEEPEST if stride else ACTS):
                found.append(Fault("into_the_ground", f"{name}: goes {deep:.3f} blocks into the ground (`{part}`)", deep, part))
    if name in RESTS and m.get("high", 0.0) > HANGS:
        found.append(Fault("hangs_in_the_air", f"{name}: rests {m['high']:.3f} blocks over the ground", m["high"]))
    if m["slides"] > SLIDES and name not in ALOFT:
        found.append(Fault("foot_slides", f"{name}: a foot slides {m['slides']:.3f} blocks while it is down", m["slides"]))
    if m.get("ends", 0.0) > ENDS and name not in ONCE:
        found.append(Fault("loop_jumps", f"{name}: its end is {m['ends']:.1f} degrees from its beginning", m["ends"]))
    if not stride and name not in ALOFT and m["spin"] > RAKES.get(name, SNAPS):
        found.append(Fault("joint_snaps", f"{name}: `{m['spins']}` snaps, {m['spin']:.0f} degrees a second", m["spin"], m["spins"]))
    if not stride and m.get("turned", 0.0) > HALF_TURN:
        found.append(Fault("half_turn", f"{name}: `{m['turns']}` is {m['turned']:.0f} degrees from how it stands: it goes there by one side, then by the other", m["turned"], m["turns"]))
    if stride:
        most = FASTEST[runs] * (long / 10) ** -0.5
        if 1 / m["seconds"] > most:
            found.append(Fault("hurried_legs", f"{name}: {1 / m['seconds']:.1f} strides a second at its own speed, {most:.1f} at most for legs of that length", 1 / m["seconds"]))
        if gait == "walk" and m["air"] > 0:
            found.append(Fault("walks_on_air", f"{name}: at times no foot is down, in a walk", m["air"]))
        if m["spin"] * m["seconds"] > TURNS:
            found.append(Fault("joint_snaps", f"{name}: `{m['spins']}` jumps, {m['spin']:.0f} degrees a second", m["spin"], m["spins"]))
    return found
