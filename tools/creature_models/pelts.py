"""The coats of hair laid lock over lock (`fur.pelt`): how long it is, and where it parts, on each animal that has one.

`PELTS` are those the animals of the packs wear. `TRIED` are on trial, shown under the coat the animal has (`gallery.py trial NAME...`), and enter no pack before the
owner chooses; then the line goes up into `PELTS`."""
from fur import GLEAM, ROUND, Lay, pelt, sleek, strands
from tufts import flat, mixed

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
# Round under a thick coat, whose hairs are told here and there.
PLUSH, DENSE = sleek(0.9, 0.14, 12, 1.5, 0.6, ROUND, 0.5), sleek(1.0, 0.14, 12, 1.5, 0.8, ROUND, 0.45)
# The young: hardly a hair is told from the others.
DOWNY = mixed(("front", "hind"), sleek(0.7, 0.06, 6, 0.8, 0.8), mixed(("muzzle", "snout"), flat, sleek(0.7, 0.06, 10, 1.3, 0.6, ROUND, 0.5)))
# A box of another colour than the flank behind it has hair of its own, or that of the belly would come out on it.
apart = lambda names, coat: mixed(names, coat, coat)
PELTS |= {"rabbit": PLUSH, "lynx": mixed(("cheek", "muzzle"), flat, PLUSH), "goat": mixed(("beard",), strands(3), sleek(0.9, 0.08, 10, 1.5, 0.6, head=0.5)), "raccoon": DENSE, "otter": PLUSH, "beaver": DENSE,
         "squirrel": mixed(("stem", "brush", "puff", "curl"), strands(3, 0.6, 0.7), apart(("ham",), PLUSH))} | {name: DOWNY for name in (
             "kit kid lynx_kitten raccoon_kit fawn roe_fawn moose_calf reindeer_calf ibex_kid fox_cub arctic_fox_cub badger_cub marmot_pup".split())}
# Left as it was: the boarlet, whose stripes this would fray.
# The female of the moose is built on the male, and takes its hair from it.
TRIED = {}
