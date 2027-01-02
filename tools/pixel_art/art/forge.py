"""The tools and the swords drawn by parts, each matter built its own way and not one shape in five colours: wood is carved and tied, stone is struck and lashed
crosswise, copper is cast and bound in leather, iron is forged, ground and riveted, gold is thin, curled and ringed.

Places on a head are (along the handle towards its top, out to its left) from the eye, in pixels."""
import numpy as np

from drawing import matter, tidy
from drawing.canvas import Canvas
from drawing.light import banded, rounded
from drawing.paths import Limb, smooth, spun, straight, traced
from drawing.shape import far_from
from picture import among, of_parts
from rules import Excuse

MATTERS = {"wooden": (matter.DARK_STICK, matter.PALE_WOOD), "stone": (matter.DARK_STICK, matter.ROCK), "copper": (matter.DARK_WOOD, matter.COPPER),
           "iron": (matter.DARK_WOOD, matter.STEEL), "golden": (matter.DARK_WOOD, matter.GOLD)}


class Haft:
    """A canvas with a handle on it, and the places of a head counted from its eye."""

    def __init__(self, of, eye=0.8, bend=1.0, foot=(4.5, 29.0), top=(26.0, 7.5), widths=(4.6, 4, 4.4)):
        self.canvas, self.of = Canvas(32), of
        self.wood, self.metal = MATTERS[of]
        foot, top = np.array(foot), np.array(top)
        self.up = (top - foot) / np.hypot(*(top - foot))
        self.out = np.array((self.up[1], -self.up[0]))
        self.limb = Limb([foot, (foot + top) / 2 - self.out * bend, top], widths, sawn=True)
        matter.wood(self.canvas.layer("handle", self.wood), self.limb.drawn(self.canvas))
        self.eye = self.limb.at(eye)

    def to(self, *places):
        return [tuple(self.eye + self.up * u + self.out * v) for u, v in places]

    def outline(self, *lines):
        """A shape from its lines, each a curve, and the pixels along each."""
        curves = [(smooth if len(line) > 2 else straight)(self.to(*line)) for line in lines]
        shape = self.canvas.polygon(*(tuple(point) for point in np.concatenate(curves)[::2])).trimmed()
        return shape, [self.canvas.pixels(*traced(curve)) for curve in curves]

    def head(self, shape, cuts=None, name="head", along=((0, -10), (0, 14)), flakes=(), ground=3.0, tone=3, under=None):
        """The head in the way of its matter; `cuts`: the line of its edge; `along`: how its fibres run."""
        layer, canvas = self.canvas.layer(name, self.metal, under=under), self.canvas
        edge = canvas.where(far_from(cuts) < 1.3) & shape.rim() if cuts else None
        if self.of == "wooden":
            return matter.carved(layer, spun(canvas, shape, *self.to(*along)))
        if self.of == "stone":
            return tidy.gathered(matter.knapped(layer, shape, [(*self.to((u, v))[0], light) for u, v, light in flakes], edge)) or layer
        if self.of == "copper":
            return matter.cast(layer, shape, edge)
        return matter.forged(layer, shape, edge, ground, tone)

    def tied(self, low=-3.0, high=3.0, wide=5.0, name="cord", ramp=matter.CORD):
        return matter.corded(self.canvas.layer(name, ramp), Limb(self.to((low, 0), (high, 0)), (wide, wide), sawn=True).drawn(self.canvas))

    def crossed(self, size=3.4):
        """Two thongs crosswise over a head, as a stone is held that has no hole."""
        layer = self.canvas.layer("cord", matter.CORD)
        for ends in (((-size, -size), (size, size)), ((-size, size), (size, -size))):
            grain = Limb(self.to(*ends), (2.6, 2.6), sawn=True).drawn(self.canvas)
            matter.wrapped(layer, grain, 2.2, 0.4)
        return layer

    def riveted(self, *places):
        for u, v in places:
            x, y = np.round(self.to((u, v))[0]).astype(int)
            self.canvas["head"].letters("ab\nbc", dict(a=7, b=5, c=0), (x, y))

    def ringed(self, t, wide=5.4, long=1.6, name="ring"):
        """A ring of its metal round the handle."""
        half = long / 2 / self.limb.long
        grain = Limb([self.limb.at(t - half), self.limb.at(t + half)], (wide, wide), sawn=True).drawn(self.canvas)
        layer = self.canvas.layer(name, self.metal)
        return layer.paint(grain.shape, banded(rounded(grain), (0.1, 0.55, 0.8), first=2)).paint(grain.shape.edge(1, 0) | grain.shape.edge(0, 1), 0)

    def gripped(self, end=0.34, ramp=matter.LEATHER, turn=3.4):
        grain = Limb([self.limb.at(t) for t in (0.04, end / 2, end)], [5.2, 4.8, 5.2], sawn=True).drawn(self.canvas)
        return matter.wrapped(self.canvas.layer("grip", ramp), grain, turn)

    def fitted(self):
        """What the hand holds, by matter."""
        if self.of == "copper":
            self.gripped(0.24, turn=2.6)
        elif self.of == "iron":
            self.gripped()
        elif self.of == "golden":
            self.gripped(0.3)
            self.ringed(0.31, long=2.4)
            self.ringed(0.045, wide=5.8, long=3.4, name="pommel")
        return self.canvas


