"""What hangs from a body kept out of the ground: a tail carried higher, a head that lies less low, a body that lies on its belly
and not in the floor. The legs are `foot_ik`'s."""
import numpy as np

from .skeleton import points, turn

OVER = 0.05          # units above the ground
TAILS = ("tail", "tail_high", "tail_end")


def said(keys, t):
    """Between two keys, straight, as the game goes."""
    for (a, v), (b, w) in zip(keys, keys[1:]):
        if t <= b:
            u = (t - a) / max(b - a, 1e-9)
            return tuple(p + (q - p) * min(max(u, 0.0), 1.0) for p, q in zip(v, w))
    return keys[-1][1]


def posed(tracks, t):
    """{bone: (rotation, how far)} of tracks in degrees at `t`, for `Rig.places`."""
    return {b: (turn(*said(k["rotation"], t)) if "rotation" in k else None, np.array(said(k["position"], t)) if "position" in k else None)
            for b, k in tracks.items() if "rotation" in k or "position" in k}


def carried(rig, root, without=()):
    """The bones that `root` carries, itself too, but for those of `without` and what they carry."""
    out = []
    for b in rig.order:
        up = b
        while up and up != root and up not in without:
            up = rig.parent[up]
        if up == root and b not in without:
            out.append(b)
    return out


def corners(rig, bones):
    """[(bone, the corners of a box from its joint)] of all the boxes of `bones`; the eyelids are inside."""
    beast = rig.beast
    return [(box.bone, points(beast, box) - rig.joint[box.bone]) for box in beast.boxes if box.bone in bones and box.bone not in beast.blinks]


def lowest(places, boxes):
    return min((float((at @ places[b][1, :3]).min() + places[b][1, 3]) for b, at in boxes), default=99.0)


def body_of(rig):
    """What is neither leg, nor tail, nor head."""
    legs = {b for leg in rig.legs for b in leg.bones()}
    return corners(rig, carried(rig, "body", legs | set(TAILS) | {"neck", "head"}))


def moments(length, tracks):
    """Evenly, and at each of its keys when they are few: a blow is at its deepest on one."""
    n = max(9, round(16 * length))
    keys = {float(t) for said_ in tracks.values() for k in said_.values() if len(k) < 20 for t, _ in k}
    return sorted({length * k / n for k in range(n)} | keys)


def turned(rig, tracks, length, bone, boxes, way, most=130, over=OVER):
    """`tracks` with `bone` turned up by what it takes, no more, for none of `boxes` to be in the ground at any time."""
    if not boxes or not rig.has(bone):
        return tracks
    keys = tracks.get(bone, {}).get("rotation", [(0.0, (0.0, 0.0, 0.0)), (length, (0.0, 0.0, 0.0))])
    # From one moment to another it does not jump: one turn for all of them.
    best = None
    for up in range(0, most, 3):
        new = {**tracks, bone: {**tracks.get(bone, {}), "rotation": [(t, (v[0] + way * up, v[1], v[2])) for t, v in keys]}}
        low = min(lowest(rig.places(posed(new, t)), boxes) for t in moments(length, tracks))
        if best is None or low > best[0] + 0.02:
            best = low, new
        if low >= over:
            break
    return best[1]


def tails(rig, tracks, length):
    """A tail that hangs to the ground is carried over it."""
    for bone in TAILS:
        if rig.has(bone):
            tracks = turned(rig, tracks, length, bone, corners(rig, carried(rig, bone, [b for b in TAILS if b != bone])), -1)
    return tracks


def heads(rig, tracks, length):
    """A head that goes down stops at the ground; what hangs from it, a beard, may be in the grass."""
    nod = "neck" if rig.has("neck") else "head"
    boxes = [(box.bone, points(rig.beast, box) - rig.joint[box.bone]) for box in rig.beast.boxes if box.bone in carried(rig, nod) and box.bone not in rig.beast.blinks and "beard" not in box.name]
    return turned(rig, tracks, length, nod, boxes, 1, 60, 0.0)


def lowered(rig, tracks, length):
    """One whose legs are not led to the ground, a spider, a turtle: its body lower all along, until what is lowest of it touches."""
    return raised(rig, tracks, length, corners(rig, rig.order), down=True)


def raised(rig, tracks, length, boxes, down=False):
    """`tracks` with its body higher all along, by what it takes for none of `boxes` to be in the ground; `down`: or lower."""
    low = min(lowest(rig.places(posed(tracks, t)), boxes) for t in moments(length, tracks))
    if low >= OVER and not down:
        return tracks
    body = tracks.get("body", {})
    keys = body.get("position", [(0.0, (0.0, 0.0, 0.0)), (length, (0.0, 0.0, 0.0))])
    return {**tracks, "body": {**body, "position": [(t, (v[0], v[1] + OVER - low, v[2])) for t, v in keys]}}


