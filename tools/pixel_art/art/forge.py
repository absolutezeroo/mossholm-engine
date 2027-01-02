"""The tools and the swords drawn by parts, each matter built and lit its own way and not one shape in five colours: wood is carved and tied, stone is struck and
lashed crosswise, copper is cast and bound in leather, iron is forged, ground and riveted, gold is thin, curled and ringed.

Metal: few planes, each of one tone; its glint lies right against a dark one; its shadows are warm and its lights cold. Wood: no glint, one long grain. Stone:
three or four facets. The edge of a thing is dark away from the light and takes its own colour towards it, and what lies on something throws its shadow there.

Places on a head are (along the handle towards its top, out to its left) from the eye, in pixels."""
import numpy as np

from drawing import tidy
from drawing.canvas import Canvas
from drawing.paths import Limb, smooth, traced
from drawing.shape import far_from
from picture import ITEMS, among, of_parts
from rules import Excuse

SHAFT = ("#211015", "#43221f", "#673a28", "#8c5731", "#b17d45")
RAW = ("#20140f", "#3f2a1b", "#614426", "#836133", "#a68448")
LEATHER = ("#1f0f16", "#3f1f20", "#633329", "#8a5037", "#b47c54")
CORD = ("#2b1d1b", "#5f4a35", "#94794e", "#c4ab74", "#e9d8a6")
# Seven tones a matter: two for the edge, the shade, the plain, the light, the shine, the glint.
HEADS = {
    "wooden": ("#2d1713", "#54301f", "#7b4f2c", "#a0703a", "#c0914e", "#dbb36e", "#f0d79a"),
    "stone": ("#1b1a23", "#35353f", "#54555e", "#75777c", "#989a98", "#babab0", "#dcdacb"),
    "copper": ("#2c0f1a", "#5c2223", "#93402c", "#c4633c", "#e38c57", "#f6b988", "#ffe8c8"),
    "iron": ("#1c1722", "#3b3743", "#5c5e6b", "#818d9a", "#abbcc6", "#d6e4e8", "#fbffff"),
    "golden": ("#3a1a14", "#70401a", "#a96a1c", "#dc9a26", "#f6c744", "#fde68a", "#fffce2"),
}
UP = np.array((1, -1)) / np.sqrt(2)
OUT = np.array((-1, -1)) / np.sqrt(2)


def edged(layer, lit=2, dark=0):
    """Its edge: dark away from the light, a tone of its own towards it."""
    shape = layer.shape
    return layer.paint(shape.edge(-1, 0) | shape.edge(0, -1), lit).paint(shape.edge(1, 0) | shape.edge(0, 1), dark)


