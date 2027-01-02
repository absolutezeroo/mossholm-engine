"""The minerals as they lie in the earth, each in a way of its own, so that one is told from another by its form before its colour.

Coal is heaps of black blocks with corners. Iron is lenses of rust laid level, in leaves that slipped one on the other. Copper came up a crack: a vein that forks, swells
and is pinched, and goes on in the next block, green where water stood. Gold came with quartz: a pale vein that begins and ends, and the metal torn in it.

Where they lie is composed by hand: a vein left to chance is a stripe on a wall, and four of them are one drawing."""
import numpy as np

import ore
import relief as R
from art.rocks import BLOCKS, GLEAMS, GREEN, MINERALS, ROCKS, TONES_IN
from drawing.face import merged, small
from picture import Picture

QUARTZ = ("#8f8b88", "#aeaaa4", "#c9c6bd", "#e2dfd4")
# White in a white rock is nothing: smoky there.
SMOKY = ("#5b5359", "#756c70", "#918888", "#afa6a2")


def along(paths, seed=1, uneven=0.45):
    """How far inside a vein each place is. `paths`: lists of (x, y, half its width there); past an edge it goes on at the other side."""
    inside = np.full((R.N, R.N), -99.0)
    for path in paths:
        for (x0, y0, w0), (x1, y1, w1) in zip(path, path[1:]):
            for t in np.linspace(0, 1, max(2, int(2.5 * np.hypot(x1 - x0, y1 - y0)))):
                # Its width goes from one to the other as a thing that swells, not as a cone.
                wide = w0 + (w1 - w0) * (3 * t * t - 2 * t ** 3)
                inside = np.maximum(inside, wide - np.hypot(*R.near((x0 + (x1 - x0) * t) % 32, (y0 + (y1 - y0) * t) % 32)))
    return inside + uneven * R.rough(seed * 43, 1.1)


def pixels(field, least=3):
    """The pixels a fine mask covers by half, without crumbs."""
    return merged((small(field.astype(float)) > 0.5).astype(int), least).astype(bool)


