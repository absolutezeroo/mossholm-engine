"""The rocks and the ores in them. What parts two rocks is how they were made: stone lies in beds; andesite is fine, with small pale
laths strewn in it; diorite and granite are crystals one against the other, black and white in one, of three colours in the other;
calcite parts along slanting planes; tuff is ash, with what fell in it.

And the minerals: coal lies in flat angular seams; iron is streaks of rust, paler in their middle; copper runs in crooked veins from block
to block, green where air got in; gold grows in ferns and threads. In each rock they lie otherwise."""
import ore
import stone
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"


def _stone():
    tile = stone.strata(("#67686a", "#757677", "#838485", "#909191"), seed=21, strokes=120, long=(4, 11))
    for x, y, long in ((4, 6, 5), (19, 13, 6), (9, 22, 5), (25, 27, 4)):
        for i in range(long):
            tile.put(x + i, y + (i * 2 // long), 0)
    return tile


def _andesite():
    tile = stone.strata(("#74767a", "#7e8083", "#87898b", "#909293", "#a5a6a3", "#b4b5b0"), seed=8, strokes=170, long=(2, 5))
    return stone.laths(tile, 30, 8, pale=5, dark=0)


def _diorite():
    return stone.crystals(("#7e7f83", "#96979a", "#b3b3b4", "#c4c4c3", "#d2d2cf", "#dfdedb"), ((4, 44, 5), (3, 26, None), (2, 14, None), (0, 16, 1)), 11, seed=4)


def _granite():
    return stone.crystals(("#5f4540", "#82574a", "#96664f", "#a57058", "#b17d66", "#c19a8a"), ((3, 40, 4), (2, 30, 3), (5, 13, None), (0, 11, 1)), 10, seed=6, lean=0.25)


def _calcite():
    return stone.cleaved(("#bdbfbd", "#cbccc9", "#d6d7d3", "#dfdfdb", "#e7e7e2", "#f0efea"),
                         ((7, 6, 8, 5, 4), (22, 11, 9, 4, 2), (12, 20, 8, 5, 4), (28, 24, 6, 5, 2), (3, 28, 7, 3, 2), (19, 29, 6, 3, 4), (29, 3, 5, 3, 4)),
                         ((3, 9, 9, 3, 1), (17, 16, 10, 3, 1), (8, 26, 8, 3, 1), (24, 30, 7, 2, 1), (20, 7, 6, 3, 5), (9, 17, 7, 3, 5), (26, 21, 6, 2, 5)), seed=3)


def _tuff():
    return stone.ash(("#484a45", "#5b5d56", "#6b6d65", "#797b72", "#8a8b80", "#9b9b91"), 5,
                     ((4, 5, ("oooo", "ooo."), 4), (18, 3, (".oo", "ooo", "oo."), 4), (11, 13, ("ooo", ".oo"), 3), (24, 14, ("oooo", "oooo", ".oo."), 4), (2, 20, ("oo", "oo"), 4),
                      (14, 24, (".ooo", "oooo", "oo.."), 4), (26, 26, ("ooo", "oo."), 3), (20, 19, ("oo",), 4), (8, 29, ("oo",), 4)))


ROCKS = {"stone": _stone, "andesite": _andesite, "diorite": _diorite, "granite": _granite, "calcite": _calcite, "tuff": _tuff}

# k: its edge, dark, where it goes under the rock; then to what shines.
COAL = dict(k="#17171b", a="#222329", b="#31333a", e="#5d6370")
COAL_LUMPS = {
    "seam": """
...kkkk...kk..
.kkkaaakkkaak.
kkaabbaaaabbakk
kaabeaabaaaaaak
.kkaaaabb.kaak.
....kkaak..kk..""",
    "wedge": """
..kkkk...
kkkabaakk
kaabbeaak
.kaaaaak.
..kak....""",
    "slab": """
kkkkkk...
kabeaakkk
.kaaabaak
....kkk..""",
    "chip": """
.kk.
kabk
.kak""",
}
IRON = dict(r="#6e4331", b="#9a6444", c="#c08a63", d="#dcb28c")
# Bands that slip past one another, dark under and never all round: with an edge on every side a lump is a potato, or an eye.
IRON_LUMPS = {
    "streak": """
...bccdcb......
bcddccbbbccb...
.rbbrr.bcddccb.
....bccbbrrbbr.
.....rrbr......""",
    "patch": """
..bccb...
bcddcbb..
.rrbccdcb
.bccbbrr.
..rbbr...""",
    "smear": """
..bcdcb.
bccbbrr.
.rrbccb.""",
    "stain": """
bcdb.
.rbcb""",
}
# In a rock of its own colour: darker at its edge, yellower where it shines.
IRON_IN_RED = dict(r="#43261f", b="#7a4427", c="#cf9350", d="#f0cb8c")
COPPER = dict(k="#7c3f27", b="#bb6138", c="#e08a58", p="#35705c", q="#5aa888")
COPPER_IN_RED = dict(k="#4a1f16", b="#d4703f", c="#f8b184", p="#2c6654", q="#63bd98")
COPPER_LUMPS = {
    "pocket": """
...bbc....
.kbccbbq..
kbbkbbqqpp
..k..kkq..""",
    "knot": """
.bcb..
kbbkqp
..k.q.""",
    "green": """
.pq.
pqqp
.p..""",
}
GOLD = dict(k="#8a5e1c", b="#c98f22", c="#efbf3c", e="#fdeb9a")
# Torn leaves of metal, and the wires from one to the next: with arms all round they are stars.
GOLD_LUMPS = {
    "fern": """
..cc.......
.cecb......
ceecbk.....
.bbk.bb....
..k...cbb..
......ceecb
.....bccbk.
......bk...""",
    "spray": """
.bcc..
cceeb.
.cbkbb
..k..c""",
    "leaf": """
...cc
.ceeb
bccbk
.bk..""",
    "thread": """
cb.....
.bb....
..kcc..
...cebb
....k.c""",
    "dust": """
cb
.k""",
}
MINERALS = {"coal": (COAL_LUMPS, COAL), "iron": (IRON_LUMPS, IRON), "copper": (COPPER_LUMPS, COPPER), "gold": (GOLD_LUMPS, GOLD)}
TONES_IN = {("granite", "iron"): IRON_IN_RED, ("granite", "copper"): COPPER_IN_RED}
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
    "diorite": {"coal": (("slab", 3, 2), ("seam", 15, 5), ("wedge", 1, 12), ("chip", 13, 14), ("seam", 11, 21), ("slab", 26, 15), ("chip", 4, 26)),
                "iron": (("smear", 4, 1), ("streak", 14, 5), ("patch", 1, 10), ("smear", 22, 15), ("patch", 11, 16), ("streak", 18, 23), ("stain", 3, 25)),
                "copper": (("pocket", 4, 3), ("knot", 16, 12), ("pocket", 21, 23)),
                "gold": (("leaf", 2, 3), ("~spray", 14, 1), ("fern", 21, 8), ("~thread", 7, 13), ("spray", 15, 17), ("~fern", 2, 21), ("leaf", 20, 25), ("~dust", 29, 21))},
    "granite": {"coal": (("seam", 14, 1), ("wedge", 1, 5), ("slab", 11, 11), ("seam", 19, 16), ("wedge", 3, 19), ("chip", 15, 25), ("slab", 22, 26)),
                "iron": (("streak", 15, 1), ("patch", 2, 6), ("stain", 12, 12), ("streak", 17, 14), ("smear", 3, 17), ("patch", 20, 23), ("smear", 4, 26)),
                "copper": (("knot", 3, 4), ("pocket", 20, 14), ("knot", 8, 24)),
                "gold": (("fern", 20, 1), ("~spray", 7, 4), ("leaf", 2, 12), ("~fern", 11, 13), ("dust", 26, 13), ("~spray", 22, 20), ("thread", 3, 21), ("~leaf", 12, 26))},
    "calcite": {"coal": (("wedge", 7, 1), ("slab", 21, 5), ("seam", 0, 11), ("wedge", 18, 15), ("chip", 28, 22), ("seam", 8, 23)),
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
    lumps, tones = MINERALS[mineral]
    tones = TONES_IN.get((rock, mineral), tones)
    return lambda: ore.set_in(ROCKS[rock](), lumps, tones, PLACES[rock][mineral], VEINS[rock] if mineral == "copper" else ())


def _name(rock, mineral):
    return f"{mineral}_ore" if rock == "stone" else f"{rock}_{mineral}_ore"


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {rock: Picture(f"{BLOCKS}{rock}.png", lambda draw=draw: draw().image(), kind="block", beside=_at("dirt", _name(rock, "coal"))) for rock, draw in ROCKS.items()} | {
    _name(rock, mineral): Picture(f"{BLOCKS}{_name(rock, mineral)}.png", _ore(rock, mineral), kind="block", beside=_at(rock, "dirt")) for rock in ROCKS for mineral in MINERALS}