class Piece(Canvas):
    def __init__(self, of, eye):
        super().__init__(32)
        self.of, self.ramp, self.eye = of, HEADS[of], np.array(eye, float)
        self.u = (self.x - eye[0]) * UP[0] + (self.y - eye[1]) * UP[1]
        self.v = (self.x - eye[0]) * OUT[0] + (self.y - eye[1]) * OUT[1]

    def to(self, *places):
        return [tuple(self.eye + UP * u + OUT * v) for u, v in places]

    def spot(self, u, v):
        return tuple(int(k) for k in np.round(self.to((u, v))[0]))

    def area(self, *lines):
        """A shape from its lines, each a curve, and the pixels along each."""
        curves = [smooth(self.to(*line)) for line in lines]
        return self.polygon(*(tuple(p) for p in np.concatenate(curves)[::2])).trimmed(), [self.pixels(*traced(curve)) for curve in curves]

    def strip(self, *places, wide, sawn=True):
        return Limb(self.to(*places), wide, sawn=sawn).drawn(self)

    def handle(self, bend=0.0, top=(25.4, 7.6), foot=(4.5, 28.5)):
        """Three long tones and a dark edge: wood says itself by length, not by marks."""
        foot, top = np.array(foot, float), np.array(top, float)
        self.limb = Limb([foot, foot + (top - foot) * 0.34 - OUT * bend * 0.4, foot + (top - foot) * 0.64 - OUT * bend, top], [4.2, 3.8, 3.8, 4.2], sawn=True)
        raw = self.of in ("wooden", "stone")
        grain = self.limb.drawn(self)
        layer = self.layer("handle", RAW if raw else SHAFT).paint(grain.shape, np.select([grain.across < -0.35, grain.across < 0.3], (4, 3), 2))
        edged(layer)
        if raw:
            # A knot where a twig was cut, and nothing else: it is a stick.
            x, y = np.round(self.limb.at(0.3)).astype(int)
            layer.letters("22\n21", {"2": 2, "1": 1}, (x - 1, y - 1))
        return self

    def grip(self, end=0.33, turn=4.25, foot=0.0, wide=4.8, ramp=LEATHER):
        """A strap: each turn a clean lozenge, dark where the next one covers it."""
        grain = Limb([self.limb.at(t) for t in np.linspace(foot, end, 4)], [wide + 0.2, wide - 0.2, wide - 0.2, wide], sawn=True).drawn(self)
        at = (grain.far + 0.35 * grain.across * grain.half) % turn
        layer = self.layer("grip", ramp).paint(grain.shape, np.select([at < 1.1, grain.across < 0.1], (1, 3), 2))
        layer.paint(grain.shape & self.where((at > 1.8) & (at < turn - 0.85) & (grain.across < -0.2)), 4)
        edge = grain.shape.edge(-1, 0) | grain.shape.edge(0, -1)
        layer.paint(grain.shape.edge(1, 0) | grain.shape.edge(0, 1), 0).paint(edge & self.where(at < 1.1), 1)
        return self.shaded_by("grip", by=-1)

    def bound(self, low=-2.9, high=2.9, wide=5.2, ramp=CORD, name="cord"):
        """Turns side by side straight across the handle."""
        grain = self.strip((low, 0), (high, 0), wide=(wide, wide))
        gap = (grain.far + 0.1) % 2.83 < 1.3
        layer = self.layer(name, ramp).paint(grain.shape, np.where(gap, 1, np.where(grain.across < 0.15, 4, 3)))
        layer.paint(grain.shape.edge(1, 0) | grain.shape.edge(0, 1), 0)
        return self.shaded_by(name)

    def crossed(self, size=3.3):
        """Two thongs crosswise, as a stone is held that has no hole."""
        layer = self.layer("cord", CORD)
        for ends in (((-size, -size), (size, size)), ((-size, size), (size, -size))):
            grain = self.strip(*ends, wide=(2.1, 2.1))
            layer.paint(grain.shape, 3)
            layer.paint((grain.shape.edge(1, 0) | grain.shape.edge(0, 1)) - grain.shape.edge(-1, 0), 1).paint(grain.shape & self.where(abs(grain.far - size * 1.414) < 1.2), 4)
        return self.shaded_by("cord")

    def rivet(self, u, v, name="head"):
        self[name].letters("gc\nca", dict(g=6, c=1, a=1), self.spot(u, v))

    def ringed(self, at, long=2.6, wide=5.6, name="ring"):
        """A ring of its metal round the handle: a light, a plain, a dark."""
        half = long / 2 / self.limb.long
        grain = Limb([self.limb.at(at - half), self.limb.at(at + half)], (wide, wide), sawn=True).drawn(self)
        layer = self.layer(name, self.ramp).paint(grain.shape, np.select([grain.across < -0.3, grain.across < 0.25], (5, 3), 2))
        layer.paint(grain.shape.edge(1, 0) | grain.shape.edge(0, 1), 0)
        return self.shaded_by(name)

    def hafted(self):
        """What the hand holds, by matter."""
        if self.of == "copper":
            self.grip(0.24)
        elif self.of == "iron":
            self.grip()
        elif self.of == "golden":
            self.grip(0.3)
            self.ringed(0.31, name="collar")
            self.ringed(0.03, long=3.4, name="pommel")
        return self

    def done(self, layer):
        """The last pass of a hand: no crumb left, but the glints."""
        tidy.swept(layer, but=self.where(layer.tone >= 6))
        return layer

    def grained(self, shape, far, side, name="head", lit=None):
        """Carved wood: its light side and its dark one, parted along the grain, and a few long fibres."""
        layer = self.layer(name, self.ramp).paint(shape, np.where(lit if lit is not None else self.v > self.v[shape.mask].mean(), 4, 3))
        lane = np.round(side)
        layer.shift(shape.shrunk() & self.where((lane % 3 == 0) & ((far + 5 * lane) % 13 < 7.5)), -1)
        edged(layer)
        return self.done(layer)

    def struck(self, shape, facets, name="head", edge=None):
        """Struck stone: (u, v, tone) for each facet, large, its neighbour a tone or two apart."""
        away = np.stack([np.hypot(self.u - u, self.v - v) for u, v, _ in facets])
        layer = self.layer(name, self.ramp).paint(shape, np.array([tone for *_, tone in facets])[away.argmin(0)])
        edged(layer)
        if edge:
            layer.paint(edge & shape, 5)
        return self.done(layer)

    def plate(self, shape, cut, upper, name="head", ground=3.1, hollow=True):
        """A head of metal that cuts: `upper`, where its flat faces the light; `cut`, the line of its edge."""
        layer, inner, away = self.layer(name, self.ramp).paint(shape, 3), shape.shrunk(), far_from(cut)
        edged(layer)
        layer.paint(inner & self.where(upper), 4)
        if self.of == "copper":
            # Cast: no line and no bevel; a belly, and a thin edge hammered out of it.
            deep = shape.deep()
            layer.paint(inner & self.where((deep > 2.1) & upper), 5)
        else:
            layer.paint(inner & self.where((away >= ground) & (away < ground + 1.1)), 2 if hollow else 3)
            layer.paint(shape & self.where(away < ground), 5).paint(shape & self.where((away < ground) & ~upper), 4)
        layer.paint((shape.edge(1, 0) | shape.edge(0, 1)) & self.where(away >= 1.2), 0)
        layer.paint(shape & self.where(away < 1.2), 6 if self.of != "copper" else 5)
        return self.done(layer)