def axe(of):
    haft = Haft(of, bend=dict(wooden=0, stone=-0.6, copper=0.8, iron=1.3, golden=0)[of], eye=0.7 if of == "golden" else 0.8)
    if of == "wooden":
        shape, (_, cuts, _) = haft.outline([(3, -4.6), (3.4, 3), (5, 11.5)], [(5, 11.5), (0, 13), (-6, 11.5)], [(-6, 11.5), (-3.4, 3), (-3, -4.6)])
        haft.head(shape, along=((0, -5), (0, 13)))
        haft.tied()
    elif of == "stone":
        shape, (_, cuts, _) = haft.outline([(1.8, -5), (3, 0), (4, 6), (4.4, 10)], [(4.4, 10), (1, 13.2), (-3, 12.6), (-6.4, 9.4)], [(-6.4, 9.4), (-4, 4), (-3, 0), (-2, -5)])
        haft.head(shape, cuts, flakes=[(0, -4, -1), (2, 4, 1), (-3, 4, -1), (2, 8, 0), (-1.5, 7.5, 1), (-5, 8.5, -1), (1.5, 11.5, 1), (-2.5, 11, 0)])
        haft.crossed()
    elif of == "copper":
        shape, (_, cuts, _) = haft.outline([(2, -5), (2, 3), (3, 8), (6.6, 10.8)], [(6.6, 10.8), (0, 13.4), (-7.5, 11)], [(-7.5, 11), (-3, 8), (-2, 3), (-2, -5)])
        haft.head(shape, cuts)
        haft.tied(ramp=matter.LEATHER, name="thong")
    elif of == "iron":
        shape, (_, cuts, _) = haft.outline([(2.8, -4), (2.8, 3), (3.8, 7), (5.6, 10)], [(5.6, 10), (0, 14.4), (-10.5, 11)], [(-10.5, 11), (-8.5, 7.5), (-4, 5.5), (-2.8, 1), (-3.2, -4)])
        haft.head(shape, cuts)
        haft.riveted((-2, -0.5), (0.8, -0.5))
    else:
        shape, (_, left, _, right) = haft.outline([(6, -9), (2.2, -4), (2, 0), (2.2, 4), (6, 9)], [(6, 9), (0, 12.2), (-6, 9)], [(-6, 9), (-2.2, 4), (-2, 0), (-2.2, -4), (-6, -9)],
                                                   [(-6, -9), (0, -12), (6, -9)])
        haft.head(shape, left | right)
        haft.ringed(0.7, 6, 3.4, "boss")
    return haft.fitted()


