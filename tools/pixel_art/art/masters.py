"""Three pieces of iron carried as far as we can, before their manner goes to the others: an axe, a pickaxe, a sword.

Metal: few planes, each of one tone; its glint lies right against a dark one; its shadows are warm and its lights cold. Wood: no glint, one long grain. The edge
of a thing is dark away from the light and takes its own colour towards it. What lies on something throws a shadow on it."""
import numpy as np

from drawing import tidy
from drawing.canvas import Canvas
from drawing.paths import Limb, smooth, traced
from drawing.shape import far_from
from picture import among, of_parts
from rules import Excuse

STEEL = ("#1c1722", "#3b3743", "#5c5e6b", "#818d9a", "#abbcc6", "#d6e4e8", "#fbffff")
WOOD = ("#211015", "#43221f", "#673a28", "#8c5731", "#b17d45")
LEATHER = ("#1f0f16", "#3f1f20", "#633329", "#8a5037", "#b47c54")
UP = np.array((1, -1)) / np.sqrt(2)
OUT = np.array((-1, -1)) / np.sqrt(2)


class Piece(Canvas):
    def __init__(self, eye):
        super().__init__(32)
        self.eye = np.array(eye, float)

    def to(self, *places):
        return [tuple(self.eye + UP * u + OUT * v) for u, v in places]

    def area(self, *lines):
        curves = [smooth(self.to(*line)) for line in lines]
        return self.polygon(*(tuple(p) for p in np.concatenate(curves)[::2])).trimmed(), [self.pixels(*traced(c)) for c in curves]

    def handle(self, limb):
        """Three long tones and a dark edge, and one crack: wood says itself by length, not by marks."""
        grain = limb.drawn(self)
        layer = self.layer("handle", WOOD)
        layer.paint(grain.shape, np.select([grain.across < -0.35, grain.across < 0.3], (4, 3), 2))
        layer.paint(grain.shape.edge(-1, 0) | grain.shape.edge(0, -1), 2).paint(grain.shape.edge(1, 0) | grain.shape.edge(0, 1), 0)
        return layer

    def grip(self, limb, turn=4.25):
        """A strap: each turn a clean lozenge, dark where the next one covers it."""
        grain = limb.drawn(self)
        at = (grain.far + 0.35 * grain.across * grain.half) % turn
        layer = self.layer("grip", LEATHER).paint(grain.shape, np.select([at < 1.1, grain.across < 0.1], (1, 3), 2))
        layer.paint(grain.shape & self.where((at > 1.8) & (at < 3.4) & (grain.across < -0.2)), 4)
        return layer.paint(grain.shape.edge(1, 0) | grain.shape.edge(0, 1), 0).paint((grain.shape.edge(-1, 0) | grain.shape.edge(0, -1)) & self.where(at < 1.1), 1)


def outline(layer, lit=2, dark=0):
    shape = layer.shape
    return layer.paint(shape.edge(-1, 0) | shape.edge(0, -1), lit).paint(shape.edge(1, 0) | shape.edge(0, 1), dark)


def axe():
    canvas = Piece((21.0, 12.0))
    canvas.handle(Limb([(4.5, 28.5), (11.5, 22.3), (17.6, 15), (25.4, 7.6)], [4.4, 3.8, 3.8, 4.2], sawn=True))
    canvas.grip(Limb([(4.5, 28.5), (8, 25.6), (11.6, 22.3)], [5, 4.6, 4.8], sawn=True))
    shape, (_, cut, beard, _) = canvas.area([(3.2, -4.2), (3, 2), (4, 6), (6.4, 9.6)], [(6.4, 9.6), (0.5, 14.4), (-5, 14.2), (-10, 11.4)], [(-10, 11.4), (-7.4, 7.4), (-3.6, 4.4), (-3.2, -4.2)],
                                            [(-3.2, -4.2), (0, -4.8), (3.2, -4.2)])
    head = canvas.layer("head", STEEL).paint(shape, 3)
    away = far_from(cut)
    outline(head)
    # The flat of the cheek turns from the light as it goes down to the beard.
    u = (canvas.x - canvas.eye[0]) * UP[0] + (canvas.y - canvas.eye[1]) * UP[1]
    v = (canvas.x - canvas.eye[0]) * OUT[0] + (canvas.y - canvas.eye[1]) * OUT[1]
    inner = shape.shrunk()
    head.paint(inner & canvas.where(u > 0.4), 4).paint(inner & canvas.where(v < -1.5), 2)
    # The ground bevel, a hollow line behind it, and the line that cuts.
    head.paint(shape & canvas.where((away >= 3.1) & (away < 4.2)) & inner, 2)
    head.paint(shape & canvas.where(away < 3.1), 5).paint(shape & canvas.where((away < 3.1) & (u < -3.4)), 4)
    head.paint(shape & canvas.where(away < 1.2), 6)
    head.paint((shape.edge(1, 0) | shape.edge(0, 1)) & canvas.where(away >= 1.2), 0)
    tidy.swept(head, but=canvas.where(head.tone >= 6))
    x, y = np.round(canvas.to((0, -0.4))[0]).astype(int)
    head.letters("gc\nca", dict(g=6, c=1, a=1), (x, y))
    canvas.shaded_by("head", by=-2).shaded_by("grip", by=-1)
    return canvas


