"""Gives the boxes of an animal the shape of a body, and leaves every texel where it is. A box keeps its six faces and their picture; it is cut across, and each cut is made wider, narrower,
or moved: a chest goes into a waist, a thigh into a hock, an ear to its point. All stays square: a section has four corners, and no edge is cut off.

So a coat that was looked at and chosen is the same picture, to the pixel, on a better body; and since what an animal does is worked out from its boxes, its clips are the same too.

What a part is, is known by its name (`part`); what an animal is built like, by its family (`BUILDS`, `FAMILY`)."""
import numpy as np

AXIS = {"x": 0, "y": 1, "z": 2}
OTHERS = {"x": (1, 2), "y": (0, 2), "z": (0, 1)}


class Rings:
    """Cuts across a box along one of its axes: [(where, 0 to 1 from its lowest end, how large along the two other axes, how far moved along them, in shares of its size)]."""

    def __init__(self, box, axis, rings):
        self.axis, self.others = AXIS[axis], OTHERS[axis]
        b, g = box.b, box.grow
        self.low, self.high = (np.array([b[2 * k + i] + (g if i else -g) for k in range(3)], float) for i in (0, 1))
        self.at = np.array([r[0] for r in rings], float)
        self.says = np.array([(*r[1:], *(0.0,) * (5 - len(r))) for r in rings], float)

    def cuts(self):
        return {self.axis: self.at}

    def __call__(self, p):
        size, middle = self.high - self.low, (self.low + self.high) / 2
        t = (p[self.axis] - self.low[self.axis]) / size[self.axis]
        says = [np.interp(t, self.at, self.says[:, k]) for k in range(4)]
        out = np.array(p, float)
        for axis, much, moved in zip(self.others, says[:2], says[2:]):
            out[axis] = middle[axis] + (p[axis] - middle[axis]) * much + moved * size[axis]
        return out


class Carve:
    """What is done to one box: `local`, in the box before it is turned, then `world`, where it stands. `level`: it is not turned at all, the line of the trunk leans for it."""

    def __init__(self, local=(), world=None, at=(), level=False):
        self.local, self.world, self.level = tuple(local), world, level
        self.cut = {}
        for one in self.local:
            for axis, where in one.cuts().items():
                self.cut[axis] = sorted({*self.cut.get(axis, ()), *map(float, where)})
        if len(at):
            self.cut[2] = sorted({*self.cut.get(2, ()), *map(float, at)})

    def still(self):
        """The same, for what goes with the box without being cut: its eyelids."""
        other = Carve(self.local, self.world, level=self.level)
        other.cut = {}
        return other

    def before(self, p):
        for one in self.local:
            p = one(p)
        return p

    def after(self, p):
        return self.world(p) if self.world else p


# ------------------------------------------------------------------ trunks
class Line:
    """The line of a trunk, from its front to its rear: its boxes as one body, without a step between them. `says`: [(where, 0 to 1, how much higher its top is and how much higher its
    bottom, in shares of its height, how wide, how wide at its top and at its bottom)]."""

    def __init__(self, boxes, says, rests=False):
        """`rests`: its lowest place is as low as that of its boxes, for the clips lay it down by them."""
        self.sag = 0.0
        self.boxes = sorted(boxes, key=lambda b: b.b[4])
        self.front, self.rear = self.boxes[0].b[4], max(b.b[5] for b in self.boxes)
        of = lambda b: (b.b[2], b.b[3], (b.b[1] - b.b[0]) / 2)
        places = [(self.front, of(self.boxes[0])), *(((b.b[4] + b.b[5]) / 2, of(b)) for b in self.boxes), (self.rear, of(self.boxes[-1]))]
        self.z = np.array([z for z, _ in places])
        self.even = np.array([v for _, v in places])
        self.at, self.says = np.array([s[0] for s in says], float), np.array([s[1:] for s in says], float)
        # No ring so near another that the facets between them are slivers.
        cuts = []
        for z in sorted({*(self.front + self.at * (self.rear - self.front)), *(b.b[4] for b in self.boxes), self.rear}):
            if not cuts or z - cuts[-1] > 0.04 * (self.rear - self.front) or any(abs(z - e) < 1e-6 for b in self.boxes for e in b.b[4:6]):
                cuts.append(float(z))
        self.cuts = cuts
        self.sag = min(self.section(z)[0] for z in cuts) - min(b.b[2] for b in self.boxes) if rests else 0.0

    def box_at(self, z):
        return next((b for b in self.boxes if b.b[4] - 1e-6 <= z <= b.b[5] + 1e-6), self.boxes[0] if z < self.front else self.boxes[-1])

    def section(self, z):
        """(bottom, top, half its width, and how wide at its top and at its bottom) of the body it becomes."""
        low, top, wide = (np.interp(z, self.z, self.even[:, k]) for k in range(3))
        up, down, fat, ridge, keel = (np.interp((z - self.front) / (self.rear - self.front), self.at, self.says[:, k]) for k in range(5))
        high = top - low
        return low + down * high - self.sag, top + up * high, wide * fat, ridge, keel

    def half(self, y, z):
        """Half its width at a height."""
        low, top, wide, ridge, keel = self.section(z)
        return wide * (keel + (ridge - keel) * min(max((y - low) / (top - low), 0.0), 1.0))

    def onto(self, box=None):
        """Where a place of the boxes goes; `box`: whose place it is, when it is one of the line's."""
        def moved(p):
            x, y, z = p
            b = box or self.box_at(z)
            low, top, wide, ridge, keel = self.section(z)
            share = (y - b.b[2]) / (b.b[3] - b.b[2])
            kept = min(max(share, 0.0), 1.0)
            # What stands out of the body stands as far out of it as it did.
            return np.array((x * wide * (keel + (ridge - keel) * kept) / ((b.b[1] - b.b[0]) / 2), low + kept * (top - low) + (share - kept) * (b.b[3] - b.b[2]), z))
        return moved