def pickaxe(of):
    haft = Haft(of, eye=0.83, bend=0)
    arms = dict(wooden=([(-3, -12.5), (1, -6), (1.6, 0), (1, 6), (-3, 12.5)], [3, 4.6, 5.6, 4.6, 3]),
                stone=([(-2.4, -12.5), (0.8, -7), (1, 0), (1.2, 7), (-1.6, 13)], [2.4, 5.4, 6.4, 5.8, 2.4]),
                copper=([(-4.4, -12.5), (0.4, -7), (1.6, 0), (0.4, 7), (-4.4, 12.5)], [2, 4.8, 5.6, 4.8, 2]),
                iron=([(-3.6, -13), (0.8, -7), (1.8, 0), (0.8, 7), (-3.6, 13)], [1, 3.8, 5.6, 4.2, 4.4]),
                golden=([(-7, -11.5), (-0.8, -8), (1.8, 0), (-0.8, 8), (-7, 11.5)], [1, 4, 5, 4, 1]))[of]
    limb = Limb(haft.to(*arms[0]), arms[1], sawn=of in ("wooden", "iron"))
    grain = limb.drawn(haft.canvas)
    shape = grain.shape
    if of == "wooden":
        tidy.gathered(matter.carved(haft.canvas.layer("head", haft.metal), grain))
        haft.tied()
    elif of == "stone":
        haft.head(shape, flakes=[(1, -10, -1), (2, -6, 1), (-1, -5, -1), (1, 0, 0), (2.4, 5, 1), (-0.6, 6, -1), (1, 9, 0), (-1, 12, 1)])
        haft.crossed()
    elif of == "copper":
        haft.head(shape)
        haft.tied(-3, 3.4, ramp=matter.LEATHER, name="thong")
    else:
        layer = haft.canvas.layer("head", haft.metal)
        layer.paint(shape, banded(rounded(grain, 0.8), (0.1, 0.5, 0.8), first=3)).outlined(lit=5)
        ends = haft.canvas.where(np.minimum(grain.far, limb.long - grain.far) < 4.5) & shape
        layer.shift(ends, 1)
        if of == "iron":
            matter.forged(haft.canvas.layer("socket", haft.metal), Limb(haft.to((-2.4, 0), (4.6, 0)), (6.4, 6.4), sawn=True).drawn(haft.canvas).shape)
            haft.canvas["socket"].letters("ab\nbc", dict(a=7, b=5, c=0), tuple(np.round(haft.to((0.6, 0.4))[0]).astype(int)))
        else:
            haft.ringed(0.86, 6, 4, "boss")
    return haft.fitted()


def shovel(of):
    """A plate seen from its back: a fold down its middle, the side towards the light and the other."""
    haft = Haft(of, eye=0.62, bend=0)
    blades = dict(
        wooden=([(0, 2), (1.6, 5), (11, 5.4), (14, 3.4)], [(14, 3.4), (15, 0), (14, -3.4)], [(14, -3.4), (11, -5.4), (1.6, -5), (0, -2)]),
        stone=([(-1, 2), (3.4, 5.6), (8, 5.2)], [(8, 5.2), (12, 3.2), (15, 0.4), (12, -3.2)], [(12, -3.2), (6, -5.6), (1, -4.4), (-1, -2)]),
        copper=([(0, 2), (2, 5.4), (9, 6)], [(9, 6), (13.6, 4), (15, 0), (13.6, -4), (9, -6)], [(9, -6), (2, -5.4), (0, -2)]),
        iron=([(1, 5.6), (8.4, 5.6)], [(8.4, 5.6), (12.6, 3.4), (16, 0), (12.6, -3.4), (8.4, -5.6)], [(8.4, -5.6), (1, -5.6)]),
        golden=([(0, 2), (1.4, 5), (5.4, 6.4), (9.6, 5)], [(9.6, 5), (13.4, 2.6), (15.4, 0), (13.4, -2.6), (9.6, -5)], [(9.6, -5), (5.4, -6.4), (1.4, -5), (0, -2)]))[of]
    shape, (_, cuts, _) = haft.outline(*blades)
    canvas = haft.canvas
    if of in ("wooden", "stone"):
        haft.head(shape, cuts, along=((0, 0), (14, 0)),
                  flakes=[(0, 2, 0), (1, -3, -1), (4, 3, 1), (5, -2, -1), (8, 3, 0), (8, -3, 0), (11, 0, 1), (13, -2, -1)])
        haft.tied(-3.4, 1.4)
        return haft.fitted()
    head = canvas.layer("head", haft.metal)
    grain = spun(canvas, shape, *haft.to((0, 0), (16, 0)))
    side = grain.across * grain.half
    head.paint(shape, np.where(side < 0, 5, 4) if of == "iron" else np.where(side < 0, 4, 3)).outlined()
    ridge = shape.shrunk() & canvas.where((side > -0.8) & (side < 0.8) & (grain.far < 10))
    if of == "copper":
        # Cast: no fold but a belly, whose sheen is wide and round.
        head.paint(shape.shrunk() & canvas.oval(*haft.to((8.4, 2))[0], 4.4, 7.4, turn=45), 5)
    else:
        head.paint(ridge, 6).paint(ridge.moved(0, 1) & shape.shrunk() - ridge, 2)
    head.paint(canvas.where(far_from(cuts) < 1.3) & shape.rim(), 6)
    if of == "copper":
        haft.tied(-3.4, 1.4, ramp=matter.LEATHER, name="thong")
    else:
        socket = Limb(haft.to((-4.5, 0), (2, 0)), (5, 4.4), sawn=True).drawn(canvas)
        canvas.layer("socket", haft.metal).paint(socket.shape, banded(rounded(socket), (0, 0.6), first=2)).outlined()
    return haft.fitted()


