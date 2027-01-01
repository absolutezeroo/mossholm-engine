"""The rocks and the ores in them. Each rock is a relief that light falls on (`relief.py`), made as the rock was: stone is low beds one over
the other; andesite a fine paste that parts along slanting cracks, pale where the light takes their lips; diorite and granite are
crystals one against the other, small and pale in one, large and red with flecks of quartz and mica in the other; calcite is smooth
slanting swellings; tuff is ash pressed into slanting lenses.

The first ones were flat patches of tone laid side by side. The owner saw at once that Faithful's were better: they had relief.

And the minerals: coal lies in flat angular seams; iron is slipped bands of rust; copper runs in crooked veins from block to block, green
where air got in; gold is torn leaves and wires. In each rock they lie otherwise."""
import numpy as np

import ore
import relief as R
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"


def _bend(much, wide, seed=1):
    return much * R.rough(seed, wide), much * R.rough(seed + 1, wide)


def _own(points, tones, seed):
    """What the matter of each crystal is, lighter or darker of itself."""
    return np.random.default_rng(seed).choice(tones, len(points))


def _stone():
    beds = R.lenses(30, 320, (1.5, 3.6), (0.7, 1.3), 0, (0, 0.5 * R.rough(120, 5, 2))) + 0.3 * R.rough(80, 1.5, 0.7)
    return R.toned(R.lit(beds, 0, 0.8, 1.1, 1.0), ("#67676a", "#747476", "#7f8081", "#8f8f8f"), (7, 29, 48, 16))


# Where andesite parts: each a broken line that climbs to the right, none as long as the block, or it is counted.
PARTS = (((2, 6), (7, 5), (11, 3)), ((13, 11), (19, 9), (26, 7)), ((-5, 14), (1, 13), (6, 11)), ((7, 20), (13, 18), (18, 17)), ((21, 17), (26, 15), (31, 14)),
         ((17, 26), (23, 24), (30, 22)), ((-2, 27), (4, 26), (9, 24)), ((8, 32), (13, 31), (18, 29)), ((22, 33), (27, 32), (30, 31)), ((20, 2), (23, 1), (27, 1)),
         ((9, 13), (11, 14), (13, 14)))


def _andesite():
    paste = 0.75 * R.lenses(14, 170, (1.8, 4.5), (0.7, 1.3), -14)
    return R.toned(R.lit(paste - 2.6 * R.cracks(PARTS, 0.7, _bend(0.35, 3)), 0, 0.9, 0.8),
                   ("#66676a", "#737477", "#7f8083", "#8b8c8f", "#9b9c9b", "#b0b0a4"), (4, 16, 35, 30, 10, 5))


def _diorite():
    points = R.seeds(5, 7, 8, 0.42)
    hump, which, joint = R.lumps(points, bend=_bend(0.9, 1.6))
    own = _own(points, (-0.8, -0.2, -0.2, 0.2, 0.3, 0.4), 3)[which]
    return R.toned(R.lit(R.soft(1.1 * np.minimum(joint, 2) + 3.2 * hump, 0.45), R.soft(own, 0.5), 0.9, 1.0),
                   ("#7c7d7f", "#919294", "#a6a5a6", "#bebfc1", "#d0cfce", "#e8e8e7"), (3, 11, 23, 22, 24, 17))


def _granite():
    points = R.seeds(9, 4, 5, 0.42)
    hump, which, joint = R.lumps(points, turn=-20, flat=1.2, bend=_bend(1.1, 2.2))
    own = _own(points, (-0.3, -0.1, 0.0, 0.1, 0.3), 2)[which]
    tile = R.toned(R.lit(R.soft(1.5 * np.minimum(joint, 1.7) + 4.5 * hump, 0.4) + 0.1 * R.rough(6, 0.8), own, 0.9, 0.75),
                   ("#4f362e", "#66483c", "#815747", "#936352", "#a16d59", "#af7d6a", "#c6a396"), (3, 7, 17, 26, 31, 15, 1))
    # Quartz and mica: two pixels at most, strewn evenly.
    for k, (x, y) in enumerate(R.seeds(31, 4, 5, 0.45)):
        x, y = int(x), int(y)
        if k % 5 in (0, 2):
            tile.put(x, y, 6)
            tile.put(x + 1, y, max(5, tile.get(x + 1, y)))
        elif k % 5 == 1:
            tile.put(x, y, 1)
            tile.put(x, y + 1, 2)
    return tile