def axe(of):
    piece = Piece(of, (21.0, 12.0) if of != "golden" else (18.6, 14.4))
    piece.handle(bend=dict(wooden=0, stone=0, copper=0.5, iron=0.9, golden=0)[of])
    u, v = piece.u, piece.v
    if of == "wooden":
        shape, _ = piece.area([(3.2, -4.6), (3.2, 2), (5.4, 11.6)], [(5.4, 11.6), (-0.4, 13.4), (-7, 11.8)], [(-7, 11.8), (-3.4, 2.6), (-3.2, -4.6)])
        piece.grained(shape, v, u, lit=u > -0.4)
        piece.bound()
    elif of == "stone":
        shape, (_, cut, _) = piece.area([(2.4, -4.8), (3.4, 1), (5.4, 9.6)], [(5.4, 9.6), (1.4, 14), (-4, 13), (-7.6, 9.4)], [(-7.6, 9.4), (-4.2, 3.4), (-2.6, -4.8)])
        piece.struck(shape, [(0, -4, 2), (3, 3, 4), (-3, 4, 2), (3, 9.5, 5), (-1, 8, 4), (-5, 9, 3)], edge=piece.where(far_from(cut) < 1.2))
        piece.crossed()
    elif of == "copper":
        shape, (_, cut, _) = piece.area([(2.6, -4.6), (2.4, 3), (3.2, 7), (7, 10.4)], [(7, 10.4), (0, 14), (-8, 11.2)], [(-8, 11.2), (-3.6, 7.4), (-2.4, 3), (-2.6, -4.6)])
        piece.plate(shape, cut, u > -0.6)
        piece.bound(ramp=LEATHER, name="thong")
    elif of == "iron":
        shape, (_, cut, *_) = piece.area([(3.2, -4.2), (3, 2), (4, 6), (6.4, 9.6)], [(6.4, 9.6), (0.5, 14.4), (-5, 14.2), (-10, 11.4)], [(-10, 11.4), (-7.4, 7.4), (-3.6, 4.4), (-3.2, -4.2)])
        head = piece.plate(shape, cut, u > 0.4)
        head.paint(shape.shrunk() & piece.where(v < -1.5), 2)
        piece.rivet(0, -0.4)
        piece.shaded_by("head")
    else:
        for name, sign in (("left", 1), ("right", -1)):
            shape, (_, cut, _) = piece.area([(2, 0), (2.4, 4 * sign), (6.4, 8.4 * sign)], [(6.4, 8.4 * sign), (0, 12.6 * sign), (-6.4, 8.4 * sign)], [(-6.4, 8.4 * sign), (-2.4, 4 * sign), (-2, 0)])
            piece.plate(shape, cut, (u > 0) if sign > 0 else (u > 2), name=name, ground=2.6)
        piece.shaded_by("left").shaded_by("right")
        piece.ringed(0.69, 5, 6.4, "boss")
    return piece.hafted()