# where, top, bottom, wide, wide at its top, wide at its bottom
TRUNKS = {
    # Deep in the chest, drawn up at the waist.
    "dog": [(0, -0.06, 0.06, 0.84, 0.86, 0.8), (0.16, 0.05, 0.0, 1.05, 0.8, 0.8), (0.42, 0.0, 0.02, 1.03, 0.86, 0.82), (0.66, -0.03, 0.2, 0.9, 0.92, 0.88), (0.86, 0.02, 0.16, 1.02, 0.86, 0.9), (1, -0.1, 0.24, 0.72, 0.88, 0.9)],
    "cat": [(0, -0.08, 0.06, 0.84, 0.86, 0.8), (0.16, 0.0, 0.0, 1.04, 0.82, 0.82), (0.45, -0.05, 0.06, 1.0, 0.88, 0.84), (0.68, -0.02, 0.18, 0.94, 0.9, 0.88), (0.88, 0.0, 0.14, 1.04, 0.84, 0.9), (1, -0.14, 0.24, 0.74, 0.86, 0.9)],
    "deer": [(0, -0.06, 0.1, 0.8, 0.86, 0.82), (0.14, 0.03, 0.0, 1.04, 0.8, 0.84), (0.42, -0.05, 0.02, 1.05, 0.88, 0.86), (0.68, -0.03, 0.18, 0.94, 0.92, 0.9), (0.86, 0.03, 0.14, 1.06, 0.84, 0.9), (1, -0.1, 0.24, 0.74, 0.88, 0.9)],
    "horse": [(0, -0.05, 0.1, 0.82, 0.88, 0.84), (0.14, 0.03, 0.02, 1.02, 0.78, 0.88), (0.4, -0.07, 0.02, 1.05, 0.84, 0.88), (0.66, -0.03, 0.13, 1.0, 0.86, 0.9), (0.84, 0.03, 0.13, 1.05, 0.82, 0.92), (1, -0.1, 0.24, 0.74, 0.88, 0.9)],
    "cow": [(0, -0.05, 0.1, 0.84, 0.9, 0.84), (0.12, 0.02, 0.0, 1.0, 0.82, 0.86), (0.4, -0.03, 0.02, 1.06, 0.86, 0.9), (0.68, 0.0, 0.08, 1.04, 0.88, 0.9), (0.86, 0.02, 0.12, 1.04, 0.86, 0.9), (1, -0.08, 0.2, 0.82, 0.9, 0.9)],
    "pig": [(0, -0.1, 0.1, 0.82, 0.9, 0.86), (0.2, 0.0, 0.0, 1.0, 0.84, 0.9), (0.5, 0.03, 0.0, 1.06, 0.84, 0.92), (0.8, 0.0, 0.04, 1.02, 0.84, 0.92), (1, -0.16, 0.16, 0.76, 0.9, 0.9)],
    "boar": [(0, -0.08, 0.08, 0.84, 0.84, 0.86), (0.2, 0.03, 0.0, 1.04, 0.72, 0.88), (0.5, 0.0, 0.04, 1.02, 0.8, 0.88), (0.8, 0.0, 0.1, 1.0, 0.84, 0.9), (1, -0.16, 0.2, 0.74, 0.88, 0.9)],
    "bear": [(0, -0.08, 0.1, 0.84, 0.88, 0.86), (0.16, 0.04, 0.02, 1.02, 0.8, 0.9), (0.42, 0.0, 0.0, 1.04, 0.84, 0.92), (0.72, 0.0, 0.03, 1.04, 0.86, 0.92), (0.88, -0.03, 0.08, 0.96, 0.84, 0.92), (1, -0.24, 0.24, 0.66, 0.9, 0.9)],
    "fleece": [(0, -0.1, 0.1, 0.84, 0.86, 0.86), (0.14, 0.0, 0.0, 1.0, 0.86, 0.9), (0.5, 0.03, 0.0, 1.05, 0.86, 0.92), (0.84, 0.0, 0.02, 1.02, 0.86, 0.9), (1, -0.12, 0.14, 0.84, 0.88, 0.88)],
    # Small ones carry their back in a bow.
    "small": [(0, -0.14, 0.06, 0.8, 0.86, 0.88), (0.22, -0.03, 0.0, 1.0, 0.82, 0.92), (0.58, 0.05, 0.0, 1.05, 0.78, 0.94), (0.82, -0.04, 0.03, 1.0, 0.8, 0.92), (1, -0.28, 0.14, 0.7, 0.88, 0.9)],
    "low": [(0, -0.1, 0.1, 0.84, 0.86, 0.9), (0.3, 0.0, 0.0, 1.04, 0.76, 0.94), (0.7, 0.0, 0.0, 1.0, 0.78, 0.94), (1, -0.1, 0.14, 0.72, 0.86, 0.9)],
    # A fish is an almond from above, and a lens cut across.
    "fish": [(0, -0.14, 0.14, 0.7, 0.66, 0.66), (0.14, -0.02, 0.02, 0.96, 0.56, 0.56), (0.4, 0.03, -0.02, 1.06, 0.5, 0.5), (0.7, 0.0, 0.0, 1.0, 0.56, 0.56), (0.9, -0.05, 0.05, 0.9, 0.7, 0.7), (1, 0.0, 0.0, 0.8, 0.8, 0.8)],
    "seal": [(0, -0.06, 0.02, 0.82, 0.76, 0.86), (0.25, 0.04, 0.0, 1.03, 0.7, 0.9), (0.55, 0.0, 0.0, 1.0, 0.74, 0.92), (0.8, 0.0, 0.0, 0.92, 0.8, 0.9), (1, -0.08, 0.04, 0.7, 0.84, 0.9)],
    "shell": [(0, 0.0, 0.0, 0.5, 1.0, 0.9), (0.16, 0.0, 0.0, 0.86, 1.0, 0.94), (0.45, 0.0, 0.0, 1.06, 1.0, 0.94), (0.78, 0.0, 0.0, 0.86, 1.0, 0.94), (1, 0.0, 0.0, 0.4, 1.0, 0.9)],
    "plated": [(0, -0.1, 0.06, 0.84, 0.84, 0.9), (0.2, 0.0, 0.0, 1.0, 0.82, 0.92), (0.55, 0.05, 0.0, 1.02, 0.82, 0.92), (0.85, -0.02, 0.0, 0.94, 0.84, 0.92), (1, -0.16, 0.08, 0.76, 0.88, 0.9)],
}

