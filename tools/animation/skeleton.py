"""The joints of an animal: those its boxes were given (`tools/creature_models/beasts.py`), and those added here so that it can
live: ankles, hips of their own, ears, eyelids. At rest nothing moves by it, and no texel changes."""
import math
from dataclasses import dataclass

import numpy as np

MOST_BONES = 32   # the game moves no more in one creature (`MOST_BONES`, `part.rs`)
REAR = ("rump", "loins", "flank", "hips", "haunch")
# Painted as an eye: what a lid comes over.
EYES = {"eye", "glint", "iris"}
LID_IN, LID_OUT = 0.06, 0.14


def turn(x=0.0, y=0.0, z=0.0):
    """Around X, then Y, then Z, in degrees, as the clips say it."""
    (a, b, c), (p, q, r) = ((math.sin(math.radians(v)) for v in (x, y, z)), (math.cos(math.radians(v)) for v in (x, y, z)))
    return (np.array([[r, -c, 0], [c, r, 0], [0, 0, 1]]) @ np.array([[q, 0, b], [0, 1, 0], [-b, 0, q]])
            @ np.array([[1, 0, 0], [0, p, -a], [0, a, p]]))


def quaternion(m):
    """(x, y, z, w) of a rotation."""
    w = math.sqrt(max(0.0, 1 + m[0][0] + m[1][1] + m[2][2])) / 2
    if w > 0.1:
        return np.array([(m[2][1] - m[1][2]) / (4 * w), (m[0][2] - m[2][0]) / (4 * w), (m[1][0] - m[0][1]) / (4 * w), w])
    i = int(np.argmax([m[0][0], m[1][1], m[2][2]]))
    j, k = (i + 1) % 3, (i + 2) % 3
    s = math.sqrt(max(1e-12, 1 + m[i][i] - m[j][j] - m[k][k])) * 2
    q = np.zeros(4)
    q[i], q[j], q[k], q[3] = s / 4, (m[j][i] + m[i][j]) / s, (m[k][i] + m[i][k]) / s, (m[k][j] - m[j][k]) / s
    return q


@dataclass
class Leg:
    name: str
    side: str          # "r" or "l"
    back: bool
    parent: str
    top: np.ndarray    # its joints at rest
    knee: np.ndarray
    ankle: np.ndarray
    toe: np.ndarray    # the front edge of its sole
    heel: np.ndarray
    bends: int         # 1: its middle joint points forward, as a horse's knee; -1: backward, as its hock or a bird's
    foot: str          # the bone of its foot

    @property
    def long(self):
        return float(np.linalg.norm(self.knee - self.top) + np.linalg.norm(self.ankle - self.knee))

    def bones(self):
        return f"{self.name}_{self.side}", f"{self.name}_bend_{self.side}", f"{self.name}_low_{self.side}", self.foot


class Rig:
    """The bones of an animal, their places at rest, and its legs."""

    def __init__(self, beast):
        self.beast = beast
        self.parent = {b: p for b, p, _ in beast.bones}
        self.joint = {b: np.array(at, float) for b, _, at in beast.bones}
        self.order = [b for b, *_ in beast.bones]
        self.legs = [self._leg(limb, name, back, side) for (name, _, _, back) in beast.legs for side in "rl"
                     for limb in beast.limbs if limb[0].name == f"{name}_limb_{side}"]

    def _leg(self, limb, name, back, side):
        box, high, _, low, _ = limb
        foot = next(b for b, p, _ in self.beast.bones if p == low and b in self.beast.feet)
        x, z0, z1 = self.joint[high][0], box.b[4], box.b[5]
        for own in self.beast.boxes:
            if own.bone == foot:
                at = points(self.beast, own)
                z0, z1 = min(z0, at[:, 2].min()), max(z1, at[:, 2].max())
        # One that `kneels` has its hind knees low and forward, as ours are: an elephant shows no hock.
        bends = -1 if back and not self.beast.gait.get("kneels") or self.beast.gait.get("biped") else 1
        leg = Leg(name, side, back, self.parent[high], self.joint[high], self.joint[low], self.joint[foot],
                   np.array((x, 0, z0)), np.array((x, 0, z1)), bends, foot)
        hams = [points(self.beast, one) - leg.top for one in self.beast.boxes if one.bone == high]
        # A thigh on a bone of its own, as a frog's: it goes with the leg as far as the ground lets it.
        leg.meat = next((b for b, p, _ in self.beast.bones if p == high and not b.startswith(f"{name}_") and any(one.bone == b for one in self.beast.boxes)), None)
        leg.ham = np.concatenate(hams) if hams else np.zeros((0, 3))
        # All of its foot, from its ankle.
        own = [points(self.beast, one) - leg.ankle for one in self.beast.boxes if one.bone == foot]
        sole = np.array([(box.b[a] - x, y - leg.ankle[1], z - leg.ankle[2]) for a in (0, 1) for y in (0.0, leg.ankle[1]) for z in (box.b[4], box.b[5])])
        leg.hoof = np.concatenate([sole, *own])
        leg.half = (box.b[1] - box.b[0]) / 2, (box.b[5] - box.b[4]) / 2
        return leg

    def has(self, bone):
        return bone in self.joint

    @property
    def rear(self):
        """What carries the hind legs."""
        return "pelvis" if self.has("pelvis") else "body"

    def places(self, pose):
        """Where each bone is, as 4 x 4, its model at `pose`: bone -> (rotation, how far from its place)."""
        out = {}
        for b in self.order:
            r, p = pose.get(b, (None, None))
            m = np.eye(4)
            if r is not None:
                m[:3, :3] = r
            parent = self.parent[b]
            m[:3, 3] = self.joint[b] - (self.joint[parent] if parent else 0) + (p if p is not None else 0)
            out[b] = out[parent] @ m if parent else m
        return out


