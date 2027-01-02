"""What the packs `examples` and `examples_creatures` hold: a key, a ring, a charm, a coin, a ticket, a pack saddle and a bell."""
import numpy as np

import items
from art.forge import CORD, edged
from drawing.canvas import Canvas
from drawing.light import banded, inflated
from drawing.paths import Limb
from palette import WOOD
from picture import Picture, among, of_parts

FIRST = "content/examples/assets/textures/items/"
CREATURES = "content/examples_creatures/assets/textures/items/"
# Gold as the pack's ingot has it, from its outline to its glint.
GOLD = dict(zip("pqrstuv", ("#752802", "#b26411", "#dc9613", "#e9b115", "#fad64a", "#fdf55f", "#fffde0")))

KEY = """
..................qqqqqq....
.................quttttsq...
................quvtssssrq..
...............qutsqqqqrrrp.
...............qtsq....qrrp.
...............qtsq....qsrp.
...............qtsq....qsrp.
...............qtsq....qsrp.
...............qssrqqqqsrqp.
................qsssssssrp..
...............qtsrrrrrqp...
..............qutrppppp.....
.............qutrp..........
............qutrp...........
...........qutrp............
..........qutrp.............
.........qutrp..............
........qutrqp..............
.......qutrpsqp.............
......qutrp.qsqp............
.....qutrqp..qsqp...........
....qutrpsqp..qrp...........
...qutrp.qsqp..p............
...qtrp...qsqp..............
...qrp.....qrp..............
....p.......p...............
"""

GEM = dict(zip("ABCDEFGH", ("#0d3f45", "#14626a", "#1c868c", "#28aaa6", "#3fd0c4", "#8beedd", "#d2fbf0", "#ffffff")))
RING = """
.........BBBBBB.........
.......BBGHGFEEBA.......
......BGHGFFEEEDDA......
......BGGFEEEEDDCA......
......BFEFFFFFEDCA......
.......BEDEEEDDCA.......
........BDDDDCCA........
......qqqBDDCCApqq......
....qqvuusBCCAsrrrpp....
...qvutssspAApsrrqqrp...
..qvutsppp....pppqqrqp..
..quuspp........ppqrrp..
.quusp............pqrqp.
.qutsp............pqrqp.
.qutsp............pqrqp.
.qutsp............pqrqp.
.qttsp............pqrqp.
.qttrsp..........pqqrqp.
..qtssp..........prrrp..
..qstrssp......pqrrrqp..
...qsttrssqqqqrrssrqp...
....ppsstttsssssrrqp....
......pppqrrrrqqpp......
.........pppppp.........
"""


def key():
    return items.draw(KEY, GOLD, at=(2, 3))


def ring():
    return items.draw(RING, GOLD | GEM, at=(4, 4))


WICKER = dict(zip("abcdef", ("#3a2510", "#5f411f", "#8a6231", "#b0854a", "#cfa868", "#e8cc92")))
WOOL = dict(zip("ABCDEW", ("#431712", "#6d2a20", "#963f30", "#b65643", "#d27961", "#f0e2c2"))) | {"w": "#c9b48c"}
SADDLE = """
.........BBBBBBBBBB.........
.......BBEEEEEDDDDDBA.......
......BEEDDDDDDDDCCCA.......
......BWWWWWWWWWWwwwwA......
......BwWWWWWWWWwwwwwA......
.....BEDDDDDDDDDCCCCCBA.....
.....BDDDDDDDDDCCCCCBBA.....
.bbbbBDDDDDDDCCCCCBBBBAbbbb.
bfeeedaDDDDDCCCCCCBBbeeeddca
bedddcaDDDCCCCCCBBBBbdddccba
abbbbaaDDCCCCCCCBBBBabbbbaaa
beedcbaDCCCCCCCBBBBBbedcbdca
bdcbedcaCCCCCCBBBBBAbcbedcba
bcbeedbaCCCCCCBBBBBAbbedcbda
bbedcbeaWBWBWBWBwBwAbedcbdca
bedcbedaw.w.w.w.w.w.bdcbdcba
bdcbedca............bcbdcbda
bcbedcba............bbdcbdca
bbedcbda............bdcbdcba
bedcbdca............bcbdcbca
bdcbdcba............bbdcbcba
acbdcbaa............abcbcbaa
.aaaaaa..............aaaaaa.
"""