# ------------------------------------------------------------------ the other parts: an axis, and rings from its low end
DOG_HEAD = ("z", [(0, 0.92, 0.9, 0, -0.02), (0.4, 1.06, 1.02), (1, 0.88, 0.9)])
MUZZLE = ("z", [(0, 0.74, 0.78, 0, -0.03), (1, 1.12, 1.04)])
HEADS = {
    "dog": DOG_HEAD, "cat": ("z", [(0, 0.9, 0.92), (0.45, 1.06, 1.02), (1, 0.84, 0.86)]),
    "deer": ("z", [(0, 0.8, 0.84, 0, -0.06), (0.5, 1.02, 1.0), (1, 0.84, 0.86, 0, 0.02)]), "horse": ("z", [(0, 0.88, 0.84, 0, -0.04), (0.55, 1.04, 1.02), (1, 0.82, 0.84)]),
    "cow": ("z", [(0, 0.86, 0.88, 0, -0.04), (0.55, 1.02, 1.0), (1, 0.84, 0.88)]), "pig": ("z", [(0, 0.8, 0.84, 0, -0.06), (0.6, 1.0, 1.0), (1, 0.94, 0.94)]),
    "bear": ("z", [(0, 0.9, 0.88, 0, -0.03), (0.45, 1.06, 1.02), (1, 0.92, 0.94)]), "fleece": ("z", [(0, 0.84, 0.86, 0, -0.05), (0.6, 1.02, 1.0), (1, 0.88, 0.9)]),
    "small": ("z", [(0, 0.78, 0.78, 0, -0.08), (0.6, 1.04, 1.0), (1, 0.9, 0.9)]), "bird": ("z", [(0, 0.8, 0.82, 0, -0.04), (0.5, 1.04, 1.03), (1, 0.82, 0.82)]),
    "low": ("z", [(0, 0.66, 0.8), (0.6, 1.06, 1.0), (1, 0.86, 0.94)]), "plated": ("z", [(0, 0.8, 0.84, 0, -0.04), (0.5, 1.04, 1.0), (1, 0.92, 0.94)]),
}
MUZZLES = {"deer": ("z", [(0, 0.84, 0.82, 0, -0.03), (1, 1.18, 1.08)]), "horse": ("z", [(0, 0.86, 0.84, 0, -0.03), (0.3, 0.94, 0.94), (1, 1.1, 1.06)]),
           "cow": ("z", [(0, 0.9, 0.88, 0, -0.03), (1, 1.04, 1.04)]), "pig": ("z", [(0, 1.04, 1.02), (0.5, 0.96, 0.96), (1, 1.16, 1.12)]),
           # Out of it hangs a nose: it goes down from the brow into that.
           "hangs": ("z", [(0, 0.84, 0.62, 0, -0.19), (1, 1.1, 1.06)]),
           "bear": ("z", [(0, 0.8, 0.8, 0, -0.04), (1, 1.18, 1.08)]), "small": ("z", [(0, 0.64, 0.7, 0, -0.06), (1, 1.15, 1.08)])}
NECKS = {"dog": ("y", [(0, 0.8, 0.9), (0.4, 1.02, 1.02), (1, 0.82, 0.92)]), "cat": ("y", [(0, 0.82, 0.92), (0.4, 1.02, 1.0), (1, 0.82, 0.9)]),
         "deer": ("y", [(0, 1.3, 1.1), (0.4, 1.06, 1.04), (1, 0.86, 0.8)]), "horse": ("y", [(0, 1.24, 1.08), (0.45, 1.0, 1.02), (1, 0.84, 0.76)]),
         "cow": ("y", [(0, 0.76, 0.92), (0.5, 1.06, 1.06), (1, 0.92, 1.0)]), "fleece": ("y", [(0, 0.8, 0.94), (0.45, 1.04, 1.04), (1, 0.84, 0.92)]),
         "bear": ("y", [(0, 0.8, 0.94), (0.5, 1.06, 1.06), (1, 0.88, 0.96)]), "bird": ("y", [(0, 1.2, 1.2), (0.5, 1.0, 1.0), (1, 0.84, 0.84)])}