def pickaxe(of):
    piece = Piece(of, (21.2, 10.8)).handle(top=(25.5, 6.5))
    arms = dict(wooden=((-3, 12.2), (1, 6.4), (2, 0), (1, -6.4), (-3, -12.2), (3.6, 5, 6, 5, 3.6)), stone=((-3.6, 12.8), (0.8, 7), (1.6, 0), (0.8, -7), (-3.6, -12.8), (3, 5.8, 6.6, 5.8, 3)),
                copper=((-4.6, 12.2), (0.4, 7.2), (1.8, 0), (0.4, -7.2), (-4.6, -12.2), (2, 5.2, 5.8, 5.2, 2)), iron=((-5, 12.8), (0.4, 7.6), (2.4, 0), (0.4, -7.6), (-5, -12.8), (1.4, 5.4, 6.4, 5.4, 1.4)),
                golden=((-8, 11.4), (-1.4, 8.4), (2, 0), (-1.4, -8.4), (-8, -11.4), (1.2, 4.8, 5.6, 4.8, 1.2)))[of]
    limb = Limb(piece.to(*arms[:-1]), arms[-1], sawn=of == "wooden")
    grain = limb.drawn(piece)
    shape, left = grain.shape, grain.far < limb.long / 2
    ends = np.minimum(grain.far, limb.long - grain.far)
    lit, away = shape.edge(-1, 0) | shape.edge(0, -1), shape.edge(1, 0) | shape.edge(0, 1)
    if of == "wooden":
        piece.grained(shape, grain.far, grain.across * grain.half, lit=np.where(left, grain.across < 0.3, grain.across > 0.3))
        piece.bound()
    elif of == "stone":
        piece.struck(shape, [(-1, 11, 5), (1.6, 7, 4), (-1.4, 5, 2), (1, 0, 3), (2, -6, 2), (-1.4, -6, 4), (-2, -11, 3)])
        piece.crossed()
    else:
        # The arm that faces the light shows its back, the other one its side: one tone each, and a darker one below.
        head = piece.layer("head", piece.ramp).paint(shape, np.where(left, np.where(grain.across < 0.3, 4, 3), np.where(grain.across > 0.1, 3, 2)))
        head.paint(lit & piece.where(left), 5).paint(lit - piece.where(left), 4)
        # It thins to its points without a break: one tone paler where it was ground, and the dark edge runs under it nearly to the end.
        head.shift(shape & piece.where(ends < 4.5), 1).paint(away & piece.where(ends >= 1.4), 0)
        piece.done(head)
        if of == "copper":
            piece.bound(high=3.4, ramp=LEATHER, name="thong")
        elif of == "iron":
            socket = piece.strip((-2.6, 0), (4.8, 0), wide=(6.4, 6))
            edged(piece.layer("socket", piece.ramp).paint(socket.shape, np.where(socket.across < 0.1, 4, 2)), lit=5)
            piece.rivet(0.8, 0.5, "socket")
            piece.shaded_by("socket").shaded_by("head")
        else:
            piece.shaded_by("head")
            piece.ringed(0.85, 5, 6.4, "boss")
    return piece.hafted()