def hoe(of):
    """A neck that goes out from the handle and a blade that hangs from it, back towards the hand: that bend is what parts it from an axe."""
    haft = Haft(of, eye=0.86, bend=0)
    blades = dict(
        wooden=([(2.4, -4), (2.6, 4), (2.4, 9), (0, 13.4)], [(0, 13.4), (-9, 13.6)], [(-9, 13.6), (-9.4, 9)], [(-9.4, 9), (-4, 8), (-1.8, 3), (-2, -4)]),
        stone=([(2, -5), (2.8, 3), (2.6, 9), (0, 13)], [(0, 13), (-5, 13.8), (-9.6, 12)], [(-9.6, 12), (-10, 9)], [(-10, 9), (-4, 7.4), (-2, 3), (-2, -5)]),
        copper=([(1.6, -5), (2.2, 3), (2, 9), (-1, 12.4)], [(-1, 12.4), (-5, 13), (-9, 14)], [(-9, 14), (-11, 11), (-10, 7.4)], [(-10, 7.4), (-5, 8.4), (-1.6, 6), (-1.4, 2), (-1.6, -5)]),
        iron=([(2, -3), (2.2, 3), (2.4, 8), (0, 12)], [(0, 12), (-4, 12.8), (-10, 14)], [(-10, 14), (-10.6, 6.5)], [(-10.6, 6.5), (-5, 8), (-1.4, 6.6), (-1, 3), (-2, -3)]),
        golden=([(1.6, -5), (2.6, 3), (2, 9), (-1, 12.6)], [(-1, 12.6), (-5, 13.4), (-9.5, 15.4)], [(-9.5, 15.4), (-12, 11), (-10, 6.5)], [(-10, 6.5), (-5, 8.6), (-1, 7), (-0.8, 2), (-1.6, -5)]))[of]
    shape, (_, _, cuts, _) = haft.outline(*blades)
    haft.head(shape, cuts, along=((2, -5), (-4, 13)), ground=2.2, tone=4, flakes=[(0, -3, -1), (1, 3, 1), (-1, 5, -1), (1, 8, 1), (-2, 10, 0), (-4, 12, 1), (-6, 9, -1), (-8, 11, 0)])
    if of == "wooden":
        haft.tied()
    elif of == "stone":
        haft.crossed(3)
    elif of == "copper":
        haft.tied(ramp=matter.LEATHER, name="thong")
    elif of == "iron":
        haft.riveted((-0.8, -0.5))
    else:
        haft.ringed(0.86, 6, 3.4, "boss")
    return haft.fitted()