POINT, LEAF, ROUND = [(0, 0.95, 1.0), (0.3, 1.1, 1.0), (1, 0.16, 0.5)], [(0, 0.66, 1.0), (0.45, 1.12, 1.0), (1, 0.28, 0.6)], [(0, 0.86, 1.0), (0.5, 1.08, 1.0), (1, 0.7, 0.75)]
EARS = {"point": POINT, "leaf": LEAF, "round": ROUND}
# What the modeller says by its shape and not by its name: a hump that stands by itself, one that goes down into the back, the crown of a skull, a line of bristles, a mane all round a neck.
SHAPES = {"round": (("y", [(0, 1.12, 1.16), (0.45, 1.0, 1.0), (0.78, 0.78, 0.72), (1, 0.42, 0.34)]),),
          "withers": (("z", [(0, 0.8, 0.8, 0, -0.1), (0.16, 0.94, 0.98, 0, -0.01), (0.4, 0.94, 0.96, 0, -0.02), (0.7, 0.8, 0.66, 0, -0.17), (1, 0.6, 0.3, 0, -0.35)]),),
          "crown": (("y", [(0, 1.0, 1.0), (0.5, 0.97, 0.95), (0.8, 0.8, 0.76), (1, 0.52, 0.5)]), ("z", [(0, 0.88, 1.0), (0.55, 1.08, 1.0), (1, 1.0, 1.0)])),
          "ridge": (("z", [(0, 1.0, 0.5, 0, -0.25), (0.25, 1.0, 1.0), (0.7, 1.0, 0.9, 0, -0.05), (1, 1.0, 0.4, 0, -0.3)]),),
          "ruff": (("y", [(0, 0.5, 0.7), (0.3, 0.96, 1.0), (0.72, 1.0, 1.0), (1, 0.62, 0.74)]), ("z", [(0, 0.86, 0.9), (0.4, 1.04, 1.0), (1, 0.74, 0.7, 0, -0.1)]))}
TIP, THIN, LIMB, BRANCH = [(0, 1.15, 1.15), (0.55, 0.85, 0.85), (1, 0.22, 0.22)], [(0, 1.1, 1.1), (1, 0.6, 0.6)], [(0, 1.1, 1.1), (1, 0.82, 0.82)], [(0, 1.25, 1.25), (0.5, 1.0, 1.0), (1, 0.45, 0.45)]
BARREL = [(0, 0.78, 0.8), (0.3, 1.02, 1.02), (0.65, 1.04, 1.02), (1, 0.74, 0.78)]
BRUSH, BRUSH_END, WHOLE_BRUSH = [(0, 0.62, 0.68), (0.55, 1.1, 1.1), (1, 1.02, 1.02)], [(0, 1.02, 1.02), (0.4, 1.06, 1.06), (1, 0.34, 0.4)], [(0, 0.7, 0.74), (0.5, 1.14, 1.12), (1, 0.4, 0.45)]
HANG = [(0, 0.5, 0.6), (0.4, 1.1, 1.05), (1, 1.0, 1.0)]     # a tuft, whose low end is its tip
DROP = [(0, 0.36, 0.45), (0.5, 1.02, 1.0), (1, 0.9, 0.95)]


def grown(box):
    """Its longest side."""
    return max("xyz", key=lambda a: {"x": box.w, "y": box.h, "z": box.d}[a])


def away(box, rings, axis=None):
    """Rings from the root of what grows out of an animal, whichever way the box lies: on the left side its root is at the other end."""
    axis = axis or grown(box)
    flips = axis == "x" and box.b[0] + box.b[1] < 0
    return axis, [(1 - r[0], *r[1:]) for r in reversed(rings)] if flips else rings


def upside(rings):
    return [(1 - r[0], *r[1:]) for r in reversed(rings)]


def family_of(beast):
    """How it is carved: as its name says, or as the modeller said of it (`modeller.py`)."""
    return getattr(beast, "family", None) or FAMILY[beast.name]


def built(beast):
    """The shapes of its parts: those of its family, but for what the modeller said otherwise."""
    said = getattr(beast, "shaped", {})
    return {**BUILDS[family_of(beast)], **({"ear": EARS[said["ear"]]} if said.get("ear") else {})}


