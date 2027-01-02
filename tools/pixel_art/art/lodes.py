"""The minerals as they lie in the earth, each in a way of its own, so that one is told from another by its form before its colour.

Coal is heaps of black blocks with corners. Iron is lenses of rust laid level, in leaves that slipped one on the other. Copper came up a crack: a vein that forks, swells
and is pinched, and goes on in the next block, green where water stood. Gold is torn: heaps
of it, and the thread that goes from one to the next. (It lay in a vein of white quartz at first: so small, the white looked like what a rubber leaves.)

Where they lie is composed by hand: a vein left to chance is a stripe on a wall, and four of them are one drawing."""
import numpy as np

import ore
import relief as R
from art.rocks import BLOCKS, ROCKS
from drawing.face import merged, small
from picture import Picture

# Of each mineral: its tones, the darkest first, so much of each, and its facets: how many across the block, and how much each has a light of its own.
MINERALS = {
    "coal": (("#141418", "#1d1e23", "#292a31", "#3a3c45", "#5a5e6b"), (22, 32, 26, 14, 6), (11, 0.9)),
    "iron": (("#6d4a3a", "#946650", "#b98768", "#d3a583", "#ecc9aa"), (12, 24, 30, 22, 12), (9, 0.5)),
    "copper": (("#75402d", "#a9583a", "#cf7049", "#e78f63", "#f9bd93"), (14, 26, 30, 20, 10), (10, 0.5)),
    "gold": (("#8f5f1a", "#c8891f", "#edb932", "#fbdc55", "#fff6b8"), (12, 24, 30, 22, 12), (12, 0.7)),
}
# The light that goes over the three metals; coal is dull.
GLEAMS = {
    "iron": ore.Gleam(("#fae6d3", "#ffffff"), 2, 4300),
    "copper": ore.Gleam(("#ffdcc0", "#fff6ea"), 2, 3700),
    "gold": ore.Gleam(("#fff3a0", "#fffef0"), 3, 2700),
}
GREEN = ("#2f6351", "#468d74", "#6cba9a")
# Black in a white rock is a hole: a little lighter there.
PALE_COAL = ("#1d1e22", "#292b31", "#383a43", "#4c4f5a", "#6d727f")
# In a rock of its own colour: darker where it is in the shade, paler where it shines.
TONES_IN = {("diorite", "coal"): PALE_COAL, ("calcite", "coal"): PALE_COAL, ("granite", "iron"): ("#4a2c20", "#7d5232", "#bd8a55", "#e0b57e", "#f7dcb0"), ("granite", "copper"): ("#4a2218", "#94452a", "#dc7444", "#f79a6c", "#ffcfa8")}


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


# Where each lies in stone.
COAL = ((7, 5, 7.5, 3.4), (24, 11, 6.5, 3.2), (8, 18, 5.5, 3.0), (22, 24, 8.0, 3.6), (4, 28, 3.0, 2.0))
IRON = ((8, 3, 7.5, 2), (25, 8, 5.5, 1), (17, 13, 7.0, 2), (4, 19, 5.5, 2), (23, 22, 7.5, 2), (11, 28, 5.0, 1))
COPPER = (((0, 11, 1.7), (5, 9, 0.8), (10, 12, 2.3), (16, 15, 1.1), (21, 14, 2.2), (27, 17, 0.8), (32, 11, 1.7)), ((10, 12, 1.5), (13, 6, 1.6), (17, 1, 0.3)),
          ((21, 14, 1.6), (19, 21, 1.0), (13, 25, 2.0), (9, 30, 0.3)), ((26, 25, 1.5), (29, 27, 1.7)))
GOLD = ((((2, 5, 0.3), (8, 8, 1.9), (14, 12, 1.5), (19, 18, 2.3), (25, 21, 1.5), (30, 27, 0.3)), ((14, 12, 1.2), (20, 7, 1.5), (26, 4, 0.3)), ((5, 22, 0.4), (9, 25, 1.6), (13, 29, 0.3))),
        ((8, 8, 2.4), (13, 12, 1.5), (19.5, 18.5, 2.7), (25, 21, 1.5), (20, 7, 1.9), (9.5, 25, 1.9), (29, 12, 1.5), (3, 15, 1.1), (27, 29, 1.2)))