def pack_saddle():
    return items.draw(SADDLE, WICKER | WOOL, at=(2, 5))


BRASS = dict(zip("pqrstuv", ("#4a2608", "#7d4511", "#a8681c", "#d1942e", "#ecc04f", "#fae18a", "#fffbe0")))
BELL = """
.........bbbba..........
........bfedcba.........
........bfeddca.........
........bfeddca.........
.........bedca..........
.........bedca..........
........bfeddca.........
........bbccbaa.........
.......qqqqpppp.........
......qttvtssrrp........
.....qtuvutssrrqp.......
.....qtuvutssrrqp.......
.....qtuvttssrrqp.......
.....qtuvttssrrqp.......
.....qtuvttssrrqp.......
....qstuvttssrrrqp......
....qstuvttsssrrqp......
....qtuuvttsssrrqqp.....
...qstuvtttsssrrrqp.....
..qsttuvtttsssrrrrqp....
.qsttuvvttttsssrrrrqqp..
qstuuvvuttttssssrrrrqqp.
qqqqqqqqqqqqqqppppppppp.
.qrsttsssssrrrrrrqqqqp..
..ppppppprtsrqppppppp...
.........qtsrp..........
..........ppp...........
"""
HANDLE = dict(zip("abcdefg", WOOD))


def porter_bell():
    return items.draw(BELL, BRASS | HANDLE, at=(5, 2))


_GOLD = among("gold_ingot", "golden_sword", "golden_apple", "bread", "iron_ingot")
COIN = tuple(GOLD[letter] for letter in "pqrstuv")
TEAL = tuple(GEM[letter] for letter in "ABCDEFGH")


def coin():
    """Struck gold, seen a little from the side: its edge is milled, its rim stands over the field, and a star is struck in it."""
    canvas = Canvas(32)
    edge, face = canvas.oval(17, 17, 24.6, 25.6), canvas.oval(14.8, 15, 24.4, 25.4)
    rim = canvas.layer("edge", COIN).paint(edge | face, 1)
    rim.paint((edge - face) & canvas.where((canvas.x - canvas.y) % 3 == 0), 2).paint((edge | face).edge(1, 0) | (edge | face).edge(0, 1), 0)
    light = (canvas.x - 14.8) + (canvas.y - 15)
    gold = canvas.layer("face", COIN).paint(face, np.where(light < 0, 5, 3))
    field = canvas.oval(14.8, 15, 19, 20)
    gold.paint(field, np.where(light < 5, 3, 4)).paint(field.edge(-1, 0) | field.edge(0, -1), 2)
    points = [(14.8 + radius * np.sin(k * np.pi / 5), 15.4 - radius * np.cos(k * np.pi / 5)) for k in range(10) for radius in ((7.6, 3.3)[k % 2],)]
    star = canvas.polygon(*points).trimmed()
    canvas.layer("star", COIN).paint(star.moved(1, 1), 1).paint(star, np.where(canvas.x < 15, 5, 4)).paint(star.edge(-1, 0), 6)
    gold.paint(canvas.pixels((7, 7), (8, 6), (6, 8), (9, 5)), 6)
    return canvas