def part(box, family, beast):
    """The rings of a part, by its name: (axis, rings), or `None` for what stays a box."""
    name, build = box.name, built(beast)
    starts = lambda *names: name.startswith(names)
    if family == "bug" and starts("cap", "crown"):
        return "y", [(0, 1.1, 1.0), (1, 0.7, 0.7)] if starts("crown") else [(0, 1.04, 1.04), (0.6, 0.98, 0.98), (1, 0.8, 0.8)]
    if family == "shorn" and starts("haunch", "shoulders"):
        return None
    if name in ("face", "skull") and box.bone in ("head", "body"):
        return HEADS[build["head"]]
    if starts("disc", "nose", "hook", "lid", "shut", "gnaw", "teeth", "tie_", "roll", "pouch"):
        return None
    if starts("muzzle", "snout"):
        return MUZZLES.get(build["muzzle"], MUZZLE)
    if starts("ear_tuft"):
        return away(box, [(0, 0.55, 0.8), (0.4, 0.5, 0.7), (1, 0.16, 0.3)], "y")     # as thin as the ear's own point
    if starts("tuft_") and box.bone.startswith(("flap", "head")):
        return away(box, TIP, "y")
    if starts("ear_"):
        return away(box, build["ear"], "x" if box.w > box.h else "y")
    if starts("neck_low"):
        return "y", [(0, 1.3, 1.3), (0.5, 1.0, 1.0), (1, 0.8, 0.9)]
    if starts("neck_high"):
        return "y", [(0, 1.1, 1.1), (1, 0.9, 0.9)]
    if starts("throat", "nape", "neck", "ruff", "collar", "scruff") and box.bone.startswith(("neck", "head")):
        return NECKS.get(build["neck"], NECKS["dog"]) if box.h >= 4 and build["neck"] else ("y", [(0, 0.9, 0.95), (0.5, 1.05, 1.04), (1, 0.86, 0.9)])
    # What the head carries.
    if starts("tine", "branch", "crown0", "crown1", "tusk_", "fang", "horn_tip", "shred", "bud", "nape0", "nape1", "nape2", "nape3", "switch", "thorn", "quill", "spine", "flank0", "flank1", "flank2") or name.startswith("crown_") and box.h > box.w:
        return (grown(box), TIP) if not starts("spinner") else None
    if starts("crown_") and box.w >= 5:     # the palm of a moose
        axis, rings = away(box, [(0, 1.0, 0.42), (0.35, 1.0, 0.92), (0.75, 1.0, 1.06), (1, 0.8, 0.9)], "x")
        return axis, rings
    if starts("proboscis0"):     # its root, which comes out of the face
        return "y", [(0, 0.9, 0.9), (0.66, 1.06, 1.06), (1, 0.84, 0.5, 0, 0.22)]
    if starts("proboscis"):
        return "y", [(0, 0.86, 0.86), (1, 1.06, 1.06)]
    if starts("horn", "tusk0", "tusk1", "tusk2", "tusk3", "tusk4"):
        last = max((int(b.name[4]) for b in beast.boxes if b.name[:4] == name[:4] and b.name[4:5].isdigit()), default=None)
        return (grown(box), TIP) if name[4:5].isdigit() and int(name[4]) == last else away(box, LIMB)
    if starts("beam"):
        alone = not any(b.name.startswith(("beam1", "crown")) for b in beast.boxes)
        return away(box, TIP if alone or name.startswith("beam4") else LIMB if name[4:5].isdigit() else BRANCH)
    if starts("beard", "bell", "dewlap", "wattle", "bib", "feeler_0", "feeler_1"):
        return "y", DROP
    if starts("cheek"):
        return "y", [(0, 0.3, 0.5), (0.5, 1.0, 1.0), (1, 0.9, 1.0)]
    if starts("beak") and any(b.name.startswith("hook") for b in beast.boxes):
        return "z", [(0, 0.95, 0.95), (1, 1.15, 1.05)]
    if starts("beak"):
        return "z", [(0, 0.3 if box.d >= 2 else 0.5, 0.4 if box.d >= 2 else 0.6, 0, -0.06), (1, 1.15, 1.05)]
    if starts("comb"):
        return "z", [(0, 1.0, 0.6, 0, -0.2), (0.5, 1.0, 1.0), (1, 1.0, 0.5, 0, -0.2)]
    if starts("crest") and box.d >= 4 and box.bone == "head" or starts("forelock"):
        return grown(box), upside(TIP) if box.h > box.d else TIP
    if starts("hump", "hips", "back", "bristles", "crest", "dome", "crown", "cap", "curls", "spine", "brow", "hackle", "tuft") and box.bone in ("body", "pelvis", "head", "neck") and box.d >= 3:
        # What lies on a back comes out of it, and goes in again.
        return "z", [(0, 0.66, 0.4, 0, -0.3), (0.3, 0.94, 1.0), (0.7, 0.94, 1.0), (1, 0.66, 0.4, 0, -0.3)]
    if starts("mane"):
        return "y", [(0, 0.8, 0.8), (0.4, 1.0, 1.06), (1, 0.8, 0.8)]
    if starts("udder"):
        return "y", [(0, 0.7, 0.7), (1, 1.1, 1.1)]
    # Tails.
    if starts("brush_end", "tail_end", "tip", "whip_end", "curl") and box.d > box.h:
        return "z", BRUSH_END if box.w > 1 else THIN
    if starts("brush", "bob", "puff", "stem", "tail_root", "root_", "whip") and box.bone.startswith("tail"):
        follows = any(b.bone in ("tail_end", "tail_high") and b is not box for b in beast.boxes)
        if box.h > box.d:
            return "y", HANG if starts("puff", "brush") else upside(THIN)
        return "z", (THIN if box.w <= 1 else BRUSH if follows else WHOLE_BRUSH)
    if starts("club"):
        return "z", [(0, 0.7, 0.8), (0.55, 1.12, 1.1), (1, 0.6, 0.7)]
    if starts("paddle"):
        return "z", [(0, 0.5, 1.0), (0.45, 1.05, 1.0), (1, 0.6, 1.0)]
    if starts("rope"):
        return "y", [(0, 0.8, 0.8), (1, 1.2, 1.2)]
    if starts("scut", "stub", "dock", "tassel", "tuft", "whip"):
        return ("y", HANG if starts("tuft", "tassel") else DROP) if box.h >= box.d else ("z", [(0, 1.1, 1.0), (1, 0.6, 0.6)])
    # Birds.
    if starts("plume", "sickle_end", "stiff"):
        return ("y", [(0, 0.8, 1.0), (0.6, 1.1, 1.0), (1, 0.6, 0.7)]) if box.h > box.d else ("z", [(0, 1.0, 1.0), (1, 0.7, 0.8)])
    if starts("sickle"):
        return "z", [(0, 0.8, 0.8), (0.6, 1.0, 1.0), (1, 0.8, 0.8)]
    if starts("fan") and box.bone == "tail":
        # Of a fish it stands; of a bird it lies.
        return ("z", [(0, 1.0, 0.42), (0.35, 1.0, 0.72), (1, 1.0, 1.1)]) if box.h > box.w else ("y", [(0, 1.12, 1.0), (1, 0.7, 1.0)]) if box.h > box.d else ("z", [(0, 0.72, 1.0), (1, 1.15, 1.0)])
    if starts("armplate"):
        return "z", [(0, 1.0, 0.8), (0.3, 1.0, 1.0), (1, 1.0, 1.0)]
    if starts("handplate"):
        return "z", [(0, 1.0, 1.0), (0.6, 1.0, 0.94), (1, 0.8, 0.66)]
    if starts("feathers"):
        return "z", [(0, 1.0, 0.7), (0.35, 1.0, 1.04), (1, 1.0, 0.56, 0, 0.1)]
    if starts("feather"):
        return "z", [(0, 1.0, 1.0), (1, 0.7, 0.5)]
    if starts("keel") and box.bone == "rear" or starts("crest") and box.w < 1:
        foot = 0.25 if starts("keel") else -0.25    # a fin stands on its foot
        return "z", [(0, 1.0, 0.5, 0, foot), (0.4, 1.0, 1.0), (1, 1.0, 0.5, 0, foot)]
    if starts("toes", "web", "fingers"):
        return "z", [(0, 1.16, 0.7, 0, -0.14), (1, 0.66, 1.0)]
    if starts("paddle_", "blade", "fin_", "hind_fin", "flipper", "arm_") or starts("arm") and box.w > 3:
        axis, rings = away(box, [(0, 1.0, 1.0), (0.4, 1.0, 1.06), (1, 0.7, 0.6)], grown(box))
        return axis, rings
    if starts("claw0", "claw1", "claw2"):
        return "z", [(0, 0.4, 0.4, 0, -0.28), (1, 1.05, 1.0)]
    if starts("ham_"):
        return "z", [(0, 0.8, 0.8), (0.55, 1.1, 1.1), (1, 0.7, 0.8)]
    # Those with a shell, those with eight legs, those that float.
    if starts("claw", "nipper", "thumb", "jaw"):
        return "z", [(0, 0.66, 0.66), (0.6, 1.02, 1.02), (1, 0.9, 0.9)]
    if starts("thigh", "shin", "tip", "point", "feeler", "forearm", "stalk_"):
        return away(box, [(0, 1.15, 1.15), (0.5, 1.0, 1.0), (1, 0.62, 0.62)]) if not starts("point", "tip", "shin") else (grown(box), to_the_ground(box))
    if starts("ruffle", "frill", "thread"):
        return "y", [(0, 0.6, 0.6), (1, 1.1, 1.1)] if starts("ruffle", "thread") and "_end" not in name else [(0, 0.25, 0.25), (1, 0.66, 0.66)]
    if starts("belly", "bulge", "round", "abdomen", "trunk", "chest", "rump", "haunch", "shield", "brow", "waist", "barrel") and min(box.w, box.h, box.d) >= 2:
        return "z", BARREL
    if starts("plate") and box.w > 6:
        return "y", [(0, 1.0, 1.0), (0.6, 0.96, 1.0), (1, 0.78, 0.9)]
    return None


