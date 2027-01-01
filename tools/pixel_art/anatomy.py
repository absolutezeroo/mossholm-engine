"""An animal as one surface: every texel with its place in the body, the way it looks, the region it is of, the way its
hair lies there, and how much light its shape gives it.

Nothing here knows of faces: what covers an animal is laid on this surface, so it goes on past the edge of a box and from
one box to the next. Places are in units of 16 a block; the animal looks towards -Z, and its feet are at 0."""
from dataclasses import dataclass, field

import numpy as np

# Where the hair goes, from the nose to the tail and down. It is laid flat on each face.
FLOW = {"trunk": (0, -0.45, 1), "neck": (0, -0.9, 0.7), "head": (0, 0.2, 1), "leg": (0, -1, 0.12)}
# From above, and a little from the front: an animal is lit alike on its two sides.
LIGHT = np.array((0.0, 0.94, -0.34))
# What is drawn texel by texel and never takes the colour of the tuft it is in: eyes, muzzles, what is bare or hard.
DRAWN = {"eye", "glint", "iris", "nose", "hole", "hoof", "horn", "tip", "tusk", "claw", "beak", "tooth", "fang", "antler", "fin",
         "cere", "shell", "seam", "pink", "udder", "comb", "red", "mouth", "ear", "leg", "ring", "wicker", "straw",
         "leather", "linen", "thorn", "bone", "velvet", "band", "groove", "arm", "rim", "amber", "disc", "paw"}

# What is drawn on the coat with its colour kept where the painter put it, in the tones of the coat.
KEPT = {"bar", "vein", "spot", "speck", "stripe", "line", "edge", "mask"}


def region(box, bone, limb):
    """Of what part of the body a box is."""
    if limb:
        return "leg"
    for part in ("ear", "tail", "wing"):
        if bone.startswith(part) or box.startswith(part):
            return part
    if box.startswith(("brush", "fan", "plume", "sickle", "scut", "dock", "switch", "whip")):
        return "tail"
    if box.startswith(("arm", "hand", "feather")):
        return "wing"
    return "head" if bone == "head" else "neck" if bone.startswith("neck") or box == "throat" else "trunk"


@dataclass
class Surface:
    """Lines of texels, one array each."""
    place: list = field(default_factory=list)    # where in the animal
    normal: list = field(default_factory=list)   # which way it looks
    flow: list = field(default_factory=list)     # which way its hair goes, along the face
    light: list = field(default_factory=list)    # -1 to 1, by the shape alone
    region: list = field(default_factory=list)
    box: list = field(default_factory=list)
    pixel: list = field(default_factory=list)    # where on the picture
    ramp: list = field(default_factory=list)     # the colour its painter says
    shade: list = field(default_factory=list)    # and how light, 0.55 for that colour itself
    drawn: list = field(default_factory=list)
    face: list = field(default_factory=list)
    texel: list = field(default_factory=list)

    def settle(self):
        for name in ("place", "normal", "flow"):
            setattr(self, name, np.array(getattr(self, name), np.float32))
        self.light, self.shade = np.array(self.light, np.float32), np.array(self.shade, np.float32)
        self.drawn, self.ramp = np.array(self.drawn, bool), np.array(self.ramp, object)
        self.region, self.box = np.array(self.region, object), np.array(self.box, object)
        return self


def lies(part, normal, middle, joint):
    """The way the hair lies on a face that looks along `normal`, of a box of this part of the body."""
    if part in ("ear", "tail", "wing"):
        way = np.array(middle, float) - joint
        if np.linalg.norm(way) < 0.5:
            way = np.array((0, -0.3, 1.0))
    else:
        way = np.array(FLOW[part], float)
    way = way / np.linalg.norm(way)
    flat = way - (way @ normal) * normal
    if np.linalg.norm(flat) < 0.15:
        other = np.array((0, -1.0, 0)) if abs(normal[1]) < 0.9 else np.array((0, 0, 1.0))
        flat = other - (other @ normal) * normal
    return flat / np.linalg.norm(flat)


def roundness(part, at, axes, normal):
    """The light on a box as if it were round: `at` is the place in the box, -1 to 1 along each of its `axes`. A leg is
    round around its length only: its foot is not its underside; and so is a body, whose boxes follow one another."""
    bent = np.array(normal, float)
    for k, (share, axis) in enumerate(zip(at, axes)):
        if abs(axis @ normal) > 0.9 or part in ("leg", "tail", "ear") and k == 1 or part in ("trunk", "neck") and k == 2:
            continue
        bent = bent + 0.85 * np.sign(share) * abs(share) ** 2.2 * axis
    return float(bent @ LIGHT / np.linalg.norm(bent))