def heaps(places, seed=1, blocks=(6, 8)):
    """(the pixels, how light each is) of blocks with corners, those that `places` cover: (x, y, half as wide, half as high) each. A block is a plane or two: its top takes
    the light along its edge, and no two beside each other are as dark."""
    points = R.seeds(seed + 3, *blocks, 0.42)
    _, which, joint = R.lumps(points, flat=1.25, corners=1.15, bend=[0.25 * R.rough(seed + k, 1.0) for k in (1, 2)])
    near = np.zeros((R.N, R.N), bool)
    for x, y, wide, high in places:
        dx, dy = R.near(x, y)
        near |= (dx / wide) ** 2 + (dy / high) ** 2 < 1
    full = np.array([bool((which == k).any()) and near[which == k].mean() > 0.45 for k in range(len(points))])
    mask = pixels(full[which], 4)
    # What sticks out by one pixel is a hair, not a corner.
    for _ in range(3):
        beside = sum(np.roll(mask, way, (0, 1)).astype(int) for way in ((1, 0), (-1, 0), (0, 1), (0, -1)))
        mask = mask & (beside > 1) | (beside > 3)
    cell = which[R.FINE // 2::R.FINE, R.FINE // 2::R.FINE]
    light = 0.9 * np.random.default_rng(seed).permutation(len(points))[cell] / len(points)
    for way, much in (((1, 0), 0.55), ((0, 1), 0.3), ((-1, 0), -0.35), ((0, -1), -0.25)):
        other = np.roll(cell, way, (0, 1)) != cell
        light = light + much * (other | ~np.roll(mask, way, (0, 1)))
    return mask, light


def leaves(places, seed=1, thick=1.5):
    """Lenses in leaves: (x, y, half as long, how many leaves) each; the next lies under the last, slipped aside, with a thread of rock between here and there."""
    out = np.zeros((R.N, R.N), bool)
    for n, (x, y, long, many) in enumerate(places):
        for k in range(many):
            aside = (k - 0.5) * long * (0.5 if n % 3 else -0.5)
            dx, dy = R.near((x + aside) % 32, (y + k * (2 * thick + 0.35)) % 32)
            reach = long * (1 - 0.18 * k)
            out |= np.abs(dy + 0.35 * R.rough(seed * 17 + n, 2.0) ) < thick * np.sqrt(np.clip(1 - (dx / reach) ** 2, 0, 1)) + 0.15 * R.rough(seed + n, 0.9)
    return pixels(out, 4)


def wet(mask, seed, share=16):
    field = small(R.rough(seed + 61, 2.2))
    return mask & merged((mask & (field > np.percentile(field[mask], 100 - share))).astype(int), 3).astype(bool)


def quartz(inside, seed):
    """{pixel: how light} of a pale vein, in facets."""
    mask = pixels(inside > 0, 4)
    light = R.lit(1.6 * np.clip(inside, 0, 1.5) + 0.7 * R.rough(seed + 73, 1.2), 0, 0.9, 0.5, 0.0)
    order = light[mask].argsort().argsort() / max(1, mask.sum())
    return dict(zip([(int(x), int(y)) for y, x in np.argwhere(mask)], map(float, order)))


# Where each lies in stone.
COAL = ((7, 5, 7.5, 3.4), (24, 11, 6.5, 3.2), (8, 18, 5.5, 3.0), (22, 24, 8.0, 3.6), (4, 28, 3.0, 2.0))
IRON = ((8, 3, 7.5, 2), (25, 8, 5.5, 1), (17, 13, 7.0, 2), (4, 19, 5.5, 2), (23, 22, 7.5, 2), (11, 28, 5.0, 1))
COPPER = (((0, 11, 1.7), (5, 9, 0.8), (10, 12, 2.3), (16, 15, 1.1), (21, 14, 2.2), (27, 17, 0.8), (32, 11, 1.7)), ((10, 12, 1.5), (13, 6, 1.6), (17, 1, 0.3)),
          ((21, 14, 1.6), (19, 21, 1.0), (13, 25, 2.0), (9, 30, 0.3)), ((26, 25, 1.5), (29, 27, 1.7)))
GOLD = ((((2, 5, 0.3), (8, 8, 1.9), (14, 12, 1.5), (19, 18, 2.3), (25, 21, 1.5), (30, 27, 0.3)), ((14, 12, 1.2), (20, 7, 1.5), (26, 4, 0.3)), ((5, 22, 0.4), (9, 25, 1.6), (13, 29, 0.3))),
        ((8, 8, 2.4), (13, 12, 1.5), (19.5, 18.5, 2.7), (25, 21, 1.5), (20, 7, 1.9), (9.5, 25, 1.9), (29, 12, 1.5), (3, 15, 1.1), (27, 29, 1.2)))


def nuggets(places, inside, seed):
    """Torn metal: the heaps of `places` (x, y, half across), and threads that leave them along the vein."""
    out = np.zeros((R.N, R.N), bool)
    for k, (x, y, size) in enumerate(places):
        dx, dy = R.near(x, y)
        out |= np.hypot(dx * 0.85 + 0.25 * dy, dy * 1.1) < size * (1 + 0.5 * R.rough(seed * 7 + k, 1.0))
    return pixels(out | (inside > 0.1) & (inside < 0.9) & (R.rough(seed + 5, 1.6) > 1.0), 3)


# Of several of each, the one that was kept after looking.
SEEDS = {
    "coal": 5, "iron": 4, "copper": 2, "gold": 1,
    ("andesite", "coal"): 7, ("andesite", "iron"): 9, ("andesite", "copper"): 12, ("andesite", "gold"): 6,
    ("diorite", "coal"): 4, ("diorite", "iron"): 8, ("diorite", "copper"): 10, ("diorite", "gold"): 6,
    ("granite", "coal"): 3, ("granite", "iron"): 2, ("granite", "copper"): 6, ("granite", "gold"): 1,
    ("calcite", "coal"): 6, ("calcite", "iron"): 2, ("calcite", "copper"): 12, ("calcite", "gold"): 8,
    ("tuff", "coal"): 3, ("tuff", "iron"): 10, ("tuff", "copper"): 12, ("tuff", "gold"): 4,
}


def moved(places, rock):
    """`places` as they lie in another rock: seen from behind, upside down, and farther, or the ores of six rocks are one drawing."""
    k = list(ROCKS).index(rock)
    if isinstance(places[0][0], tuple):
        return tuple(moved(path, rock) for path in places)
    return tuple(((32 - x if k % 2 else x) + 11 * k, (32 - y if k // 2 % 2 else y) + 7 * k, *rest) for x, y, *rest in places)


def lode(mineral, rock="stone", seed=None):
    _, tones, shares, facets = MINERALS[mineral]
    seed = seed or SEEDS.get((rock, mineral), SEEDS[mineral])
    green = host = light = None
    if mineral == "coal":
        shares = (20, 28, 26, 18, 8)
        mask, light = heaps(moved(COAL, rock), seed)
    elif mineral == "iron":
        mask = leaves(moved(IRON, rock), seed)
    elif mineral == "copper":
        mask = pixels(along(moved(COPPER, rock), seed) > 0, 4)
        green = wet(mask, seed)
    else:
        inside = along(moved(GOLD[0], rock), seed)
        mask, host = nuggets(moved(GOLD[1], rock), inside, seed), (quartz(inside, seed), SMOKY if rock in ("diorite", "calcite") else QUARTZ)
    held = {(int(x), int(y)): "g" if green is not None and green[y, x] else "#" for y, x in np.argwhere(mask)}
    return ore.set_in(ROCKS[rock](), held, TONES_IN.get((rock, mineral), tones), shares, facets, seed, GREEN, GLEAMS.get(mineral), host, light)


def _beside(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {f"{mineral}_ore": Picture(f"{BLOCKS}{mineral}_ore.png", lambda mineral=mineral: lode(mineral), "block", beside=_beside("stone", "dirt"),
                                      meta=GLEAMS[mineral].meta(f"{mineral}_ore") if mineral in GLEAMS else None) for mineral in MINERALS} | {
    f"study_{rock}_{mineral}_ore": Picture(None, lambda rock=rock, mineral=mineral: lode(mineral, rock), "block", beside=(rock, "stone")) for rock in ROCKS if rock != "stone" for mineral in MINERALS}