def to_the_ground(box):
    """What ends on the ground or in the air: thin at the end that is farther from the animal."""
    return [(0, 0.45, 0.45), (0.5, 0.9, 0.9), (1, 1.1, 1.1)] if grown(box) == "y" else [(0, 1.1, 1.1), (0.5, 0.9, 0.9), (1, 0.45, 0.45)]


# ------------------------------------------------------------------ legs: shares of the thigh, of the shank, then how wide and how deep, and how far back
# ("thigh", 1) is its top, ("shank", 1) its middle joint, ("shank", 0) its ankle; the sole is never changed, for the clips put it on the ground.
def legs_of(wide, deep, joint, shank, foot, hock=0.0):
    """(front, hind), each: [(part, share, wide, deep, back)]. What a thigh has more than its box it has before it: the other side is the one it lies on."""
    ahead = lambda long: 0.5 - long / 2
    shoulder, arm, thigh, ham = deep, 0.5 * (deep + joint), deep * 1.25, 0.62 * deep + 0.4 * joint
    front = [("thigh", 1.0, wide, shoulder, ahead(shoulder)), ("thigh", 0.55, 0.5 * (wide + joint), arm, ahead(arm)), ("thigh", 0.12, joint * 0.96, joint * 0.98, 0.0), ("joint", 0, joint, joint * 1.06, 0.0),
             ("shank", 0.84, shank * 1.05, shank * 1.05, 0.0), ("shank", 0.3, shank, shank * 1.02, 0.03), ("ankle", 0, foot, foot, 0.0)]
    hind = [("thigh", 1.0, wide * 1.06, thigh, ahead(thigh)), ("thigh", 0.5, 0.5 * (wide + joint) * 1.05, ham, ahead(ham)), ("thigh", 0.14, joint, joint * 1.08, 0.1 * hock),
            ("joint", 0, joint * 0.98, joint * 1.02, 0.3 * hock), ("shank", 0.84, shank * 1.02, shank * 1.05, 0.28 * hock), ("shank", 0.3, shank, shank * 1.02, 0.13 * hock), ("ankle", 0, foot, foot, 0.0)]
    return front, hind


LEGS = {"hoof": legs_of(1.15, 1.45, 0.92, 0.74, 0.92, 1.0), "stout": legs_of(1.14, 1.3, 0.94, 0.86, 0.96, 0.8), "paw": legs_of(1.1, 1.35, 0.9, 0.82, 0.94, 1.0), "pillar": legs_of(1.06, 1.2, 0.95, 0.92, 0.98, 0.3),
        "short": legs_of(1.08, 1.16, 0.97, 0.93, 0.98), "column": legs_of(1.04, 1.16, 0.95, 0.93, 1.02), "stalk": legs_of(1.5, 1.7, 0.92, 0.7, 0.8)}
# A short one is one piece above its knee, and one below: a cut between would go into the ground as it folds.
LEGS["short"] = tuple([ring for ring in rings if ring[:2] == ("thigh", 1.0) or ring[0] in ("joint", "ankle")] for rings in LEGS["short"])

