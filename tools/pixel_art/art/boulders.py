"""Stone of the land and what is set in it, built in three levels (`drawing/face.py`): studies, beside the pack's own, until the owner chooses."""
import math

import numpy as np

import materials as M
import relief as R
from drawing.face import Face, cut, faceted, merged, over, picture, seamed, shaded, small, strokes
from picture import Picture, among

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


def copper_ore(richness=0.5, seed=1, manner="ledges", ways=((1, 0), (0, 1)), ground=None):
    """Copper came up the cracks of the rock and filled them: veins that go on in the next block, thick here and pinched there, and green where water
    stood on them."""
    at, tones = rock(manner, ground or SEEDS[manner])
    metal, inside = seamed(seed, ways, 1.3 + 1.1 * richness, 1.3, gone=0.34 - 0.3 * richness)
    metal = merged(metal.astype(int), 4).astype(bool)
    light = faceted(metal, seed)
    image = picture(shaded(at, metal, 2), tones)
    over(image, merged(cut(light, metal, (14, 26, 30, 20, 10)), 2, ~metal), M.COPPER.tones[1:6], metal)
    # Not all round, or it would be an outline: in two or three places, where water stood.
    wet = small(R.rough(seed + 61, 2.4))
    green = merged((metal & (wet > np.percentile(wet[metal], 84))).astype(int), 3).astype(bool) & metal
    if not green.any():
        return image
    return over(image, cut(light, green, (35, 40, 25)), M.VERDIGRIS.tones[1:4], green)


BARK = M.Matter(("#1a1011", "#2f1d18", "#4a2f20", "#68472c", "#85603a", "#a17b4c", "#bd9865"), 0.045, (2, 9))
HEART = M.Matter(("#3a2214", "#5f3c1f", "#85592d", "#a97a40", "#c29656", "#d8b272", "#ebce95"), 0.032, (1, 8))


def bark(seed=1, many=4, parted=1, sway=1.5, shares=(15, 17, 28, 27, 13)):
    """Ridges that run up the trunk, deep furrows between, each ridge broken aslant into plates that overhang."""
    face = Face(seed).ridges(many, sway, parted=parted).rough(0.16, 0.7)
    at = face.toned(shares, steep=0.8, hollow=0.9)
    return picture(strokes(strokes(at, seed, 9, (3, 7), 90, 1, slack=6), seed + 1, 6, (2, 5), 90, -1, slack=6), BARK.calm(2, 2, 0.052))


def rings(seed=1, off=(1.2, -0.8), every=2.6, rim=3.0):
    """The end of a log: its heart is off the middle, its rings wider on one side, two or three checks run out from it, and its bark is that of its side."""
    dx, dy = R._X - 16 - off[0], R._Y - 16 - off[1]
    wave = R.rough(seed, 5.0)
    square = (np.abs(R._X - 16) ** 5 + np.abs(R._Y - 16) ** 5) ** 0.2
    round_ = np.hypot(dx, dy) * (1 + 0.05 * np.cos(np.arctan2(dy, dx) - 0.6))
    # Round at the heart, and squarer as they come near the sides of the block.
    far = round_ + (square - round_) * np.clip(square / 16, 0, 1) ** 2 + 0.55 * wave
    at = np.digitize(small(np.sin(2 * np.pi * far / every)), (-0.35, 0.45)) + 1
    at = np.where(small(far) < 1.5, 1, at)
    at[small(far) > 11.2] -= (small(R.rough(seed + 3, 2.0)) > 0.3)[small(far) > 11.2].astype(int)
    checks = Face(seed)
    dice = checks._dice("checks")
    paths = []
    for k in range(3):
        way = 2.1 * k + dice.uniform(0, 1.2)
        long = dice.uniform(6, 10.5)
        paths.append([(16 + off[0] + long * t * np.cos(way + 0.12 * t), 16 + off[1] + long * t * np.sin(way + 0.12 * t)) for t in (0.1, 0.4, 0.7, 1.0)])
    at = np.where(small(R.cracks(paths, 0.55)) > 0.42, 0, at)
    image = picture(merged(np.clip(at, 0, 3), 2), HEART.calm(2, 1))
    edge = small(np.minimum(np.minimum(R._X, 32 - R._X), np.minimum(R._Y, 32 - R._Y)) + 0.7 * R.rough(seed + 5, 1.6))
    bark_ = edge < rim
    light = R.rough(seed + 7, 1.2)
    over(image, cut(small(light) + 0.4 * edge, bark_, (30, 40, 30)), BARK.calm(2, 2)[:3], bark_)
    inner = (edge >= rim) & (edge < rim + 1)
    return over(image, np.zeros((32, 32), int), HEART.calm(3, 0)[:1], inner)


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


def mossy_brick(seed=1, moss=0.3, rows=4, shares=(10, 16, 30, 30, 14)):
    """Dressed stone in courses, its corners gone here and there; moss holds in the joints, where water stays, and hangs from them over the stone below."""
    face = Face(seed).courses(rows=rows).breaks(main=2, long=(5, 9), branches=1, way=60, spread=40, wide=0.5).rough(0.1, 0.9)
    at = face.toned(shares, steep=1.0, hollow=0.8)
    near = small(np.clip(1 - face.joint / 3.2, 0, 1))
    wet = near + 0.9 * small(R.rough(seed + 21, 2.6)) + 0.35 * small(R.rough(seed + 22, 0.9))
    green = merged((wet > np.percentile(wet, 100 * (1 - moss))).astype(int), 6).astype(bool)
    image = picture(shaded(at, green, 1), M.STONE.calm(2, 2, 0.045))
    if not green.any():
        return image
    tufts = Face(seed + 31).masses(across=8, corners=2.0, tilt=0.3, deep=0.9, own=0.3, soft=1.6)
    light = tufts.light(0.9, 0.9, 0.5) + 0.25 * small(R.soft(np.kron(green.astype(float), np.ones((R.FINE, R.FINE))), 1.0))
    return over(image, merged(cut(light, green, (16, 28, 34, 22)), 2, ~green), M.MOSS.calm(2, 1), green)


