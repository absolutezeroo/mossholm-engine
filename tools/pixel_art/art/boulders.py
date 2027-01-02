"""Stone of the land and what is set in it, built in three levels (`drawing/face.py`): studies, beside the pack's own, until the owner chooses."""
import numpy as np

import materials as M
import relief as R
from drawing.face import Face, cut, faceted, over, picture, shaded, small, strokes
from picture import Picture

MANNERS = {
    # Low blocks that parted along level beds, each with a plane of its own.
    "ledges": dict(masses=dict(across=3, down=6, flat=2.4, turn=-4, corners=2.4, tilt=0.6, deep=0.55, own=0.2, soft=1.2), beds=dict(many=14, much=0.3), breaks=dict(main=3, long=(6, 11), way=-4, spread=20, branches=1, wide=0.5)),
    # A mass broken by frost: angular faces, short cracks and their children.
    "frost": dict(masses=dict(across=4, flat=1.2, turn=25, corners=1.3, tilt=1.1, deep=0.4, own=0.25, soft=0.9), breaks=dict(main=3, long=(7, 12), branches=1, wide=0.5)),
    # Worn smooth: hollows more than edges.
    "worn": dict(masses=dict(across=4, down=5, flat=1.6, turn=-10, corners=2.0, tilt=0.5, deep=0.4, own=0.12, soft=2.6), beds=dict(many=26, wide=(4, 8), high=(0.7, 1.4), much=0.5), breaks=dict(main=2, long=(5, 9), branches=0, wide=0.5)),
    # Thin slabs aslant, one over the other.
    "slabs": dict(masses=dict(across=3, down=8, flat=3.2, turn=-18, corners=2.2, tilt=0.9, deep=0.5, own=0.2, soft=1.0), breaks=dict(main=2, long=(6, 10), way=-18, spread=12, branches=1, wide=0.5)),
}


def rock(manner, seed=1, matter=M.STONE, shares=(6, 18, 34, 29, 13), step=None, marks=8, light=0.0):
    """Numbers of tones, and the tones."""
    said, face = MANNERS[manner], Face(seed)
    for what in ("masses", "beds", "breaks"):
        if what in said:
            getattr(face, what)(**said[what])
    at = face.rough().toned(shares)
    at = strokes(at, seed, marks, (2, 4), by=1, way=-4)
    at = strokes(at, seed + 1, marks // 2, (2, 3), by=-1, way=-4)
    return at, matter.calm(2, 2, step, light)


def stone(manner="ledges", seed=1, **said):
    return picture(*rock(manner, seed, **said))


def earth(seed=1, pebbles=4, roots=3, shares=(8, 22, 34, 26, 10)):
    """Clods that hold together, a few pebbles sunk in them, and a root or two."""
    face = Face(seed).masses(across=7, flat=1.15, corners=2.0, loose=0.48, tilt=0.6, deep=0.8, own=0.3, uneven=0.8, soft=1.4, sizes=(0.6, 1.5)).rough(0.14, 0.8)
    at = face.toned(shares, steep=0.9, hollow=0.9)
    dice = face._dice("pebbles")
    stones, held = np.zeros((32, 32), bool), R.seeds(seed + 5, 3, loose=0.45)
    dice.shuffle(held)
    for x, y in held[:pebbles]:
        dx, dy = R.near(x, y)
        stones |= small((np.hypot(dx / dice.uniform(1.0, 1.5), dy) < dice.uniform(1.2, 1.9)).astype(float)) > 0.5
    image = picture(shaded(at, stones), M.EARTH.calm(2, 2))
    over(image, cut(faceted(stones, seed, 9, 0.2), stones, (30, 40, 30)), M.STONE.calm(1, 1, 0.07), stones)
    if roots:
        thread = Face(seed + 2).breaks(main=roots, long=(6, 11), branches=1, way=70, spread=35, wide=0.6)
        root = (small(thread.open) > 0.45) & ~stones
        over(image, cut(small(R.rough(seed, 1.5)), root, (50, 50)), M.EARTH.calm(0, 4)[3:], root)
    return image


# The quietest of 24 to 120 of each (`variants.quietest`, `craft.counted`), then looked at.
SEEDS = {"ledges": 90, "frost": 25, "worn": 66, "slabs": 112}
TRY = {f"stone_{manner}": (lambda manner=manner: stone(manner, SEEDS[manner])) for manner in MANNERS} | {
    "earth": lambda: earth(22, 3, 2),
}
VARIES = {
    "earth": (earth, dict(pebbles=(0, 2, 4, 6), roots=(0, 2, 4))),
} | {f"stone_{manner}": (stone, dict(manner=(manner,), marks=(0, 6, 12), step=(0.026, 0.034, 0.042))) for manner in MANNERS}
PICTURES = {f"study_{name}": Picture(None, make, "block", beside=("dirt", "gravel"), varies=VARIES.get(name)) for name, make in TRY.items()}