def shovel(of):
    """A plate seen from its back: a fold down its middle, the side towards the light and the other."""
    piece = Piece(of, (17.6, 15.4)).handle(top=(22, 11))
    u, v = piece.u, piece.v
    # Its shoulder, its side, the line that digs, and the same back.
    shoulder, side, point = dict(wooden=((0.4, 2), (1, 5.4), [(12.6, 5), (14.4, 2.6), (14.8, 0)]), stone=((-0.6, 2), (1.2, 5.2), [(8, 5.4), (12.6, 3.6), (15.4, -0.4)]),
                                 copper=((0, 2), (1.2, 5.8), [(8, 5.6), (12.6, 3.2), (15.2, 0)]), iron=((1.4, 1), (1.2, 5.8), [(8.8, 5.6), (13, 3.2), (16.4, 0)]),
                                 golden=((1.6, 1), (-0.4, 4.8), [(7, 5.8), (12, 3.2), (16.4, 0)]))[of]
    shape, (_, _, cut, *_) = piece.area([shoulder, side], [side, point[0]], [*point, *((a, -b) for a, b in point[-2::-1])], [(point[0][0], -point[0][1]), (side[0], -side[1])],
                                        [(side[0], -side[1]), (shoulder[0], -shoulder[1])])
    tip, inner = shape & piece.where(far_from(cut) < 1.2), shape.shrunk()
    if of == "wooden":
        piece.grained(shape, u, v, lit=v > 0.4)
        return piece.bound(-3.4, 1.6, 5)
    if of == "stone":
        piece.struck(shape, [(1, 2, 3), (1.6, -3, 2), (6, 3.6, 4), (6, -2, 3), (11, 2, 5), (11, -3, 2)], edge=tip & shape.edge(0, -1))
        return piece.bound(-3.4, 1.6, 5)
    head = piece.layer("head", piece.ramp).paint(shape, np.where(v > 0, 4, 3))
    edged(head)
    fold = inner & piece.where((abs(v) < 0.5) & (u < 11))
    if of == "copper":
        head.paint(inner & piece.oval(*piece.to((8, 3))[0], 2.6, 7.6, turn=45), 5)
    else:
        # The fold that stiffens it: its light against its dark, and the two sides of the plate apart.
        head.paint(fold, 5).paint(fold.moved(1, 0) & inner - fold, 2)
    head.paint(tip, 5 if of == "copper" else 6).paint(tip & piece.where(v < -0.6), 4 if of == "copper" else 5)
    piece.done(head)
    if of == "copper":
        piece.bound(-3.4, 1.6, 5, ramp=LEATHER, name="thong")
    else:
        socket = piece.strip((-4.2, 0), (1.8, 0), wide=(4.6, 4.2))
        edged(piece.layer("socket", piece.ramp).paint(socket.shape, np.where(socket.across < 0.1, 4, 2)), lit=3)
        piece.shaded_by("socket", by=-1).shaded_by("head")
    return piece.hafted()


def hoe(of):
    """A neck that goes out from the handle and a blade that hangs from it, back towards the hand: that bend is what parts it from an axe."""
    piece = Piece(of, (22.4, 10.2)).handle()
    u, v = piece.u, piece.v
    blades = dict(
        wooden=([(2.6, -4.4), (2.8, 4), (2.4, 10), (-0.6, 14)], [(-0.6, 14), (-9.6, 14.6)], [(-9.6, 14.6), (-10.2, 9)], [(-10.2, 9), (-4, 8), (-2, 3), (-2.2, -4.4)]),
        stone=([(2.4, -4.6), (3, 3), (2.8, 9.6), (-0.4, 14)], [(-0.4, 14), (-6, 15), (-10.4, 13.4)], [(-10.4, 13.4), (-10.8, 8.4)], [(-10.8, 8.4), (-4.4, 7.6), (-2.2, 3), (-2.2, -4.6)]),
        copper=([(1.9, -4.6), (2.4, 3), (2.2, 9.6), (-1.4, 13.4)], [(-1.4, 13.4), (-5, 14), (-9.6, 15)], [(-9.6, 15), (-11.4, 11.4), (-10.6, 7.2)], [(-10.6, 7.2), (-5, 8.4), (-1.6, 6), (-1.5, 2), (-1.8, -4.6)]),
        iron=([(2.6, -4), (2.4, 3), (2.6, 9), (-0.4, 13.2)], [(-0.4, 13.2), (-5, 14), (-10.8, 15.4)], [(-10.8, 15.4), (-11.8, 6.4)], [(-11.8, 6.4), (-5, 8.4), (-1.6, 6.8), (-1.3, 3), (-2.6, -4)]),
        golden=([(1.8, -4.6), (2.8, 3), (2.2, 10), (-1.4, 13.8)], [(-1.4, 13.8), (-5.6, 14.6), (-10, 16)], [(-10, 16), (-12.8, 11.6), (-10.8, 6.6)], [(-10.8, 6.6), (-5.4, 8.8), (-1.3, 7), (-1.2, 2), (-1.8, -4.6)]))[of]
    shape, (_, _, cut, _) = piece.area(*blades)
    if of == "wooden":
        piece.grained(shape, v - u * 0.6, u + v * 0.4, lit=(u > 0.6) | (v > 11.4))
        piece.bound()
    elif of == "stone":
        piece.struck(shape, [(0, -3, 2), (0.4, 4, 4), (0, 10, 5), (-3, 9, 2), (-5, 13, 4), (-9, 11, 3)], edge=piece.where(far_from(cut) < 1.2))
        piece.crossed(3)
    else:
        head = piece.plate(shape, cut, (u > 0.6) | (v > 11.8), ground=3.4)
        if of == "copper":
            piece.bound(ramp=LEATHER, name="thong")
        elif of == "iron":
            head.paint(shape.shrunk() & piece.where(v < -1.6), 2)
            piece.rivet(0, 0)
            piece.shaded_by("head")
        else:
            piece.shaded_by("head")
            piece.ringed(0.85, 4.4, 6.2, "boss")
    return piece.hafted()


