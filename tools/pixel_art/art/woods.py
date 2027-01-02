"""The woods: what parts two of them is how they are made, and their colour after. Of each, its boards, its bark and the end of its log.

Oak: four boards, a grain that closes in arches, one knot; brown bark in ridges that break into plates. Birch: wide boards, nearly plain, short dark flecks; white bark with level
pores. Spruce: six narrow boards full of knots; bark in small scales. Jungle: two very wide boards, long ribbons; smooth bark with
ribs. Acacia: a grain in waves; bark in lozenges. Dark oak: wide boards, deep coarse grain; bark in thick plates. Cherry: fine, even
boards with a soft sheen; bark in shining bands that peel. Mangrove: short boards of every length; bark in long strings."""
import wood
from materials import Matter
from palette import timber
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"


def board(base, step=0.03, joint=0.05):
    return timber(base, 3, 3, step, joint)


OAK = board("#a98a55")
# Redder than its boards: bark that weathers.
OAK_BARK = Matter(("#1a1011", "#2f1d18", "#4a2f20", "#68472c", "#85603a", "#a17b4c", "#bd9865")).calm(2, 2, 0.052)
BIRCH, BIRCH_BARK = board("#c8b684", 0.025), ("#3a3836", "#6b6865", "#b4b1ab", "#cfcdc8", "#dcdad5", "#e6e4df", "#efeee9")
SPRUCE, SPRUCE_BARK = board("#7a5b36", 0.028), timber("#402b18", 3, 3, 0.035)
JUNGLE, JUNGLE_BARK = board("#a97a56", 0.026), timber("#57471f", 3, 3, 0.035)
ACACIA, ACACIA_BARK = board("#ad5d34", 0.023, 0.045), timber("#68625a", 3, 3, 0.042)
DARK_OAK, DARK_OAK_BARK = board("#4b321b", 0.025), timber("#3d3020", 3, 3, 0.035)
CHERRY, CHERRY_BARK = board("#e2b4ad", 0.022, 0.03), timber("#3f2733", 3, 3, 0.035)
MANGROVE, MANGROVE_BARK = board("#783b34", 0.028), timber("#57462e", 3, 3, 0.038)