def pickaxe():
    canvas = Piece((21.2, 10.8))
    canvas.handle(Limb([(4.5, 28.5), (13, 19.4), (25.5, 6.5)], [4.4, 3.8, 4.2], sawn=True))
    canvas.grip(Limb([(4.5, 28.5), (8, 25.1), (11.4, 21.4)], [5, 4.6, 4.8], sawn=True))
    limb = Limb(canvas.to((-6.4, 13.4), (0.4, 8), (2.4, 0), (0.4, -8), (-6.4, -13.4)), [1, 4.6, 6, 4.6, 1])
    grain = limb.drawn(canvas)
    shape, left = grain.shape, canvas.where(grain.far < limb.long / 2)
    ends = np.minimum(grain.far, limb.long - grain.far)
    lit, away = shape.edge(-1, 0) | shape.edge(0, -1), shape.edge(1, 0) | shape.edge(0, 1)
    # The arm that faces the light shows its back, the other one its side: one tone each, and a darker one below.
    head = canvas.layer("head", STEEL).paint(shape, np.where(left.mask, np.where(grain.across < 0.3, 4, 3), np.where(grain.across > 0.1, 3, 2)))
    head.paint(lit & left, 5).paint(lit - left, 4).paint(away, 0)
    # Its points are ground to the bare metal, and the glint stops short on a dark tone.
    bare = canvas.where(ends < 5.6)
    head.paint(shape & bare - away, 6).paint((shape - lit - away) & canvas.where((ends >= 5.6) & (ends < 7)), 2).paint(shape & canvas.where(ends < 1.4), 6)
    tidy.swept(head, but=canvas.where(head.tone >= 6))
    socket = Limb(canvas.to((-2.6, 0), (4.8, 0)), (6.4, 6), sawn=True).drawn(canvas)
    plate = canvas.layer("socket", STEEL).paint(socket.shape, np.where(socket.across < 0.1, 4, 2))
    outline(plate, lit=5)
    x, y = np.round(canvas.to((0.8, 0.5))[0]).astype(int)
    plate.letters("gc\nca", dict(g=6, c=1, a=1), (x, y))
    canvas.shaded_by("socket", by=-2).shaded_by("head", by=-2).shaded_by("grip", by=-1)
    return canvas


def sword():
    canvas = Piece((9.5, 22.5))
    canvas.handle(Limb([(3.4, 28.6), (9.6, 22.4)], [3.4, 3.4], sawn=True))
    canvas.grip(Limb([(4.6, 27.4), (9.4, 22.6)], [3.8, 3.8], sawn=True), turn=2.83)
    grain = Limb(canvas.to((1, 0), (28.6, 0)), [6, 6, 5.8, 5.4, 5, 1]).drawn(canvas)
    blade = canvas.layer("blade", STEEL)
    side = grain.across * grain.half
    blade.paint(grain.shape, np.select([side < -0.6, side < 0.6], (5, 2), 3))
    # Two glints cross it aslant; the face away from the light answers with a dark one.
    far = grain.far + side
    for low, high in ((7, 10), (12, 13.2), (19, 21)):
        band = grain.shape & canvas.where((far >= low) & (far < high))
        blade.paint(band & canvas.where(side < -0.6), 6).paint(band & canvas.where(side >= 0.6), 4)
    blade.paint(grain.shape & canvas.where(grain.far > 23) & canvas.where(side < 0.6), 5)
    blade.paint(grain.shape.edge(-1, 0) | grain.shape.edge(0, -1), 4).paint((grain.shape.edge(1, 0) | grain.shape.edge(0, 1)) & canvas.where(grain.far < 26.6), 0)
    tidy.swept(blade, but=canvas.where(blade.tone >= 6))
    guard = Limb(canvas.to((2.6, 7.4), (0.9, 3), (0.9, -3), (2.6, -7.4)), [3.8, 3.2, 3.2, 3.8], sawn=True).drawn(canvas)
    bar = canvas.layer("guard", STEEL).paint(guard.shape, np.where(guard.across > 0, 4, 3))
    outline(bar)
    bar.paint(guard.shape.shrunk() & canvas.where(guard.far < 2.6), 5)
    tidy.swept(bar)
    canvas.layer("pommel", STEEL).letters(".cc..\ncgec.\ncedca\n.cdba\n..aa.", dict(a=0, b=1, c=2, d=3, e=4, g=6), (1, 26))
    canvas.shaded_by("guard", by=-2).shaded_by("pommel", by=-1)
    return canvas


THREE = (Excuse("excessive_palette", "wood, leather and steel: three matters, each with its own tones", most=18),)
MASTERS = {"iron_axe": axe, "iron_pickaxe": pickaxe, "iron_sword": sword}
PICTURES = {f"study_master_{name}": of_parts(make, beside=among("iron_axe", "iron_pickaxe", "iron_sword", "stone_axe", "iron_ingot"), excused=THREE) for name, make in MASTERS.items()}