def ticket():
    """Stiff paper, aslant: a star printed on it, and a stub that tears off."""
    canvas = Canvas(32)
    paper, ink = ("#6b4a22", "#a67c40", "#d2ad6c", "#ecd6a0", "#f8ebc6", "#fffaea"), ("#5c1f14", "#963522", "#c4523a", "#e07a58")
    turn = np.radians(-28)
    to = lambda u, v, by=(0, 0): (15.5 + u * np.cos(turn) - v * np.sin(turn) + by[0], 15.5 + u * np.sin(turn) + v * np.cos(turn) + by[1])
    u = (canvas.x - 15.5) * np.cos(turn) + (canvas.y - 15.5) * np.sin(turn)
    v = (canvas.y - 15.5) * np.cos(turn) - (canvas.x - 15.5) * np.sin(turn)
    # A bite is taken out of the middle of each short side.
    bites = canvas.where((np.hypot(u - 14.4, v) < 3.2) | (np.hypot(u + 14.4, v) < 3.2))
    whole = (canvas.polygon(*(to(*p) for p in ((-14, -8), (14, -8), (14, 8), (-14, 8)))) - bites).trimmed()
    edged(canvas.layer("paper", paper).paint(whole, np.where(u - v < 4, 4, 3)), lit=5, dark=1)
    band = whole.shrunk().shrunk() & canvas.where((abs(v) < 5.4) & (u < 5.4) & (u > -9.8))
    print_ = canvas.layer("print", ink).paint(band, np.where(u + v < -3, 2, 1)).paint(band.edge(-1, 0) | band.edge(0, -1), 3)
    star = canvas.layer("star", paper)
    star.letters("...5...\n...5...\n5555554\n.55554.\n..554..\n.55.44.\n.5...4.", {"5": 5, "4": 3}, (10, 13))
    canvas.shaded_by("star", by=-1)
    print_.paint(whole.shrunk() & canvas.where((abs(u - 7.6) < 0.6) & (np.floor(v) % 3 != 0)), 0)
    return canvas


def charm():
    """A drop of green stone in a claw of gold, on a cord tied for the neck."""
    canvas = Canvas(32)
    cord = canvas.layer("cord", CORD)
    for way, tone in ((-1, 3), (1, 2)):
        line = Limb([(15.5 + way * 1.2, 11.5), (15.5 + way * 7.4, 7.6), (15.5 + way * 6.6, 2.8), (15.5, 1.8)], (2, 2, 2, 2)).drawn(canvas)
        cord.paint(line.shape, np.where((line.far % 3) < 1, tone - 1, tone))
    cord.paint(cord.shape.edge(1, 0) | cord.shape.edge(0, 1), 0)
    drop = canvas.oval(15.5, 20.6, 16.6, 17.4) | canvas.polygon((15.5, 9.6), (22.6, 17.6), (8.4, 17.6))
    setting = canvas.layer("setting", COIN).paint(drop, np.where(canvas.x + canvas.y < 36, 4, 2))
    edged(setting, lit=5)
    stone = drop.shrunk().shrunk()
    gem = canvas.layer("stone", TEAL).paint(stone, banded(inflated(stone, 0.9), (0.25, 0.5, 0.75, 0.93), first=1))
    gem.paint(stone.edge(1, 0) | stone.edge(0, 1), 1).paint(stone.edge(-1, 0) | stone.edge(0, -1), 3)
    gem.paint(canvas.pixels((12, 17), (13, 16), (12, 18), (13, 17)), 7).paint(canvas.pixels((18, 24), (19, 23), (17, 25)), 5)
    ring = canvas.oval(15.5, 10.4, 5, 5)
    edged(canvas.layer("ring", COIN).paint(ring, 4), lit=6).clear(canvas.pixels((15, 10), (16, 10)))
    return canvas


PICTURES = {
    "coin": of_parts(coin, FIRST + "coin.png", beside=_GOLD),
    "ticket": of_parts(ticket, FIRST + "ticket.png", beside=among("leather", "bread", "hay", "bucket", "beef")),
    "charm": of_parts(charm, FIRST + "charm.png", beside=_GOLD),
    "key": Picture(FIRST + "key.png", key, beside=_GOLD),
    "ring": Picture(FIRST + "ring.png", ring, beside=_GOLD),
    "pack_saddle": Picture(CREATURES + "pack_saddle.png", pack_saddle,
                           beside=among("leather", "bread", "hay", "bucket", "beef")),
    "porter_bell": Picture(CREATURES + "porter_bell.png", porter_bell, beside=_GOLD),
}
