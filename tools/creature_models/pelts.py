"""The coats of hair laid lock over lock (`fur.pelt`): how long it is, and where it parts, on each animal that has one.

`PELTS` are those the animals of the packs wear. `TRIED` are on trial, shown under the coat the animal has (`gallery.py trial NAME...`), and enter no pack before the
owner chooses; then the line goes up into `PELTS`."""
from fur import GLEAM, Lay, pelt, sleek, strands
from tufts import mixed

# Most of a coat lies flat; on a face and a leg, all of it.
FACE = {"head": Lay(1.1, 0.55, 0.0, 0, 0, 0.0)}
CLOSE = {**FACE, "trunk": Lay(2.5, 0.68, 0.38, 0.2, 0.4, 0.08), "neck": Lay(3.4, 0.8, 0.6, 0.3, 0.35, 0.12)}
THICK = {**FACE, "trunk": Lay(3.4, 0.75, 0.5, 0.3, 0.35, 0.1), "neck": Lay(3.2, 0.8, 0.75, 0.4, 0.3, 0.12), "tail": Lay(3.8, 0.85, 0.8, 0.4, 0.35, 0.15)}
SHAGGY = {**FACE, "trunk": Lay(4.4, 0.85, 0.7, 0.3, 0.45, 0.12), "neck": Lay(4.4, 0.9, 0.85, 0.35, 0.35, 0.15), "leg": Lay(3.0, 0.7, 0.35, 0.2, 0.25, 0.12)}
YOUNG = {**FACE, "trunk": Lay(2.3, 0.7, 0.4, 0.25, 0.25, 0.08), "neck": Lay(2.3, 0.7, 0.55, 0.3, 0.2, 0.1), "tail": Lay(2.4, 0.75, 0.6, 0.3, 0.2, 0.1),
         # Short: on so low a leg a long lock takes the black of the foot up to the knee.
         "leg": Lay(1.0, 0.7, 0.0, 0, 0, 0.1)}
PELTS = {
    # Short and close, but for the mane that hangs under the neck.
    "stag": pelt({"trunk": Lay(3.6, 0.72, 0.45, 0.2, 0.45, 0.08), "neck": Lay(4.0, 0.8, 0.85, 0.35, 0.4, 0.15), "head": Lay(1.6, 0.6, 0.0, 0, 0, 0.05)}, 18),
    # Thick and soft: a full brush, a ruff.
    "fox": pelt({"trunk": Lay(3.4, 0.75, 0.5, 0.3, 0.35, 0.1), "neck": Lay(3.2, 0.8, 0.75, 0.4, 0.3, 0.12), "tail": Lay(3.8, 0.85, 0.8, 0.4, 0.35, 0.15), "head": Lay(1.6, 0.6, 0.0, 0, 0, 0.05)}, 16),
    # Long guard hairs over the shoulders and the back.
    "wolf": pelt({"trunk": Lay(4.4, 0.78, 0.65, 0.3, 0.5, 0.1), "neck": Lay(4.2, 0.9, 0.85, 0.35, 0.35, 0.15), "tail": Lay(4.0, 0.85, 0.75, 0.3, 0.35, 0.12),
                  "head": Lay(1.8, 0.6, 0.1, 0.2, 0, 0.05)}, 20),
} | {name: pelt(lay, sway) for lay, sway, names in (
    (CLOSE, 14, "roebuck roe doe ibex ibex_doe"), (THICK, 16, "arctic_fox marmot badger"), (SHAGGY, 20, "bear polar_bear boar moose reindeer"),
    (YOUNG, 16, "wolf_pup bear_cub polar_cub"))
    for name in names.split()}
# So short that one sees the body: cattle, those that are brushed, and asses. What hangs on them is in strands.
HANGS = ("mane", "forelock", "dock", "tassel", "tuft")
CATTLE, BRUSHED, ASS = mixed(HANGS, strands(4), sleek(0.9, long=0.9, wide=0.8)), mixed(HANGS, strands(), sleek(1.1, 0.03, 12, muscles=GLEAM)), mixed(HANGS, strands(3), sleek(0.85, 0.06, 12, 1.5))
PELTS |= {"cow": CATTLE, "bull": CATTLE, "calf": CATTLE, "horse": BRUSHED, "foal": BRUSHED, "donkey": ASS, "donkey_foal": ASS}
# Left as they were: the rabbit, the raccoon, the lynx and the goat, which gain nothing from locks laid over locks.
# The female of the moose is built on the male, and takes its hair from it. Of the other females and the young, those whose body is large enough to show it; on the fawns,
# the boarlet, the calves of the moose and the reindeer, the ibex kid and the cubs of the foxes, the badger and the marmot it gains nothing, or loses a white tail or a clean cheek.
TRIED = {}