def sword(of):
    """A blade that runs up, a guard across it, a grip and what keeps the hand from sliding off it."""
    piece = Piece(of, (9.5, 22.5)).handle(foot=(3.4, 28.6), top=(9.6, 22.4))
    long, widths = dict(wooden=(27, (5.4, 5.4, 5.4, 5.2, 3.6)), stone=(26.6, (5, 6.4, 7, 5.8, 1.4)), copper=(27, (4.4, 4.8, 6.2, 6.6, 4.8, 1)), iron=(28.6, (6, 6, 5.8, 5.4, 5, 1)),
                        golden=(28.4, (4.6, 4.6, 5, 5.6, 5.6, 1)))[of]
    grain = piece.strip((1, 0), (long, 0), wide=widths, sawn=False)
    shape, side, tip = grain.shape, grain.across * grain.half, long - 1 - grain.far
    edge, away = shape.edge(-1, 0) | shape.edge(0, -1), shape.edge(1, 0) | shape.edge(0, 1)
    if of == "wooden":
        piece.grained(shape, grain.far, side, name="blade", lit=side < 0.2)
    elif of == "stone":
        piece.struck(shape, [(2, 1.6, 3), (3, -1.6, 2), (8, 1.8, 5), (8.6, -1.6, 3), (13, 1.8, 4), (14, -1.8, 2), (18, 1.6, 5), (19.4, -1.4, 3), (24, 1, 4)], name="blade")
    else:
        blade = piece.layer("blade", piece.ramp)
        far = grain.far + side
        if of == "copper":
            blade.paint(shape, np.where(side < 0.2, 4, 3)).paint(shape & piece.where((side < -0.4) & (grain.far > 9) & (grain.far < 20)), 5)
        else:
            blade.paint(shape, np.select([side < -0.6, side < 0.6], (5, 2), 3) if of == "iron" else np.where(side < 0, 4, 3))
            # Glints cross it aslant, and the face away from the light answers.
            for low, high in ((7, 10), (12, 13.2), (19, 21)):
                band = shape & piece.where((far >= low) & (far < high))
                blade.paint(band & piece.where(side < (-0.6 if of == "iron" else 0)), 6 if of == "iron" else 5).paint(band & piece.where(side >= 0.6), 4)
            blade.paint(shape & piece.where((tip < 4.6) & (side < 0.6)), 5)
        blade.paint(edge, 4 if of == "iron" else 5).paint(away & piece.where(tip > 1), 0)
        piece.done(blade)
    guards = dict(wooden=((1, 6), (1, -6), (3.8, 3.8)), stone=((1, 4.4), (1, -4.4), (3.6, 3.6)), copper=((-0.2, 5.8), (1.6, 0), (-0.2, -5.8), (3.4, 4.6, 3.4)),
                  iron=((2.6, 7.4), (0.9, 3), (0.9, -3), (2.6, -7.4), (3.8, 3.2, 3.2, 3.8)), golden=((5, 7.4), (1.6, 5), (0.7, 0), (1.6, -5), (5, -7.4), (2.4, 3.4, 4.8, 3.4, 2.4)))[of]
    guard = piece.strip(*guards[:-1], wide=guards[-1], sawn=of != "golden")
    # The stone's is a piece of its handle's wood.
    bar = piece.layer("guard", RAW if of == "stone" else piece.ramp).paint(guard.shape, np.where(guard.across > 0, 4, 3))
    edged(bar)
    if of not in ("wooden", "stone"):
        bar.paint(guard.shape.shrunk() & piece.where(guard.far < 2.6), 5)
    piece.done(bar)
    piece.grip(0.9, 2.83, foot=0.14, wide=3.8, ramp=CORD if of in ("wooden", "stone") else LEATHER)
    if of != "stone":
        small = of in ("wooden", "copper")
        rows, at = (".cc.\ncedb\ncdba\n.aa.", (2, 27)) if small else (".cc..\ncgec.\ncedca\n.cdba\n..aa.", (1, 26))
        piece.layer("pommel", piece.ramp).letters(rows, dict(a=0, b=1, c=2, d=3, e=4, g=6), at)
        piece.shaded_by("pommel", by=-1)
    return piece.shaded_by("guard")


