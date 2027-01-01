"""The leaves of the eight trees, each with a leaf of its own, and moss. Grey, for the block's tint colours them (the cherry has its own colours);
their tones are close: on a tree a stronger contrast glitters. To be looked at on a tree (`trees.py`), a flat face says little of it."""
import numpy as np
from PIL import Image

import foliage
import relief as R
from foliage import leaf
from palette import rgba
from picture import Picture
from rules import Excuse

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"
GREY = {1: "#636363", 2: "#7f7f7f", 3: "#9a9a9a", 4: "#b3b3b3", 5: "#cacaca"}
PINK = {1: "#b8457a", 2: "#d96c9f", 3: "#ea93b9", 4: "#f5b8d1", 5: "#fde0eb", "a": "#3d5a1e", "b": "#54792a", "c": "#75a03a", "d": "#9cc455"}


def _picture_of(at, tones):
    out = Image.new("RGBA", (foliage.SIDE, foliage.SIDE), (0, 0, 0, 0))
    for place, tone in at.items():
        out.putpixel(place, rgba(tones[tone]))
    return out


# The leaf of each, how many behind and how many before, and the seed: picked among ninety by how little of it is counted on a crown.
CROWNS = {
    "oak": (lambda rng, x, y, way: leaf(x, y, way, rng.uniform(9.5, 11.5), 3.5, 1, rng.uniform(-0.6, 0.6)), (3, 4), (3, 4), 67),
    "dark_oak": (lambda rng, x, y, way: leaf(x, y, way, rng.uniform(10.5, 12.5), 4.5, 0.8, rng.uniform(-0.5, 0.5)), (2, 4), (3, 4), 61),
    "birch": (lambda rng, x, y, way: leaf(x, y, way, rng.uniform(6, 7.5), 2.7, 0, rng.uniform(-0.4, 0.4), 0.7), (3, 4), (5, 5), 36),
    "acacia": (lambda rng, x, y, way: leaf(x, y, way, rng.uniform(5.5, 7), 2.2, blunt=1, rib=False), (4, 4), (5, 5), 38),
    "jungle": (lambda rng, x, y, way: leaf(x, y, way, rng.uniform(13, 16), 3.5, 0, rng.choice((-1, 1)) * rng.uniform(0.6, 1.2), 0.75), (3, 3), (3, 3), 22),
    "mangrove": (lambda rng, x, y, way: leaf(x, y, way, rng.uniform(7.5, 9), 2.7, blunt=1.15), (4, 4), (4, 5), 26),
    "spruce": (lambda rng, x, y, way: foliage.spray(x, y, way, rng.uniform(13, 17), 5), (3, 3), (3, 4), 77),
}


NEEDLES = (Excuse("isolated_pixels", "needles are one pixel wide and each is told from the next", most=0.15),)


def _leaves(tree):
    form, far, near, seed = CROWNS[tree]
    return _picture_of(foliage.crown(seed, form, form, far, near), GREY)


def _cherry(seed=7):
    return _picture_of(foliage.blossom(seed, lambda rng, x, y, way: leaf(x, y, way, rng.uniform(4.5, 6), 2.5, rib=False),
                                       lambda rng, x, y, way: foliage.bloom(x, y, way, rng.uniform(4.9, 5.4)), (5, 5), (2, 4)), PINK)


def _moss(seed=10):
    """Small cushions, each a hump of short fronds."""
    hump, which, joint = R.lumps(R.seeds(seed, 7, 8, 0.45), bend=[R.rough(seed + k, 1.6) for k in (1, 2)])
    grain = np.random.default_rng(seed).standard_normal((foliage.SIDE, foliage.SIDE))
    own = np.random.default_rng(seed + 1).choice((-0.2, 0, 0.2), 56)[which]
    light = R.lit(R.soft(0.8 * np.minimum(joint, 1.6) + 2.2 * hump, 0.5), own, 0.8, 1, 1)
    return R.toned(light / light.std() + 0.8 * (grain + 0.5 * np.roll(grain, 1, 1) + 0.4 * np.roll(grain, 1, 0)),
                   ("#40531f", "#4c6225", "#59712c", "#688335", "#76923c", "#839f45"), (9, 24, 33, 24, 8, 2)).image()


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {f"{tree}_leaves": Picture(f"{BLOCKS}{tree}_leaves.png", lambda tree=tree: _leaves(tree), kind="block", beside=_at(f"{tree}_log_side", "grass_block_top"),
                                       excused=NEEDLES if tree == "spruce" else ())
            for tree in CROWNS} | {
    "cherry_leaves": Picture(f"{BLOCKS}cherry_leaves.png", _cherry, kind="block", beside=_at("cherry_log_side", "grass_block_top")),
    "moss_block": Picture(f"{BLOCKS}moss_block.png", _moss, kind="block", beside=_at("stone", "grass_block_top")),
}