def perched(rig, tracks, length, asleep=False):
    """One that rests on its feet: its tail carried over the ground, its body as low as its wings let it, its head as `rested` has it."""
    tracks = rested(rig, tails(rig, tracks, length), length, asleep)
    legs = {b for leg in rig.legs for b in leg.bones()}
    return raised(rig, tracks, length, corners(rig, [b for b in rig.order if b not in legs]))


def laid(rig, tracks, length, asleep=False):
    """One that lies, on its belly, its tail and its head on the ground beside it."""
    tracks = raised(rig, tracks, length, body_of(rig))
    tracks = tails(rig, tracks, length)
    tracks = rested(rig, tracks, length, asleep)
    return over(rig, tracks, length, without={b for leg in rig.legs for b in leg.bones()} | set(TAILS))


def rested(rig, tracks, length, asleep):
    """Its head level, over the ground, its neck as near as may be to how it was; asleep, as low as it may lie."""
    nod = "neck" if rig.has("neck") else "head"
    if not rig.has("head"):
        return tracks
    first = posed(tracks, 0.0)
    turns = {b: said(tracks.get(b, {}).get("rotation", [(0.0, (0.0, 0.0, 0.0))]), 0.0) for b in ("neck", "head")}
    throat, face = corners(rig, carried(rig, "neck", ("head",))) if nod == "neck" else [], corners(rig, carried(rig, "head"))
    best = None
    for neck in (range(-60, 61, 5) if nod == "neck" else (0,)):
        for head in (range(-60, 61, 5) if nod == "neck" else range(-25, 11, 5)):
            pose = {**first, "head": (turn(head, *turns["head"][1:]), first.get("head", (None, None))[1])}
            if nod == "neck":
                pose["neck"] = (turn(neck, *turns["neck"][1:]), first.get("neck", (None, None))[1])
            places = rig.places(pose)
            low, high = min(lowest(places, throat), lowest(places, face)), lowest(places, face)
            lean = abs(neck + head) if nod == "neck" else abs(head)
            cost = 40.0 * max(0.0, 0.25 - low) + lean * 0.12 + (1.0 * max(high, 0.0) + 0.02 * abs(neck - turns["neck"][0]) if asleep else 0.2 * abs(neck - turns["neck"][0]))
            if best is None or cost < best[0]:
                best = cost, neck, head
    for b, v in ((nod, best[1] if nod == "neck" else best[2]), ("head", best[2])):
        keys = tracks.get(b, {}).get("rotation", [(0.0, turns[b]), (length, turns[b])])
        tracks = {**tracks, b: {**tracks.get(b, {}), "rotation": [(t, (k[0] - turns[b][0] + v, k[1], k[2])) for t, k in keys]}}
    return tracks


def limbs(rig):
    """[(bone, corners from its joint)] of the legs that bend: their tops, their knees, their soles."""
    out, beast = [], rig.beast
    for box, high, _, low, _ in beast.limbs:
        foot = next((b for b, p, _ in beast.bones if p == low and b in beast.feet), low)
        ring = np.array([(x, 0.0, z) for x in box.b[:2] for z in box.b[4:6]])
        for bone, y in ((high, rig.joint[high][1]), (low, rig.joint[low][1]), (foot, max(box.b[2], 0.0))):
            out.append((bone, ring + (0.0, y, 0.0) - rig.joint[bone]))
    return out


def over(rig, tracks, length, without=(), n=24):
    """A clip written by hand whose lowest point goes into the ground: its body is carried up by as much, when it does."""
    boxes = corners(rig, [b for b in rig.order if b not in without]) + [one for one in limbs(rig) if one[0] not in without]
    times = [length * k / n for k in range(n + 1)]
    need = np.array([max(0.0, 0.02 - lowest(rig.places(posed(tracks, t)), boxes)) for t in times])
    if need.max() < 0.05:
        return tracks
    # Softly, and never less than it takes.
    soft = need.copy()
    for _ in range(6):
        soft = np.maximum(need, (np.roll(soft[:-1], 1)[np.arange(n + 1) % n] + 2 * soft + np.roll(soft[:-1], -1)[np.arange(n + 1) % n]) / 4)
    body = tracks.get("body", {})
    keys = body.get("position", [(0.0, (0.0, 0.0, 0.0)), (length, (0.0, 0.0, 0.0))])
    at = sorted({*times, *(t for t, _ in keys)})
    lifted = [(t, tuple(float(v) + (float(np.interp(t, times, soft)) if k == 1 else 0.0) for k, v in enumerate(said(keys, t)))) for t in at]
    return {**tracks, "body": {**body, "position": lifted}}