FACES = {
    "oak_planks": lambda: wood.planks(OAK, [(8, (3,), 0, "4354434534", ()), (8, (20,), -1, "4534454345", ((9, 3.5, 1.5),)), (8, (12,), 0, "3454344543", ()),
                                            (8, (27,), 1, "4344354434", ())], seed=3, wave=1.2, bends=3, calm=0.15),
    "birch_planks": lambda: wood.planks(BIRCH, [(11, (22,), 0, "4454434544", ()), (10, (6,), 0, "4454443544", ()), (11, (15,), 0, "4445443444", ())], seed=5, wave=0.6, calm=0.2, flecks=34),
    "spruce_planks": lambda: wood.planks(SPRUCE, [(5, (8,), 0, "43534", ((20, 2, 1.3),)), (6, (25,), 0, "43543", ()), (5, (14,), -1, "53454", ((3, 2, 1.1),)),
                                                  (5, (29,), 0, "34543", ()), (6, (5,), 0, "45354", ((23, 2.5, 1.5),)), (5, (18,), 0, "45343", ())], seed=7, wave=0.6, calm=0.1),
    "jungle_planks": lambda: wood.planks(JUNGLE, [(16, (26,), 0, "444553344455433", ()), (16, (9,), 1, "4433445544334", ())], seed=12, wave=1.3, bends=2, calm=0.1),
    "acacia_planks": lambda: wood.planks(ACACIA, [(8, (30,), 0, "4536435", ()), (8, (9,), -1, "5346354", ()), (8, (21,), 1, "4354635", ()), (8, (5,), 0, "3546345", ())],
                                         seed=13, wave=2.4, bends=4, calm=0.05),
    "dark_oak_planks": lambda: wood.planks(DARK_OAK, [(11, (10,), 0, "45346354", ()), (10, (27,), 0, "53463543", ((13, 4.5, 1.7),)), (11, (18,), 0, "46354635", ())],
                                           seed=17, wave=1.2, calm=0.05),
    "cherry_planks": lambda: wood.planks(CHERRY, [(6, (17,), 0, "44544", ()), (5, (4,), 1, "4454", ()), (5, (24,), -1, "45445", ()), (6, (12,), 0, "54445", ()),
                                                  (5, (30,), 1, "4454", ()), (5, (20,), 0, "44544", ())], seed=19, wave=0.5, calm=0.25),
    "mangrove_planks": lambda: wood.planks(MANGROVE, [(8, (2, 13), 0, "4354435", ()), (8, (7, 25), 0, "5344534", ()), (8, (0, 19), 1, "4543544", ()),
                                                      (8, (10, 28), 0, "3454435", ())], seed=23, wave=0.9, calm=0.1),
    "birch_log_side": lambda: wood.bands(BIRCH_BARK, seed=5, marks=((3, 4, 6, 1), (20, 8, 5, 1), (9, 13, 4, 1), (24, 17, 7, 1), (2, 20, 3, 1), (13, 23, 6, 1), (28, 27, 4, 1), (6, 29, 5, 1), (17, 1, 3, 1)),
                                         curls=((12, 10, 6), (22, 21, 5), (1, 25, 5))),
    "spruce_log_side": lambda: wood.furrows(SPRUCE_BARK, [(1, 1, 0.1), (6, 1, 0.2), (11, 1, 0.1), (16, 1, 0.2), (21, 1, 0.1), (27, 1, 0.15)], seed=7, ridge="5433", sway=1.0,
                                            breaks=((2, 4, 4), (7, 10, 4), (12, 2, 4), (17, 7, 4), (22, 13, 5), (28, 9, 4), (2, 15, 4), (7, 21, 4), (12, 18, 4), (17, 25, 4),
                                                    (22, 28, 5), (28, 20, 4), (12, 28, 4), (2, 26, 4))),
    "jungle_log_side": lambda: wood.furrows(JUNGLE_BARK, [(5, 1, 0.45), (17, 1, 0.5), (27, 1, 0.45)], seed=11, ridge="34455443", sway=1.2,
                                            breaks=((7, 6, 7), (19, 15, 6), (28, 25, 6), (8, 22, 6))),
    "acacia_log_side": lambda: wood.furrows(ACACIA_BARK, [(1, 1, 0.3), (9, 1, 0.35), (18, 1, 0.25), (25, 1, 0.35)], seed=14, ridge="54433", sway=1.9,
                                            bridges=((2, 2, 9, 7), (10, 12, 8, 8), (19, 4, 7, 6), (26, 15, 9, 6), (17, 19, 9, -7), (25, 25, 7, -6), (9, 26, 8, -7))),
    "dark_oak_log_side": lambda: wood.furrows(DARK_OAK_BARK, [(4, 2, 0.0), (14, 2, 0.0), (25, 2, 0.0)], seed=17, ridge="554333", sway=1.9,
                                              breaks=((6, 7, 8), (16, 14, 9), (27, 4, 9), (6, 24, 8), (16, 29, 9), (27, 20, 9))),
    "cherry_log_side": lambda: wood.bands(CHERRY_BARK, seed=19, marks=((3, 4, 6, 1), (18, 9, 8, 1), (8, 15, 5, 1), (24, 19, 6, 1), (1, 23, 7, 1), (14, 28, 6, 1)),
                                          curls=((20, 3, 9), (4, 11, 7), (14, 21, 10), (27, 27, 7)), strokes=60, long=(8, 18)),
    "mangrove_log_side": lambda: wood.furrows(MANGROVE_BARK, [(1, 1, 0.5), (4, 1, 0.4), (8, 1, 0.5), (12, 1, 0.35), (15, 1, 0.5), (19, 1, 0.4), (23, 1, 0.5), (27, 1, 0.4), (30, 1, 0.55)],
                                              seed=23, ridge="543", sway=2.4),
}
# The rings from the heart, the heart, the cracks: a wood that grows fast has wide ones.
ENDS = {
    "birch": (BIRCH, BIRCH_BARK[1:], (3.4, 3.8, 3.2, 4.0), (17, 16), ()),
    "spruce": (SPRUCE, SPRUCE_BARK, (2.2, 2.0, 2.2, 2.0, 2.0, 2.2, 2.0), (16, 15), ((95, 7, 13),)),
    "jungle": (JUNGLE, JUNGLE_BARK, (5.0, 5.2, 4.8), (16, 17), ()),
    "acacia": (ACACIA, ACACIA_BARK, (5.4, 2.2, 2.6, 2.2, 2.4), (18, 15), ((150, 6, 12),)),
    "dark_oak": (DARK_OAK, DARK_OAK_BARK, (3.0, 2.2, 3.6, 2.2, 3.4), (14, 15), ((20, 7, 14), (250, 3, 9))),
    "cherry": (CHERRY, CHERRY_BARK, (2.4, 3.2, 2.2, 3.2, 3.2), (16, 16), ()),
    "mangrove": (MANGROVE, MANGROVE_BARK, (3.4, 2.2, 2.2, 4.2, 2.2), (17, 18), ((60, 3, 8),)),
}


def end(name):
    tones, bark, widths, centre, cracks = ENDS[name]
    return lambda: wood.rings((tones[2], tones[3], tones[4], tones[5]), (bark[1], bark[2], bark[3]), widths, centre, cracks, seed=38 + 7 * list(ENDS).index(name)).image()


def _near(name):
    of = name.rsplit("_log_side", 1)[0].rsplit("_planks", 1)[0]
    return tuple(f"{BLOCKS}{near}.png" for near in ((f"{of}_log_side", "cobblestone") if name.endswith("planks") else (f"{of}_planks", "dirt")))


PICTURES = {name: Picture(f"{BLOCKS}{name}.png", lambda draw=draw: draw().image(), kind="block", beside=_near(name)) for name, draw in FACES.items()} | {
    "oak_log_side": Picture(f"{BLOCKS}oak_log_side.png", lambda: wood.plated(OAK_BARK, 11, 5, 1, 2.2), kind="block", beside=_near("oak_log_side")),
    "oak_log_top": Picture(f"{BLOCKS}oak_log_top.png", lambda: wood.sawn((OAK[0], *OAK[2:6]), OAK_BARK, 2), kind="face", beside=(f"{BLOCKS}oak_planks.png", f"{BLOCKS}oak_log_side.png")),
} | {
    f"{name}_log_top": Picture(f"{BLOCKS}{name}_log_top.png", end(name), kind="face", beside=(f"{BLOCKS}{name}_planks.png", f"{BLOCKS}{name}_log_side.png")) for name in ENDS}