GRASS = M.Matter(("#16260f", "#264018", "#3b5f22", "#55802f", "#729c40", "#93b658", "#bcd480"), 0.05, (1, 5), laid="art/boulders.py fringe")


def fringe(seed=1, deep=(4, 9), locks=17, wide=(1.6, 2.8)):
    """Turf that hangs over the side of its block: locks of blades, the long ones behind and dark, the short ones before and light, each with a lit side. (Tones, mask)."""
    dice, at, there = Face(seed)._dice("fringe"), np.zeros((32, 32), int), np.zeros((32, 32), bool)
    there[:3], at[:3] = True, 2
    order = sorted(range(locks), key=lambda k: (k % 3, k))
    for k in order:
        x, rank = (k + dice.uniform(-0.3, 0.3)) * 32 / locks, 2 - k % 3
        long = deep[0] + (deep[1] - deep[0]) * (rank / 2) * dice.uniform(0.6, 1.0) + dice.uniform(0, 1.5)
        half, lean = dice.uniform(*wide) / 2 * 1.25, dice.uniform(-0.22, 0.22)
        for y in range(int(round(long))):
            full = half * min(1, (1.15 - y / long) * 1.6)
            middle = x + lean * y
            for px in range(math.floor(middle - full), math.ceil(middle + full) + 1):
                if abs(px + 0.5 - middle) <= full or px == int(middle):
                    side = (px + 0.5 - middle) / max(full, 0.5)
                    there[y, px % 32] = True
                    at[y, px % 32] = np.clip(3 - rank + (1 if side < -0.25 else -1 if side > 0.5 else 0) + (y < 2), 0, 4)
    return merged(np.where(there, at, 9), 2, ~there), there


def grass_side(seed=1, ground=2, **said):
    """Earth under turf: the turf throws its shade on it, deeper under the longer locks."""
    at, there = fringe(seed, **said)
    image = earth(ground)
    under = image.load()
    dark = {tone: k for k, tone in enumerate(image.getcolors() and sorted({tone for _, tone in image.getcolors()}, key=sum))}
    order = list(dark)
    for y, x in np.argwhere(~there):
        drop = 2 if there[y - 1, x] else 1 if there[max(0, y - 2), x] else 0
        if drop:
            under[int(x), int(y)] = order[max(0, dark[under[int(x), int(y)]] - 2 * drop)]
    return over(image, np.where(there, at, 0), GRASS.calm(2, 2, light=-0.075), there)


# The quietest of 24 to 120 of each (`variants.quietest`, `craft.counted`), then looked at.
SEEDS = {"ledges": 90, "frost": 25, "worn": 66, "slabs": 112}
TRY = {f"stone_{manner}": (lambda manner=manner: stone(manner, SEEDS[manner])) for manner in MANNERS} | {
    "copper_ore": lambda: copper_ore(0.5, 14, ways=((2, 1),)),
    "copper_ore_poor": lambda: copper_ore(0.35, 12, ways=((1, 1),)),
    "copper_ore_rich": lambda: copper_ore(0.5, 4, ways=((1, 0), (1, 2))),
    "log_side": lambda: bark(11, 5, 1, 2.2),
    "log_end": lambda: rings(2),
    "earth": lambda: earth(22, 3, 2),
    "grass_side": lambda: grass_side(1, 22),
    "grass_side_long": lambda: grass_side(3, 22, deep=(5, 12), locks=14),
    "mossy_brick": lambda: mossy_brick(21),
    "mossy_brick_bare": lambda: mossy_brick(14, 0.18),
    "mossy_brick_large": lambda: mossy_brick(13, 0.3, 2),
}
VARIES = {
    "copper_ore": (copper_ore, dict(richness=(0.3, 0.5, 0.8), ways=(((1, 0), (0, 1)), ((2, 1),), ((1, 1),), ((1, 0), (1, 2))), manner=tuple(MANNERS))),
    "log_side": (bark, dict(many=(4, 5, 6), parted=(1, 2), sway=(1.0, 1.6, 2.2))),
    "log_end": (rings, dict(off=((1.2, -0.8), (-1.5, 0.6), (0.3, 1.6)), every=(2.2, 2.6, 3.2), rim=(2.4, 3.0))),
    "earth": (earth, dict(pebbles=(0, 2, 4, 6), roots=(0, 2, 4))),
    "grass_side": (grass_side, dict(deep=((3, 6), (4, 9), (5, 12)), locks=(13, 17, 21), ground=(2, 22))),
    "mossy_brick": (mossy_brick, dict(moss=(0.1, 0.2, 0.3, 0.45), rows=(2, 4))),
} | {f"stone_{manner}": (stone, dict(manner=(manner,), marks=(0, 6, 12), step=(0.026, 0.034, 0.042))) for manner in MANNERS}
PICTURES = {f"study_{name}": Picture(None, make, "face" if name.startswith(("grass", "log_end")) else "block", beside=("dirt", "gravel"), varies=VARIES.get(name)) for name, make in TRY.items()}