# One that carries a great weight goes straight down, and nothing stands out at its knee.
LEGS["column"] = tuple([ring for ring in rings if ring[0] != "thigh" or ring[1] >= 0.5] for rings in LEGS["column"])


def _build(trunk, head=None, muzzle=None, neck=None, ear=LEAF, legs="paw", haunch=(False, True)):
    return dict(trunk=trunk, head=head or trunk, muzzle=muzzle or head or trunk, neck=neck or head or trunk, ear=ear, legs=legs, haunch=haunch)


BUILDS = {
    "dog": _build("dog", ear=POINT), "cat": _build("cat", ear=POINT), "deer": _build("deer", legs="hoof"), "horse": _build("horse", ear=LEAF, legs="hoof"), "cow": _build("cow", legs="stout"),
    "goat": _build("deer", legs="hoof"), "pig": _build("pig", neck="dog", ear=LEAF, legs="stout", haunch=(False, False)), "boar": _build("boar", "pig", "pig", "dog", LEAF, "stout"),
    "bear": _build("bear", ear=ROUND, legs="pillar"), "fleece": _build("fleece", muzzle="deer", legs="stout", haunch=(False, False)), "shorn": _build("pig", "fleece", "deer", "deer", LEAF, "stout", (False, False)),
    # None of ours is one yet: for what the modeller makes.
    "elephant": _build("bear", "pig", "hangs", "bear", LEAF, "column", (False, False)),
    "small": _build("small", neck="dog", ear=ROUND, legs="short", haunch=(False, False)), "hare": _build("small", neck="dog", ear=LEAF, legs="short", haunch=(False, False)),
    "fowl": _build(None, "bird", "small", "bird", POINT, "stalk", (False, False)), "fish": _build("fish", "small", "small", "dog", LEAF, "short", (False, False)),
    "seal": _build("seal", "small", "small", "dog", LEAF, "short", (False, False)), "low": _build("low", "low", "small", "dog", LEAF, "short", (False, False)),
    "shell": _build("shell", "low", "small", "dog", LEAF, "short", (False, False)), "plated": _build("plated", "plated", "pig", "dog", ROUND, "pillar", (False, False)),
    "bug": _build(None, "low", "small", "dog", LEAF, "short", (False, False)),
}
FAMILY = {name: family for family, names in {
    "dog": "wolf wolf_pup fox fox_cub arctic_fox arctic_fox_cub bramblehound", "cat": "lynx lynx_kitten", "deer": "roebuck roe roe_fawn doe stag fawn moose moose_cow moose_calf reindeer reindeer_calf elder",
    "horse": "horse foal donkey donkey_foal pack_donkey", "cow": "cow bull calf", "goat": "goat kid ibex ibex_doe ibex_kid", "pig": "pig piglet", "boar": "boar boarlet",
    "bear": "bear bear_cub polar_bear polar_cub", "fleece": "sheep ram lamb", "shorn": "sheep_shorn ram_shorn", "small": "raccoon raccoon_kit badger badger_cub marmot marmot_pup hedgehog rat mouse beaver otter squirrel",
    "hare": "rabbit kit", "fowl": "hen rooster chick songbird owl snowy_owl woodpecker crow heron gull eagle duck bat", "fish": "salmon trout sardine cave_fish", "seal": "seal", "low": "salamander frog",
    "shell": "sea_turtle", "plated": "thornback stonehide", "bug": "crab bee spider jellyfish"}.items() for name in names.split()}

# The boxes a trunk is made of, one behind the other; what else is on those bones goes with them.
MAIN = ("chest", "trunk", "loins", "flank", "rump", "fleece", "barrel", "shoulders", "haunch")
MAINS = {"fish": ("nose", "face", "trunk", "hips", "stalk"), "seal": ("trunk", "hips", "stalk"), "shell": ("rim",), "shorn": ("barrel",)}
SHORT = 2.1     # how many times as long as wide a leg is, at the least, to have a hock
LEANS = 8       # degrees a box of a trunk may lean and still be of its line
CARRIED = ("body", "pelvis", "rear")


def carved(beast):
    """The animal with the shape of a body. Every box keeps its name, its place, its bone, its painter and its texels."""
    family = family_of(beast)
    build = built(beast)
    mains = [b for b in beast.boxes if b.bone in CARRIED and b.name in MAINS.get(family, MAIN)]
    line = None
    if build["trunk"] and mains and (len(mains) > 1 or mains[0].tilt == (0, 0, 0)) and all(max(map(abs, b.tilt)) <= LEANS for b in mains) and (family != "fish" or len(mains) > 2):
        line = Line(mains, TRUNKS[build["trunk"]], rests=hasattr(beast, "family"))
    beast.line = line
    lids = {id(lid) for lid, *_ in beast.lids}
    for box in beast.boxes:
        if id(box) in lids:
            continue
        on_line = line is not None and box.bone in CARRIED
        said = SHAPES.get(getattr(beast, "shaped", {}).get(box.name))
        own = None if said or on_line and box in mains else part(box, family, beast)
        if own and line and box.name.startswith(("neck", "throat")):
            # A neck goes into the chest, it does not come out at its sides.
            widest = max(0.84 * line.half((box.b[2] + box.b[3]) / 2, line.front + 0.1 * (line.rear - line.front)) / ((box.b[1] - box.b[0]) / 2), 0.7)
            own = own[0], [(r[0], min(r[1], widest), *r[2:]) for r in own[1]]
        local = [Rings(box, *one) for one in said] if said else [Rings(box, *own)] if own else []
        if on_line:
            z0, z1 = box.b[4] - box.grow, box.b[5] + box.grow
            at = [(z - z0) / (z1 - z0) for z in line.cuts if z0 + 1e-6 < z < z1 - 1e-6]
            if box not in mains and (max(box.tilt, key=abs) != 0 or z1 - z0 < 3):
                at = []     # what stands on a back leans as it did, and goes up and down with it
            if box.name in getattr(beast, "mounds", {}):
                box.carve = Carve(local, _mounts(line, beast.mounds[box.name]), at)
                continue
            box.carve = Carve(local, _rides(line, box) if box not in mains and not at and box.d < 3 else line.onto(box if box in mains else None), at, level=box in mains)
        elif local:
            box.carve = Carve(local, _bowed(beast, box) or _sunk(box))
    for lid, box, *_ in beast.lids:
        if getattr(box, "carve", None):
            lid.carve = box.carve.still()
    for name, _, _, back in beast.legs:
        for limb in beast.limbs:
            if limb[0].name.startswith(f"{name}_limb_"):
                box = limb[0]
                # A leg nearly as wide as it is long has no room for a hock, nor for a haunch.
                short = box.h < SHORT * box.w
                box.rings = LEGS["short" if short else build["legs"]][1 if back else 0]
                box.line, box.haunch = line, line if build["haunch"][int(back)] and not short else None
    return beast