def torn(vein, heaps_, seed=1, thin=0.55):
    """Metal torn along its own vein: heaps of it at `heaps_` (x, y, half across), and between them a thread, `thin` as wide as `vein` says, broken here and there."""
    thread = along(tuple(tuple((x, y, max(0.35, wide * thin)) for x, y, wide in path) for path in vein), seed, 0.35) > 0
    out = thread & (R.rough(seed + 5, 2.2) > -1.0)
    for k, (x, y, size) in enumerate(heaps_):
        dx, dy = R.near(x % 32, y % 32)
        out |= np.hypot(dx * 0.85 + 0.25 * dy, dy * 1.1) < size * (1 + 0.5 * R.rough(seed * 7 + k, 1.0))
    return pixels(out, 4)


# Black in a pale rock is seen from block to block: its heaps are smaller there.
LESS = {"andesite": 0.85, "diorite": 0.85, "calcite": 0.72}
# Of several of each, the one that was kept after looking.
SEEDS = {
    "coal": 5, "iron": 4, "copper": 2, "gold": 2,
    ("andesite", "coal"): 14, ("andesite", "iron"): 9, ("andesite", "copper"): 12, ("andesite", "gold"): 3,
    ("diorite", "coal"): 14, ("diorite", "iron"): 8, ("diorite", "copper"): 10, ("diorite", "gold"): 2,
    ("granite", "coal"): 3, ("granite", "iron"): 2, ("granite", "copper"): 6, ("granite", "gold"): 11,
    ("calcite", "coal"): 10, ("calcite", "iron"): 2, ("calcite", "copper"): 12, ("calcite", "gold"): 7,
    ("tuff", "coal"): 3, ("tuff", "iron"): 10, ("tuff", "copper"): 12, ("tuff", "gold"): 1,
}


def moved(places, rock):
    """`places` as they lie in another rock: seen from behind, upside down, and farther, or the ores of six rocks are one drawing."""
    k = list(ROCKS).index(rock)
    if isinstance(places[0][0], tuple):
        return tuple(moved(path, rock) for path in places)
    return tuple(((32 - x if k % 2 else x) + 11 * k, (32 - y if k // 2 % 2 else y) + 7 * k, *rest) for x, y, *rest in places)


def lode(mineral, rock="stone", seed=None):
    tones, shares, facets = MINERALS[mineral]
    seed = seed or SEEDS.get((rock, mineral), SEEDS[mineral])
    green = light = None
    if mineral == "coal":
        shares = (20, 28, 26, 18, 8)
        mask, light = heaps(tuple((x, y, LESS.get(rock, 1) * wide, LESS.get(rock, 1) * high) for x, y, wide, high in moved(COAL, rock)), seed)
    elif mineral == "iron":
        mask = leaves(moved(IRON, rock), seed)
    elif mineral == "copper":
        mask = pixels(along(moved(COPPER, rock), seed) > 0, 4)
        green = wet(mask, seed)
    else:
        mask = torn(moved(GOLD[0], rock), moved(GOLD[1], rock), seed)
    held = {(int(x), int(y)): "g" if green is not None and green[y, x] else "#" for y, x in np.argwhere(mask)}
    return ore.set_in(ROCKS[rock](), held, TONES_IN.get((rock, mineral), tones), shares, facets, seed, GREEN, GLEAMS.get(mineral), light)


def _beside(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


def _name(rock, mineral):
    return f"{mineral}_ore" if rock == "stone" else f"{rock}_{mineral}_ore"


# The metals the land lays in another rock than stone (`geology.rocks` of the pack's `worldgen.ron`); coal is in each. The others are drawn, and wait.
LAID = {("granite", "iron"), ("diorite", "iron"), ("andesite", "iron"), ("calcite", "iron"), ("diorite", "copper"), ("andesite", "copper"), ("tuff", "copper"),
        ("granite", "gold"), ("tuff", "gold")}

PICTURES = {_name(rock, mineral): Picture(f"{BLOCKS}{_name(rock, mineral)}.png", lambda rock=rock, mineral=mineral: lode(mineral, rock), "block", beside=_beside(rock, "dirt"),
                                          meta=GLEAMS[mineral].meta(_name(rock, mineral)) if mineral in GLEAMS else None,
                                          waits="no block is an ore of this rock yet" if mineral in GLEAMS and rock != "stone" and (rock, mineral) not in LAID else None) for rock in ROCKS for mineral in MINERALS}
