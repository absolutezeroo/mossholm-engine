"""The edge of what is wet: peat, and the reeds that stand beside it. Peat is dark, close and made of what died in it: pale roots and stalks lie in
it, level as they sank. Reeds are stalks with their knots, long leaves that bend under their own weight, and plumes; the stalks of one picture go on
in the one above, so that two or three make one plant."""
from PIL import Image

import soil
from palette import rgba
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"

# Peat: its ground ".", what is darker "#" and "=", clods "o" and "O", roots "r" lit "R" and their shade "s".
PEAT = {"=": "#1f1612", "#": "#291d17", ".": "#35271e", "o": "#443226", "O": "#533e2d", "r": "#654d35", "R": "#7c6242", "s": "#241914"}
MATTED = (("..oOOo..", ".oOoooo.", "ooooo.##", ".##..#.."), (".ooo...", "oOOooo.", "oooOOoo", ".##oo.#", "...##.."),
          ("...ooo.", ".oOOooo", "ooooo##", ".##.#.."), ("oOOo...", "ooooOo.", ".#oooo#", "...##.."))
ROOTS = (("..RRr..", "rr..srR", "s.....s"), ("rR....", ".srRr.", "...ssr"), ("...rRRr", ".rRsss.", "rs....."), ("Rr...", ".sRr.", "...sr"),
         ("rRRrr", "sss.s"), ("..rR", "rRss", "ss.."))
FLAKES = (("oO", ".o"), ("Oo",), ("oOo",), ("o.", "oO"), (".oo", "oo."))
HOLLOWS = (("###.", ".=##"), ("##", "=#"), ("..##", "##=."), ("#=#",), ("##.", ".##"))


def _peat(seed=12):
    return soil.lettered(soil.strewn(MATTED, ((ROOTS, 7), (HOLLOWS, 15), (FLAKES, 10)), ((), 0), seed), PEAT)


# Reeds: a stalk lit at its left "L" and dark at its right "D", its knots "K"; leaves lit "O", plain "o", in the shade "x"; plumes "P" to "Q".
REED = {"L": "#a9a75c", "M": "#8c9247", "D": "#5f6d2f", "K": "#c6bd7c", "k": "#4f5a2a", "O": "#9dbb52", "o": "#749a3b", "x": "#4d742c",
        "P": "#cfb695", "p": "#ae8f70", "q": "#8a6a54", "Q": "#67493d"}
# Long and narrow: each stands beside its stalk, then its tip falls.
LANCE = ("....OO....", "...Oooo...", "...Oo.xo..", "..Oox..xo.", "..Oo....x.", "..Oo......", ".Oox......", ".Oo.......", ".Oo.......", "Oox.......", "Oo........",
         "ox........", "ox........", "x.........")
BLADE = ("....O", "...Oo", "...Oo", "...Oo", "..Oox", "..Oo.", "..Oo.", ".Oox.", ".Oo..", ".Oo..", "Oox..", "ox...", "ox...", "x....")
BENT = ("..OO..", ".Ooxo.", "Oox.xo", "Oo...x", "Oo....", "ox....", "ox....", "x.....")
SHORT = ("...O", "..Oo", "..Oo", ".Oox", ".Oo.", "Oox.", "ox..", "x...")
# What a plume is made of: threads that fall from its stalk, to the side the wind blows, and short ones behind.
THREADS = (("PP...", ".Ppp.", "...pq", "....q"), ("P...", "PPp.", "..pq", "...q"), ("PPp..", "..ppq", "....q"))
BEHIND = ((".pP", "pq.", "q.."), ("..P", ".pp", ".q."))


def _mirrored(grid):
    """The form on the other side of its stalk: its light and its shade stay where they are."""
    return tuple(row[::-1] for row in grid)


def _put(out, grid, x, y):
    for j, row in enumerate(grid):
        for i, letter in enumerate(row):
            if letter != "." and 0 <= x + i < soil.SIDE and 0 <= y + j < soil.SIDE:
                out.putpixel((x + i, y + j), rgba(REED[letter]))


def _stalk(out, x, top, knots, sways=()):
    """Two pixels wide from `top` to the foot of the picture, where one of above stands; a pixel aside between each pair of `sways`."""
    aside = lambda y: sum(way for first, last, way in sways if first <= y < last)
    for y in range(top, soil.SIDE):
        _put(out, ("LD",) if (y // 6 + x) % 3 else ("MD",), x + aside(y), y)
    for y in knots:
        _put(out, ("KK", "kk"), x + aside(y), y)


def _plume(out, x, y, rows, way=1):
    """Threads from the foot of the plume up, so that the upper ones lie over the lower ones. `rows`: which thread, in turn."""
    for k, which in reversed(list(enumerate(rows))):
        thread, short = THREADS[which], BEHIND[k % 2]
        thread = thread[1:] if k == 0 else thread
        if way > 0:
            _put(out, short, x - 2, y + 2 * k + 2)
            _put(out, thread, x, y + 2 * k)
        else:
            _put(out, _mirrored(short), x + 1, y + 2 * k + 2)
            _put(out, _mirrored(thread), x + 2 - len(thread[0]), y + 2 * k)
    _put(out, ("P", "P"), x + (way < 0), y - 1)


# Where the stalks stand, in both pictures.
STALKS = (4, 12, 19, 27)


def _stem():
    out = Image.new("RGBA", (soil.SIDE, soil.SIDE), (0, 0, 0, 0))
    _put(out, _mirrored(BLADE), 7, 15)
    _put(out, BENT, 20, 9)
    _put(out, BLADE, 14, 2)
    for x, knots, sways in zip(STALKS, ((9, 26), (17,), (6, 23), (14, 30)), (((12, 24, -1),), ((6, 22, 1),), ((9, 21, -1),), ((4, 27, 1),))):
        _stalk(out, x, 0, knots, sways)
    _put(out, LANCE, 5, 12)
    _put(out, _mirrored(BENT), 13, 18)
    _put(out, _mirrored(SHORT), 1, 3)
    _put(out, _mirrored(BLADE), 24, 17)
    _put(out, SHORT, 20, 23)
    return out


def _top():
    out = Image.new("RGBA", (soil.SIDE, soil.SIDE), (0, 0, 0, 0))
    _put(out, _mirrored(BLADE), 8, 17)
    _put(out, BENT, 21, 22)
    for x, top, knots in zip(STALKS, (15, 11, 19, 10), ((27,), (20,), (29,), (23,))):
        _stalk(out, x, top, knots)
    _plume(out, 4, 8, (1, 0, 2))
    _plume(out, 12, 1, (1, 0, 2, 0, 1))
    _plume(out, 19, 12, (1, 2, 0))
    _plume(out, 27, 2, (1, 2, 0, 1), way=-1)
    _put(out, LANCE, 13, 18)
    _put(out, _mirrored(SHORT), 1, 21)
    _put(out, SHORT, 28, 17)
    return out


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {
    "peat": Picture(f"{BLOCKS}peat.png", _peat, kind="block", beside=_at("mud", "podzol_top", "dirt", "moss_block")),
    "reeds": Picture(f"{BLOCKS}reeds.png", _top, kind="plant", beside=_at("kelp", "plants_01", "plants_04")),
    "reeds_stem": Picture(f"{BLOCKS}reeds_stem.png", _stem, kind="plant", beside=_at("kelp_plant", "plants_01", "plants_04")),
}