def _sunk(box):
    """What hangs from a part, or stands on it, follows it where it was made narrower: a little inwards, so that it still holds."""
    inwards = next((by for name, by in SINKS.items() if box.name.startswith(name)), None)
    if not inwards:
        return None
    by = np.array(inwards, float) * (-1 if box.b[0] + box.b[1] < 0 else 1, 1, 1)
    return lambda p: np.asarray(p, float) + by


SINKS = {"comb": (0, -0.4, 0), "bell": (0, 0.35, 0), "paddle_r": (-0.3, 0, 0), "paddle_l": (-0.3, 0, 0)}


def _bowed(beast, box):
    """Antlers go out in a bow and come in again at their tips: every part of them by the same rule, so that each tine stays on its beam."""
    named = ("beam", "tine", "branch", "crown")
    if beast.name not in BOWED or not box.name.startswith(named):
        return None
    of = [b for b in beast.boxes if b.name.startswith(named)]
    foot, tall = min(b.b[2] for b in of if b.name.startswith("beam")), max(b.b[3] for b in of) - min(b.b[2] for b in of if b.name.startswith("beam"))
    out, back = BOWED[beast.name]
    side = 1 if box.name.endswith("_r") else -1

    def moved(p):
        t = min(max((p[1] - foot) / tall, 0.0), 1.1)
        bow = np.sin(np.pi * 0.85 * t) ** 1.2 if t else 0.0
        return np.array((p[0] + side * out * bow, p[1], p[2] + back * bow))
    return moved


# How far the antlers of a kind bow: outwards, and back.
BOWED = {"stag": (1.7, 1.3), "roebuck": (0.5, 0.3), "elder": (1.6, 1.2)}


def _rides(line, box):
    """A small thing on a back keeps its shape, and goes where its foot goes."""
    foot = np.array(box.about if box.about is not None else ((box.b[0] + box.b[1]) / 2, box.b[2], (box.b[4] + box.b[5]) / 2), float)
    gone = line.onto()(foot) - foot
    return lambda p: np.asarray(p, float) + gone


def _mounts(line, ground):
    """What rises out of a back as broad as it is follows its line, each place as high over it as it was over `ground`."""
    return lambda p: np.array((p[0], line.section(p[2])[1] + p[1] - ground, p[2]))


# ------------------------------------------------------------------ the small ones of `insects.py`
# A round body; one that ends in a point; a head; and a half of a dome, whose seam stays where it is.
ROUNDED, TAPERED, BLUNT = [(0, 0.7, 0.8), (0.45, 1.05, 1.05), (1, 0.8, 0.85)], [(0, 0.8, 0.85), (0.35, 1.1, 1.06), (1, 0.4, 0.5)], [(0, 0.7, 0.76), (0.6, 1.05, 1.0), (1, 0.86, 0.9)]
HALF_DOME = [(0, 0.62, 0.86, -0.19, -0.07), (0.3, 1.0, 1.0), (0.7, 1.0, 1.0), (1, 0.56, 0.84, -0.22, -0.08)]
SMALL = {"thorax": ROUNDED, "abdomen": TAPERED, "skull": BLUNT, "chest": ROUNDED, "belly": TAPERED, "light": TAPERED, "low_": HALF_DOME, "ends_": HALF_DOME, "mid_": HALF_DOME, "top_": HALF_DOME,
         "cover_": [(0, 0.8, 0.84, -0.1, -0.08), (0.3, 1.0, 1.0), (1, 0.62, 0.8, -0.19, -0.1)], "sheet": [(0, 0.5, 1.0, -0.25, 0), (0.3, 0.9, 1.0, -0.05, 0), (0.7, 0.9, 1.0, -0.05, 0), (1, 0.45, 1.0, -0.275, 0)], "shield": BLUNT, "shoulders": BLUNT, "worm": BLUNT, "lamp": [(0, 1.0, 1.0), (1, 0.5, 0.56)]}


def carved_insect(insect):
    for one in insect.parts:
        rings = next((rings for name, rings in SMALL.items() if one.name.startswith(name)), None)
        if rings:
            if one.b[0] + one.b[1] < -0.01:
                rings = [(r[0], r[1], r[2], -r[3], r[4]) if len(r) > 3 else r for r in rings]
            one.carve = Carve([Rings(one, "z", rings)])
    return insect