def _calcite():
    hump, _, joint = R.lumps(R.seeds(12, 3, 4, 0.42), turn=-32, flat=1.5, bend=_bend(1.3, 2.5))
    planes = R.soft(0.6 * np.minimum(joint, 3) + 7 * hump, 0.9) + 0.45 * R.lenses(4, 60, (2, 4), (0.9, 1.8), -32)
    return R.toned(R.lit(planes, 0, 0.9, 0.5), ("#b2b4b3", "#c6c8c5", "#d8d9d4", "#e7e6df", "#f1f2ee", "#fdfdfb"), (5, 15, 26, 30, 17, 7))


def _tuff():
    pressed = R.lenses(19, 190, (1.9, 3.9), (1.0, 1.7), -30) + 0.3 * R.rough(3, 1.2, 1)
    return R.toned(R.lit(pressed, 0.2 * R.rough(8, 2), 1.0, 1.0), ("#4b4e46", "#5c5d53", "#696d6b", "#82817a", "#9c9e93"), (11, 29, 34, 21, 5))


ROCKS = {"stone": _stone, "andesite": _andesite, "diorite": _diorite, "granite": _granite, "calcite": _calcite, "tuff": _tuff}

# Their forms: `#` the mineral, `g` what the air made of it.
COAL_LUMPS = {
    "seam": """
...####...##..
.############.
###############
###############
.########.####.
....#####..##..""",
    "wedge": """
..####...
#########
#########
.#######.
..###....""",
    "slab": """
######...
#########
.########
....###..""",
    "chip": """
.##.
####
.###""",
}
# Bands that slip past one another: whole round lumps are potatoes.
IRON_LUMPS = {
    "streak": """
...######......
############...
.#####.#######.
....##########.
.....####......""",
    "patch": """
..####...
#######..
.########
.#######.
..####...""",
    "smear": """
..#####.
#######.
.######.""",
    "stain": """
####.
.####""",
}
COPPER_LUMPS = {
    "pocket": """
...###....
.######g..
######gggg
..#..##g..""",
    "knot": """
.###..
####gg
..#.g.""",
    "green": """
.gg.
gggg
.g..""",
}
# Torn leaves of metal, and the wires from one to the next: with arms all round they are stars.
GOLD_LUMPS = {
    "fern": """
..##.......
.####......
######.....
.###.##....
..#...###..
......#####
.....#####.
......##...""",
    "spray": """
.###..
#####.
.#####
..#..#""",
    "leaf": """
...##
.####
#####
.##..""",
    "thread": """
##.....
.##....
..###..
...####
....#.#""",
    "dust": """
##
.#""",
}
# Of each: its forms, its tones, the darkest first, so much of each, and its facets: how many across the block, and how much each has a light of its own.
MINERALS = {
    "coal": (COAL_LUMPS, ("#141418", "#1d1e23", "#292a31", "#3a3c45", "#5a5e6b"), (22, 32, 26, 14, 6), (11, 0.9)),
    "iron": (IRON_LUMPS, ("#6d4a3a", "#946650", "#b98768", "#d3a583", "#ecc9aa"), (12, 24, 30, 22, 12), (9, 0.5)),
    "copper": (COPPER_LUMPS, ("#75402d", "#a9583a", "#cf7049", "#e78f63", "#f9bd93"), (14, 26, 30, 20, 10), (10, 0.5)),
    "gold": (GOLD_LUMPS, ("#8f5f1a", "#c8891f", "#edb932", "#fbdc55", "#fff6b8"), (12, 24, 30, 22, 12), (12, 0.7)),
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
# Where each lies, in each rock: along the beds of stone, calcite and tuff, anyhow between the crystals of the others.
PLACES = {
    "stone": {"coal": (("seam", 2, 2), ("slab", 20, 9), ("wedge", 4, 14), ("seam", 16, 19), ("chip", 29, 15), ("slab", 3, 26)),
              "iron": (("streak", 2, 2), ("smear", 21, 4), ("patch", 14, 11), ("stain", 27, 11), ("smear", 1, 15), ("streak", 17, 20), ("patch", 3, 23)),
              "copper": (("pocket", 20, 3), ("knot", 3, 24), ("green", 25, 24)),
              "gold": (("fern", 3, 2), ("~leaf", 21, 4), ("thread", 13, 11), ("~spray", 24, 14), ("leaf", 3, 15), ("~fern", 15, 20), ("dust", 29, 26), ("~spray", 5, 25))},
    "andesite": {"coal": (("wedge", 20, 1), ("seam", 2, 7), ("slab", 20, 13), ("chip", 12, 2), ("seam", 6, 19), ("wedge", 23, 24)),
                 "iron": (("patch", 2, 3), ("streak", 16, 2), ("smear", 8, 12), ("patch", 21, 13), ("streak", 2, 19), ("smear", 18, 25), ("stain", 12, 28)),
                 "copper": (("knot", 22, 4), ("pocket", 3, 14), ("knot", 20, 25)),
                 "gold": (("spray", 4, 3), ("~fern", 18, 2), ("thread", 10, 11), ("~leaf", 24, 14), ("fern", 2, 17), ("~spray", 16, 22), ("dust", 27, 24), ("~leaf", 7, 27))},
    "diorite": {"coal": (("slab", 3, 2), ("seam", 15, 5), ("wedge", 1, 12), ("chip", 13, 14), ("slab", 11, 21), ("slab", 26, 15), ("chip", 4, 26)),
                "iron": (("smear", 4, 1), ("streak", 14, 5), ("patch", 1, 10), ("smear", 22, 15), ("patch", 11, 16), ("streak", 18, 23), ("stain", 3, 25)),
                "copper": (("pocket", 4, 3), ("knot", 16, 12), ("pocket", 21, 23)),
                "gold": (("leaf", 2, 3), ("~spray", 14, 1), ("fern", 21, 8), ("~thread", 7, 13), ("spray", 15, 17), ("~fern", 2, 21), ("leaf", 20, 25), ("~dust", 29, 21))},
    "granite": {"coal": (("seam", 14, 1), ("wedge", 1, 5), ("slab", 11, 11), ("seam", 19, 16), ("wedge", 3, 19), ("chip", 15, 25), ("slab", 22, 26)),
                "iron": (("streak", 15, 1), ("patch", 2, 6), ("stain", 12, 12), ("streak", 17, 14), ("smear", 3, 17), ("patch", 20, 23), ("smear", 4, 26)),
                "copper": (("knot", 3, 4), ("pocket", 20, 14), ("knot", 8, 24)),
                "gold": (("fern", 20, 1), ("~spray", 7, 4), ("leaf", 2, 12), ("~fern", 11, 13), ("dust", 26, 13), ("~spray", 22, 20), ("thread", 3, 21), ("~leaf", 12, 26))},
    "calcite": {"coal": (("wedge", 7, 1), ("slab", 21, 5), ("~slab", 1, 11), ("~wedge", 17, 15), ("chip", 28, 20), ("slab", 8, 23), ("chip", 24, 27), ("chip", 12, 10)),
                "iron": (("patch", 8, 1), ("smear", 22, 3), ("streak", 1, 10), ("patch", 19, 12), ("smear", 10, 19), ("streak", 17, 23), ("stain", 4, 26)),
                "copper": (("pocket", 4, 5), ("knot", 24, 23), ("green", 5, 27)),
                "gold": (("spray", 9, 2), ("~leaf", 21, 2), ("fern", 1, 9), ("~spray", 17, 11), ("thread", 25, 17), ("~leaf", 6, 20), ("fern", 15, 22), ("~dust", 29, 27))},
    "tuff": {"coal": (("seam", 9, 4), ("slab", 23, 0), ("chip", 2, 9), ("wedge", 20, 12), ("seam", 1, 16), ("slab", 17, 22), ("chip", 10, 27)),
             "iron": (("streak", 9, 3), ("smear", 23, 9), ("patch", 1, 11), ("stain", 14, 13), ("streak", 16, 18), ("patch", 5, 23), ("smear", 22, 27)),
             "copper": (("knot", 11, 2), ("pocket", 22, 11), ("knot", 5, 22)),
             "gold": (("fern", 2, 2), ("~leaf", 18, 1), ("spray", 24, 9), ("~thread", 11, 12), ("~leaf", 2, 16), ("~fern", 17, 18), ("dust", 29, 21), ("thread", 4, 25), ("spray", 24, 28))},
}
# The veins of copper: each goes from a side of the block to the same place of the other, so that it runs on through the next.
VEINS = {
    "stone": (((0, 12, "m"), (5, 10, "t"), (9, 13, "m"), (16, 16, "g"), (20, 15, "m"), (27, 18, "t"), (30, 13, "m"), (32, 12, "m")),
              ((9, 13, "t"), (12, 8, "m"), (14, 4, "t"), (16, 2, "n")), ((20, 15, "t"), (18, 20, "m"), (14, 24, "g"), (12, 27, "n"))),
    "andesite": (((8, 0, "m"), (10, 5, "t"), (14, 9, "m"), (15, 15, "g"), (18, 18, "m"), (14, 24, "t"), (9, 28, "m"), (8, 32, "m")),
                 ((14, 9, "m"), (20, 12, "t"), (26, 11, "g"), (29, 13, "n")), ((14, 24, "t"), (7, 23, "m"), (3, 25, "n"))),
    "diorite": (((0, 20, "m"), (6, 18, "g"), (10, 14, "m"), (18, 9, "t"), (22, 5, "m"), (26, 3, "n")),
                ((10, 14, "t"), (12, 20, "m"), (17, 24, "n")), ((24, 16, "m"), (28, 19, "t"), (32, 20, "m"))),
    "granite": (((20, 0, "m"), (18, 4, "t"), (13, 8, "m"), (12, 13, "g"), (8, 16, "m"), (10, 21, "t"), (17, 26, "m"), (20, 32, "m")),
                ((13, 8, "t"), (8, 10, "m"), (3, 12, "n")), ((17, 26, "m"), (24, 24, "t"), (28, 25, "n"))),
    "calcite": (((0, 19, "m"), (6, 17, "t"), (11, 18, "m"), (17, 13, "g"), (21, 12, "m"), (26, 15, "t"), (32, 19, "m")),
                ((11, 18, "t"), (14, 23, "m"), (19, 26, "n")), ((21, 12, "m"), (23, 7, "t"), (28, 3, "n"))),
    "tuff": (((0, 8, "t"), (6, 10, "m"), (11, 14, "m"), (15, 17, "g"), (21, 20, "m"), (27, 24, "n")),
             ((11, 14, "t"), (16, 11, "m"), (20, 6, "n")), ((26, 6, "m"), (32, 8, "t"))),
}


def _ore(rock, mineral):
    lumps, tones, shares, facets = MINERALS[mineral]

    def draw():
        held = {}
        for path in VEINS[rock] if mineral == "copper" else ():
            held = {**ore.vein(path), **held}
        held = {**held, **ore.form(lumps, PLACES[rock][mineral])}
        return ore.set_in(ROCKS[rock](), held, TONES_IN.get((rock, mineral), tones), shares, facets, 1 + list(ROCKS).index(rock), GREEN, GLEAMS.get(mineral))
    return draw


def _name(rock, mineral):
    return f"{mineral}_ore" if rock == "stone" else f"{rock}_{mineral}_ore"


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {rock: Picture(f"{BLOCKS}{rock}.png", lambda draw=draw: draw().image(), kind="block", beside=_at("dirt", _name(rock, "coal"))) for rock, draw in ROCKS.items()} | {
    _name(rock, mineral): Picture(f"{BLOCKS}{_name(rock, mineral)}.png", _ore(rock, mineral), kind="block", beside=_at(rock, "dirt"),
                                   meta=GLEAMS[mineral].meta(_name(rock, mineral)) if mineral in GLEAMS else None,
                                   waits="no block is an ore of this rock yet" if mineral in GLEAMS and rock != "stone" else None) for rock in ROCKS for mineral in MINERALS}