def sword(of):
    """A blade that runs up, a guard across it, a grip and what keeps the hand from sliding off it."""
    haft = Haft(of, foot=(3.4, 28.6), top=(9.6, 22.4), eye=1, bend=0, widths=(3.4, 3.4))
    canvas = haft.canvas
    long, widths = dict(wooden=(26, [5, 5, 5, 5, 3.4]), stone=(26, [5, 6, 6.6, 5.6, 1]), copper=(25, [4, 4.4, 5.6, 6, 4.4, 1]), iron=(29, [5, 5, 5, 5, 4.6, 1]),
                        golden=(28, [4, 4, 4.4, 5, 5, 1]))[of]
    grain = Limb(haft.to((1, 0), (long, 0)), widths).drawn(canvas)
    blade = canvas.layer("blade", haft.metal)
    if of == "wooden":
        matter.carved(blade, grain)
    elif of == "stone":
        matter.knapped(blade, grain.shape, [(*haft.to((u, 1.4 if u % 2 else -1.4))[0], light) for u, light in ((3, 1), (6, -1), (9, 1), (10, -1), (13, 0), (14, -1), (17, 1), (18, 0), (21, 1), (24, -1))])
    else:
        matter.blade(blade, grain, sides=(7, 5, 4) if of == "iron" else (6, 4, 3), flat=dict(copper=0.0, iron=0.3, golden=0.2)[of])
    guards = dict(wooden=([(1, -6), (1, 6)], [3.6, 3.6]), stone=([(1, -4), (1, 4)], [3.4, 3.4]), copper=([(0, -5.4), (1.4, 0), (0, 5.4)], [3, 4.4, 3]),
                  iron=([(1.6, -7), (1, 0), (1.6, 7)], [4, 3.4, 4]), golden=([(4.4, -7.4), (1.4, -4.6), (0.6, 0), (1.4, 4.6), (4.4, 7.4)], [2.4, 3.2, 4.6, 3.2, 2.4]))[of]
    guard = Limb(haft.to(*guards[0]), guards[1], sawn=of != "golden").drawn(canvas)
    layer = canvas.layer("guard", haft.wood if of == "stone" else haft.metal)
    if of == "wooden":
        matter.carved(layer, guard)
    elif of == "stone":
        matter.wood(layer, guard)
    else:
        layer.paint(guard.shape, banded(rounded(guard), (0.0, 0.5, 0.8), first=2)).outlined()
    ramp = matter.CORD if of in ("wooden", "stone") else matter.LEATHER
    matter.corded(canvas.layer("grip", ramp), Limb([haft.limb.at(0.12), haft.limb.at(0.92)], (4, 4), sawn=True).drawn(canvas))
    if of != "stone":
        x, y = np.round(haft.limb.at(0)).astype(int)
        canvas.layer("pommel", haft.metal).letters({"wooden": ".ab.\nabcd\nbcdd\n.dd.", "copper": ".ab.\nabcd\nbcdd\n.dd."}.get(of, ".abb.\nagabd\nbabcd\nbbcdd\n.ddd."), dict(a=5, b=3, c=2, d=0, g=7), (x - 2, y - 1))
    return canvas


def hammer(of="wooden"):
    """A mallet: a short log, its cut end towards us, two cords that keep it from splitting."""
    haft = Haft(of, eye=0.8, bend=0)
    canvas = haft.canvas
    grain = Limb(haft.to((0, -8.4), (0, 7)), (9, 10, 9.4), sawn=True).drawn(canvas)
    log = matter.carved(canvas.layer("head", haft.metal), grain)
    log.paint(grain.shape.shrunk(), banded(rounded(grain), (-0.1, 0.35, 0.75), first=2))
    lane = np.round(grain.across * grain.half)
    log.shift(grain.shape.shrunk() & canvas.where((lane % 2 == 0) & ((grain.far + 5 * lane) % 9 < 4)), -1)
    for far in (3, 9.6):
        band = grain.shape & canvas.where((grain.far >= far) & (grain.far < far + 1.5))
        canvas.layer(f"cord {far}", matter.CORD).paint(band, banded(rounded(grain), (-0.1, 0.35, 0.75), first=1)).paint(band & grain.shape.rim(), 0)
    x, y = haft.to((0, 7))[0]
    face = canvas.oval(x, y, 6.4, 9.6, turn=45)
    rings = canvas.layer("face", haft.metal).paint(face, 6)
    rings.paint(canvas.oval(x, y, 3, 5, turn=45).rim(), 4).paint(face.rim(), 2).paint(face.edge(-1, 0) | face.edge(0, -1), 1)
    return canvas


THREE = (Excuse("excessive_palette", "wood, a binding and a head: three matters, each with its own tones", most=24),)
SHAPES = {"axe": axe, "pickaxe": pickaxe, "shovel": shovel, "hoe": hoe, "sword": sword}
PICTURES = {f"study_{of}_{name}": of_parts(lambda make=make, of=of: make(of), beside=among(*(f"{of}_{other}" for other in SHAPES if other != name), "wooden_hammer"),
                                           excused=THREE) for of in MATTERS for name, make in SHAPES.items()} | {"study_wooden_hammer": of_parts(hammer, beside=among("wooden_axe", "wooden_pickaxe", "stone_axe", "stick"), excused=THREE)}
