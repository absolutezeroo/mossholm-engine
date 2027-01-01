"""The ground: earth, coarse earth, the litter of a forest, grass, sand, gravel. Each has the mean colour of what it took the place of, for the
tint of the biomes and what lies beside it were made for that. Earth is built as Faithful's is (a plain ground, small lit clods, short flecks of
shade, a few pebbles), which the owner asked for after other manners were refused; its forms and their places are ours."""
from PIL import Image

import soil
from palette import rgba
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"

# Grey: the block's tint colours it.
GRASS = ("#727272", "#818181", "#8e8e8e", "#9b9b9b", "#aaaaaa", "#bababa")


EARTH = {"#": "#523725", ".": "#775439", "o": "#986e4b", "O": "#bf8c62", "x": "#6d6b67", "X": "#8f8c86", "Y": "#4f4239"}
CLODS = (("..oOo..", ".oOOoo.", "oOooo.o", "ooo.oo.", ".o..##."), (".oo.oo.", "oOOo.oo", "oOoooo.", ".ooo.##", "..##..."),
         ("..ooo.", ".oOOoo", "oOOoo.", "ooo.o#", "..#.#."), (".oO...", "oOOoo.", ".oooOo", "##.ooo", "..#.#."),
         ("...oOo", ".ooOOo", "oOOoo.", "oo.oo#", ".#...#"), (".oOo.", "ooOOo", ".oooo", "o.oo#", "..##."))
LIT = ((".oO.", "oOOo", "ooo."), ("oOo.", ".oOo", "..oo"), (".Oo", "oOo", "oo."), ("oOOo", ".ooo"), (".oo.", "oOOo", ".oOo", "..o."),
       ("oO.", "ooo", ".o."), (".oOo", "oOo.", "oo.."), ("oOo", "oo."), (".oOO.", "oOooo", ".o.o."))
SHADE = (("##",), ("##", ".#"), ("#.", "##"), (".#", "#."), ("#", "#"), ("###", ".#."), (".##", "##."), ("#",))
CRUMBS = (("oo",), ("o", "o"), (".o", "o."), ("oO",), ("o",), ("oo", ".o"))
PEBBLES = ((".Xx", "XxY", ".Y."), ("XX.", "xxY"), (".X.", "XxY", "xY."))


# Coarse earth: that of above with hollows between its clods and larger stones.
COARSE = EARTH | {"-": "#654630", "=": "#452e20", "x": "#6b6966", "X": "#8e8b86", "W": "#a19e98", "Y": "#47403a"}
HOLLOWS = ((".##", "###", "##."), ("##.", ".##", ".##"), (".#", "##", "#."), ("#.", "##", ".#"), ("..#", ".##", "##."), (".##.", "####", ".#.."),
           ("##", "##"), ("#..", "##.", ".##"))
STONES = PEBBLES + ((".XWx", "XXxx", "xxYY", ".Y.."), (".WX.", "WXxx", "XxxY", ".YY."), ("XWx.", "xXxY", ".xYY"))

# Litter: dead leaves "o" over older ones, lit "O" and shaded "#", needles "*" and a little green "g".
LITTER = {".": "#513b1b", "#": "#452e19", "o": "#68461d", "O": "#8a5b25", "*": "#ab6a2a", "g": "#50501a"}
LEAVES = (("..ooO", ".oooo", "oooo.", "#oo.."), ("oo...", "Oooo.", ".oooo", "..oo#"), ("oooO.", ".oooo", "..##."), (".oo.", "oooO", "oooo", ".o##"),
          ("...oo", ".ooO.", "ooo..", "o#..."), ("oo..", ".ooo", "..Oo", "...o"))
SMALL = (("oo.", ".oo"), (".oo", "oo."), ("ooo", ".o."), ("oo", "oo"), ("o.", "oo", ".o"), (".o", "oo", "o."), ("oooo",), ("..o", ".oo", "oo."))
NEEDLES = (("..*", ".O*", "O.."), ("**..", ".*OO"), ("...*", "..*.", ".O..", "O..."), ("*O.", ".OO"), (".O**", "OO.."), ("O.", "O*", ".*"),
           (".**", "O.."))
GREEN = (("..g", ".gg", "gg."), ("gg..", ".ggg"), ("g..", "gg.", ".gg"), ("..gg", ".gg."), (".g", "gg", "g."))
DIM = (("###.", ".###"), ("..##", ".##.", "##.."), ("##.", "###", ".#."), (".##", "##."), ("###", "###", ".##"), (".#", "##", "#."),
       ("##..", ".##.", "..##"))


def _dirt():
    return soil.lettered(soil.strewn(CLODS, ((LIT, 12), (SHADE, 28), (CRUMBS, 10)), (PEBBLES, 5), 145), EARTH)


def _coarse_dirt(seed=27):
    earth = soil.strewn(CLODS, ((HOLLOWS, 15), (LIT, 16), (CRUMBS, 8)), (STONES, 6), seed)
    return soil.lettered(soil.hollowed(earth, "oOxXWY"), COARSE)


def _podzol_top(seed=107):
    return soil.lettered(soil.strewn(LEAVES, ((DIM, 24), (NEEDLES, 11), (GREEN, 9), (SMALL, 34)), ((), 0), seed, (5, 5)), LITTER)


def _podzol_side():
    return soil.hung(_dirt(), _podzol_top(), 11, LITTER["#"], EARTH["#"])


def _grass(seed=2):
    return soil.of_tones(soil.blades(seed), GRASS)


def _fringe():
    out = Image.new("RGBA", (soil.SIDE, soil.SIDE), (0, 0, 0, 0))
    for at, tone in soil.fringe(soil.blades(2), 5).items():
        out.putpixel(at, rgba(GRASS[tone]))
    return out


def _sand(seed=63):
    return soil.grains(("#cdb688", "#d6c596", "#dccfa3", "#e3dab0", "#ece7c6"), (6, 25, 40, 24, 5), seed).image()


def _gravel():
    return soil.pebbles((("#605c5c", "#726e6d", "#827f7e", "#929090", "#a7a5a4"), ("#625a58", "#756b68", "#877c78", "#988d89", "#ada19d"),
                         ("#5e6164", "#707376", "#808487", "#909496", "#a5a9aa")), (12, 24, 31, 23, 10), 8)


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {
    "dirt": Picture(f"{BLOCKS}dirt.png", _dirt, kind="block", beside=_at("grass_block_top", "stone")),
    "coarse_dirt": Picture(f"{BLOCKS}coarse_dirt.png", _coarse_dirt, kind="block", beside=_at("dirt", "stone")),
    "podzol_top": Picture(f"{BLOCKS}podzol_top.png", _podzol_top, kind="block", beside=_at("coarse_dirt", "grass_block_top")),
    "podzol_side": Picture(f"{BLOCKS}podzol_side.png", _podzol_side, kind="face", beside=_at("dirt", "coarse_dirt")),
    "grass_block_top": Picture(f"{BLOCKS}grass_block_top.png", _grass, kind="block", beside=_at("dirt", "sand")),
    "grass_block_side_overlay": Picture(f"{BLOCKS}grass_block_side_overlay.png", _fringe, kind="face", beside=_at("dirt", "stone")),
    "sand": Picture(f"{BLOCKS}sand.png", _sand, kind="block", beside=_at("dirt", "gravel")),
    "gravel": Picture(f"{BLOCKS}gravel.png", _gravel, kind="block", beside=_at("sand", "stone")),
}
