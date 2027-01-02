"""An animal's body made of sections, by its landmarks: what stands between the box and the beast. Each function makes one part of the body, for a build or for another; none makes an
animal. The sections, the lofts and the strips are of `tools/modelling/`, which knows no animal.

Places are (x, y, z) in units of 16 a block, the animal facing -Z, its right side +X. What is said of a side is said of the right one."""
import os
import sys
from dataclasses import dataclass

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from modelling import checks, curves, forms  # noqa: E402
from modelling.sections import Square  # noqa: E402

# The sides of a leg, whose section is seen from above.
LEG = ("outer", "back", "inner", "front")


@dataclass(frozen=True)
class Station:
    """A section of a trunk, a neck or a head, with four corners: how far back, its top and its bottom, half its width, and how wide it is at its top and its bottom, shares of that.
    `hold`: its bone, or {bone: how much}. `lean`: how far it leans back from upright, in degrees: that of a neck that rises."""
    z: float
    top: float
    low: float
    wide: float
    hold: object = "body"
    ridge: float = 1.0
    keel: float = 1.0
    lean: float = 0.0


def along(stations):
    """A skin over stations, from the nose to the tail: a trunk, a neck with it, a head."""
    ringed = []
    for s in stations:
        half, a = (s.top - s.low) / 2, np.radians(s.lean)
        outline = Square(s.wide, half, half, s.ridge, s.keel).outline()
        ringed.append(np.stack([outline[:, 0], s.low + half + outline[:, 1] * np.cos(a), s.z + outline[:, 1] * np.sin(a)], 1))
    return forms.loft(ringed, holds=[s.hold for s in stations])


@dataclass(frozen=True)
class Ring:
    """A section of a leg, level: its height, half its width, how far it goes before and behind the line of its hip, and its bone. `x`: how far out its middle is from the hip's."""
    y: float
    wide: float
    fore: float
    back: float
    hold: object
    x: float = 0.0


def standing(hip, rings):
    """A leg from its top to its sole. `hip`: the line (x, z) it hangs from."""
    x, z = hip
    ringed = []
    for r in rings:
        half = (r.fore + r.back) / 2
        flat = Square(r.wide, half, half).outline()
        # Seen from above, its back is up.
        ringed.append(np.stack([x + r.x + flat[:, 0], np.full(len(flat), r.y), z + (r.back - r.fore) / 2 + flat[:, 1]], 1))
    return forms.loft(ringed, LEG, [r.hold for r in rings], lids=("hip", "sole"))


def leaf(foot, tip, wide, thick, face=(0, 0, -1), belly=0.4, blunt=0.0, foot_wide=0.8, hold="head"):
    """An ear: a flat blade from its foot to its tip, the widest at a share `belly` of its length, whose `inner` side looks to `face`; `belly` 0: it only narrows. `blunt`: how wide its end still is, a share of
    `wide`; at 0 it is a point."""
    foot, tip = np.array(foot, float), np.array(tip, float)
    across, face = _stands(tip - foot, face)
    ringed, holds = [], []
    for t, w, d in ((0.0, foot_wide, 1.0), *([(belly, 1.0, 0.85)] if belly else []), (1.0, blunt, 0.6 if blunt else 0.0)):
        flat = Square(wide * w / 2, thick * d / 2, thick * d / 2).outline()
        ringed.append(foot + (tip - foot) * t + np.outer(flat[:, 0], across) + np.outer(flat[:, 1], face))
        holds.append(hold)
    return forms.loft(ringed, ("edge", "inner", "other_edge", "back"), holds, lids=("root", "tip"))


def spike(foot, tip, wide, thick, out=(1, 0, 0), hold="head"):
    """What ends in a point: a lock of long hair, a claw, a tusk. `wide` at its foot, its flat side turned to `out`."""
    return leaf(foot, tip, wide, thick, out, belly=0, foot_wide=1.0, hold=hold)


def _stands(way, face):
    """(across, towards `face`), square to `way` and to each other, as `forms.loft` turns."""
    way, face = way / np.linalg.norm(way), np.array(face, float)
    face = face - (face @ way) * way
    face = face / np.linalg.norm(face)
    return np.cross(face, way), face


def eye(a, name, skin, at, painted, wide=2, tall=1.5, yaw=None, pitch=None, out=0.14, deep=1.4, bone="head"):
    """Two eyes: thin boxes let into the skin of a head, the way it looks there. Boxes, for an eye is a few texels that must be right, and for the lids that close over it
    (`skeleton.lids`). `at`: how high and how far back the middle of the right one is; `painted`: lines of letters from its inner corner out, and {letter: (ramp, shade)}. `yaw`, `pitch`:
    turned otherwise than the skin, in degrees from ahead to the side, and up."""
    lines, colours = painted
    y, z = at
    found = checks.struck(skin, (40.0, y, z), (-1, 0, 0))
    if found is None:
        raise ValueError(f"{name}: no skin beside {at}")
    x, n = float(found[0][0]), found[1]
    yaw = float(np.degrees(np.arctan2(n[0], -n[2]))) if yaw is None else yaw
    pitch = float(np.degrees(np.arcsin(n[1]))) if pitch is None else pitch
    for side, sign in (("r", 1), ("l", -1)):
        def paint(t, outer=sign):
            if t.face != "north":
                return colours["."]
            # The first column is that of the right.
            column = t.fw - 1 - t.fcol if outer > 0 else t.fcol
            return colours[lines[t.frow][column]]
        # About the middle of its face, which comes out of the head by `out`.
        a.box(f"{name}_{side}", bone, (x * sign - wide / 2, x * sign + wide / 2, y - tall / 2, y + tall / 2, z - out, z - out + deep), paint, tilt=(pitch, -yaw * sign, 0), about=(x * sign, y, z))
        a.boxes[-1].w, a.boxes[-1].h, a.boxes[-1].d = wide, tall, 1


def level(t, y):
    """Whether a texel of a side is in the one row at a height: a mouth, a stripe."""
    return 0 <= t.y - y < 0.5


def mirror(mesh):
    """The left one, from the right."""
    return mesh.mirrored(bone=lambda b: b[:-2] + "_l" if b.endswith("_r") else b)


def tail(points, radii, holds, sides=4, flat=1.0, steps=1, tip=True):
    """A tail along a line of points, as thick as `radii` say; `holds`: a bone for each point, and between two points between two bones."""
    line = curves.spline(points, steps)
    wide = np.linspace(0, len(points) - 1, len(line))
    held = []
    for at in wide:
        k = min(int(at), len(points) - 2)
        t = at - k
        one = {}
        for bone, w in ((holds[k], 1 - t), (holds[k + 1], t)):
            one[bone] = one.get(bone, 0) + w
        held.append({b: w for b, w in one.items() if w > 0.01})
    return forms.tube(line, radii, sides, flat, tip, up=(0, 1, 0), holds=held)