def hammer(of="wooden"):
    """A mallet: a short log, its cut end towards us, two cords that keep it from splitting."""
    piece = Piece(of, (20.6, 12.4)).handle()
    grain = piece.strip((0, 7), (0, -8.4), wide=(9.6, 10.2, 9.2))
    log = piece.layer("head", piece.ramp).paint(grain.shape, np.select([grain.across < -0.35, grain.across < 0.4], (4, 3), 2))
    lane = np.round(grain.across * grain.half)
    log.shift(grain.shape.shrunk() & piece.where((lane % 3 == 0) & ((grain.far + 5 * lane) % 11 < 6)), -1)
    edged(log)
    piece.done(log)
    for k, far in enumerate((4.2, 11.4)):
        band = grain.shape & piece.where((grain.far >= far) & (grain.far < far + 1.6))
        piece.layer(f"cord {k}", CORD).paint(band, np.select([grain.across < -0.35, grain.across < 0.4], (4, 3), 2)).paint(band & grain.shape.edge(0, 1) | band & grain.shape.edge(1, 0), 0)
        piece.shaded_by(f"cord {k}", by=-1)
    x, y = piece.to((0, 7))[0]
    face = piece.oval(x, y, 6.6, 9.8, turn=45)
    end = piece.layer("face", piece.ramp).paint(face, 5)
    end.paint(piece.oval(x, y, 3.2, 5.4, turn=45).rim(), 3).paint(face.edge(1, 0) | face.edge(0, 1), 2).paint(face.edge(-1, 0) | face.edge(0, -1), 1)
    return piece.shaded_by("head")


THREE = (Excuse("excessive_palette", "wood, a binding and a head: three matters, each with its own tones", most=17),)
# Those that show every tone of all three.
FULL = {"copper_pickaxe", "iron_axe", "iron_pickaxe", "iron_hoe", "golden_pickaxe"}
SHAPES = {"axe": axe, "pickaxe": pickaxe, "shovel": shovel, "hoe": hoe, "sword": sword}
PICTURES = {f"{of}_{name}": of_parts(lambda make=make, of=of: make(of), f"{ITEMS}{of}_{name}.png", excused=THREE if f"{of}_{name}" in FULL else (),
                                    beside=among(*(f"{of}_{other}" for other in SHAPES if other != name), "wooden_hammer")) for of in HEADS for name, make in SHAPES.items()} | {
    "wooden_hammer": of_parts(hammer, ITEMS + "wooden_hammer.png", beside=among("wooden_axe", "wooden_pickaxe", "stone_axe", "stick"))}