def points(beast, box):
    """The corners of a box at rest, in the model."""
    about = np.array(box.about if box.about is not None else next(at for b, _, at in beast.bones if b == box.bone), float)
    g = box.grow
    x, y, z = ((box.b[2 * k] - g, box.b[2 * k + 1] + g) for k in range(3))
    return np.array([turn(*box.tilt) @ (np.array((a, b, c), float) - about) + about for a in x for b in y for c in z])


def _middle(box):
    x0, x1, y0, y1, z0, z1 = box.b
    return np.array(((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2))


def _move(beast, box, bone):
    """Hangs a box from another bone; it is turned about the same point, and painted as if it had not moved."""
    joint = {b: at for b, _, at in beast.bones}
    if box.about is None:
        box.about = joint[box.bone]
    if not hasattr(box, "was"):
        box.was = (box.bone, joint[box.bone])
    box.bone = bone


def _bone(beast, name, parent, at, under=()):
    """A bone put after its parent; those of `under` hang from it from now on."""
    at_ = next(i for i, (b, *_) in enumerate(beast.bones) if b == parent) + 1
    bones = [(b, name if b in under else p, j) for b, p, j in beast.bones]
    bones.insert(at_, (name, parent, tuple(float(v) for v in at)))
    beast.bones = bones


def ankles(beast):
    """A bone for the foot of each leg, which holds its sole flat on the ground while the leg turns over it."""
    beast.feet = set()
    for name, top, knee, _ in beast.legs:
        for side in "rl":
            low = f"{name}_low_{side}"
            own = next((b for b, p, _ in beast.bones if p == low and b.startswith(("foot", "palm"))), None)
            if own is None:
                own = f"{name}_foot_{side}"
                x, _, z = next(at for b, _, at in beast.bones if b == low)
                _bone(beast, own, low, (x, min(2.0, max(0.28 * top, 0.35), 0.6 * knee), z))
                for box in beast.boxes:
                    if box.bone == low and points(beast, box)[:, 1].min() < 0.5:
                        _move(beast, box, own)   # its claws
            beast.feet.add(own)


def hips(beast):
    """The rear of a trunk made of two boxes or more moves by itself: what the hind legs push."""
    behind = [b for b in beast.boxes if b.bone == "body" and b.name.startswith(REAR)]
    hind = [next(at for b, _, at in beast.bones if b == f"{name}_r") for name, _, _, back in beast.legs if back]
    if not behind or not hind or any(b == "pelvis" for b, *_ in beast.bones):
        return
    first = min(behind, key=lambda b: b.b[4])
    z = first.b[4]
    if z >= hind[0][2] - 0.1:
        return
    legs = {f"{name}_{s}" for name, _, _, back in beast.legs if back for s in "rl"}
    tails = {b for b, p, _ in beast.bones if p == "body" and b.startswith("tail")}
    _bone(beast, "pelvis", "body", (0, _middle(first)[1], z), legs | tails)
    for box in beast.boxes:
        if box.bone == "body" and _middle(box)[2] > z + 0.5 * (box.b[5] - box.b[4]) - 1e-6:
            _move(beast, box, "pelvis")


def ears(beast):
    """A bone for each ear, at its root."""
    for side in "rl":
        own = [b for b in beast.boxes if b.name.startswith(("ear", "tuft")) and b.name.endswith(f"_{side}") and b.bone in ("head", "ears")]
        if not own or not own[0].name.startswith("ear"):
            continue
        ear = own[0]
        x0, x1, y0, _, z0, z1 = ear.b
        name = f"flap_{side}"
        _bone(beast, name, ear.bone, ear.about or ((x0 + x1) / 2, y0, (z0 + z1) / 2))
        for box in own:
            _move(beast, box, name)


def lids(beast, Box, asks, fine):
    """Eyelids: thin boxes inside the head, in front of which the eyes are painted; to blink, they come out by a hair. `asks(box,
    face)`: what its painter says of each texel of a face."""
    # Neither those that have some already, nor spiders and bees, whose eyes never close.
    if beast.gait.get("spider") or beast.name == "bee" or any(b == "lids" for b, *_ in beast.bones) or not any(b == "head" for b, *_ in beast.bones):
        return
    found = {"r": [], "l": []}
    for box in [b for b in beast.boxes if b.bone == "head"]:
        g = box.grow
        x0, x1, y0, y1, z0, z1 = (v - g if k % 2 == 0 else v + g for k, v in enumerate(box.b))
        for face in ("east", "west", "north"):
            said = asks(box, face)
            at = [(r, c) for r, line in enumerate(said) for c, (ramp, _) in enumerate(line) if ramp in EYES]
            for side in "rl":
                half = len(said[0]) / 2
                mine = at if face == ("east" if side == "r" else "west") else \
                    [(r, c) for r, c in at if (side == "r" if x0 > 0 else side == "l" if x1 < 0 else (c < half) == (side == "r"))] if face == "north" else []
                if not mine:
                    continue
                r0, r1 = min(r for r, _ in mine), max(r for r, _ in mine) + 1
                c0, c1 = min(c for _, c in mine), max(c for _, c in mine) + 1
                # A box is not always a whole number of texels: how large one is, along its face and down.
                down, along = (y1 - y0) / len(said), ((z1 - z0) if face != "north" else (x1 - x0)) / len(said[0])
                top, low = y1 - r0 * down, y1 - r1 * down
                deep = min(1.0, (x1 - x0) / 2 - 0.1) if face != "north" else min(1.0, (z1 - z0) / 2)
                # Two lids of one eye, at the corner of a head, are a hair apart.
                e = 0.05 + 0.045 * (len(found[side]) % 2)
                inner = LID_IN + 0.5 * (e - 0.05)
                if face == "east":
                    b = (x1 - inner - deep, x1 - inner, low + e, top - e, z1 - c1 * along + e, z1 - c0 * along - e)
                elif face == "west":
                    b = (x0 + inner, x0 + inner + deep, low + e, top - e, z0 + c0 * along + e, z0 + c1 * along - e)
                else:
                    b = (x1 - c1 * along + e, x1 - c0 * along - e, low + e, top - e, z0 + inner, z0 + inner + deep)
                found[side].append((box, face, (r0, c0), b, (r1 - r0, c1 - c0)))
    beast.lids = []
    for side, mine in found.items():
        if not mine:
            continue
        name = f"lid_{side}"
        middle = np.mean([((b[0] + b[1]) / 2, (b[2] + b[3]) / 2, (b[4] + b[5]) / 2) for *_, b, _ in mine], axis=0)
        _bone(beast, name, "head", middle)
        out = LID_IN + LID_OUT
        faces = {face for _, face, *_ in mine}
        way = np.array((0.0 if faces == {"north"} else out if side == "r" else -out, 0.0, -out if "north" in faces else 0.0))
        beast.blinks[name] = tuple(float(v) for v in turn(*mine[0][0].tilt) @ way)
        for k, (box, face, corner, b, (high, wide)) in enumerate(mine):
            lid = Box(f"shut{k}_{side}", name, (0, 1, 0, 1, 0, 1), lambda t: ("lid", 0.5))
            lid.b, lid.tilt = b, box.tilt
            lid.about = box.about or next(at for one, _, at in beast.bones if one == "head")
            across, deep = wide / fine, 1.0
            lid.w, lid.h, lid.d = (across, high / fine, deep) if face == "north" else (deep, high / fine, across)
            beast.boxes.append(lid)
            beast.lids.append((lid, box, face, corner))


def articulated(beast, Box, asks, fine):
    """The animal with all its joints."""
    beast.blinks, beast.lids = {}, []
    ankles(beast)
    hips(beast)
    ears(beast)
    lids(beast, Box, asks, fine)
    return beast
