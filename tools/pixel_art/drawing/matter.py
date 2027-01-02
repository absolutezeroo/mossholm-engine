"""What a part is made of: its ramp, how the light lies on it, and the marks that tell it from another matter of the same colour. Each takes a layer and the
`Grain` of a part, so that its marks run the way the part goes, whatever its shape."""
import numpy as np

from .light import banded, rounded
from .paths import Limb

HORN = ("#2a1d13", "#4d3826", "#6e563c", "#8c7050", "#a98b66", "#c5aa82", "#dfcca8", "#f5ecd8")


def to_tip(grain, limb):
    """How far each pixel is from the nearest free end, in pixels; where another limb leaves an end, it is not one."""
    left = np.full(grain.far.shape, np.inf)
    for number, one in enumerate(limb.limbs()):
        if not any(np.hypot(*(fork.curve[0] - one.curve[-1])) < 3 for fork in one.forks):
            left = np.where(grain.limb == number, one.long - grain.far, left)
    return left


def horn(layer, limb, grain, burr=6.5, worn=5.0, pearls=0):
    """Antler: round, furrowed along by the veins that fed it, a ring of pearls where it left the skull, and polished to its points by the bark it was rubbed on.
    `burr`: how wide the ring is, 0 for none; `worn`: how far from a point it is pale; `pearls`: how many on the beam, as an old or a wild one has."""
    sheet, shape = layer.sheet, grain.shape
    layer.paint(shape, banded(rounded(grain, 0.92), (-0.38, 0.1, 0.5, 0.82), first=2))
    furrow = (abs(grain.across - 0.3) < 0.3) & (grain.half >= 1.9) & ((grain.far + 3.0 * grain.limb) % 8 < 4.8) & (grain.along < 0.85)
    layer.shift(sheet.where(furrow) & shape.shrunk(), -1)
    left = to_tip(grain, limb)
    polished, point = shape & sheet.where(left < worn), shape & sheet.where(left < worn * 0.62)
    layer.shift(polished, 1)
    whole = shape
    if burr:
        foot, way = limb.at(0.0), limb.way(0.02)
        middle, side = foot + 1.5 * way, np.array((way[1], -way[0])) * burr / 2
        ring = Limb([tuple(middle + side), tuple(middle - side)], [3.6, 4.2, 3.6], sawn=True).drawn(sheet)
        layer.shift(ring.shape.halo() & shape & sheet.where(grain.far > 1.5), -1)
        layer.paint(ring.shape, np.select([ring.far % 3 < 1.5, ring.far % 3 < 2.3], (5, 3), 2))
        # Nothing of the beam goes past it.
        layer.clear(shape & sheet.where((grain.limb == 0) & (grain.far < 0.5)) - ring.shape)
        whole = layer.shape
    layer.outlined(but=point)
    away = shape.edge(1, 0) | shape.edge(0, 1)
    layer.paint(point, 6).paint(point & sheet.where(left < worn * 0.35), 7).paint(point & away & sheet.where(left > 1.2), 4)
    beam = shape.shrunk().mask & (grain.limb == 0) & (grain.half > 2.2) & (grain.across < 0.35)
    for y, x in [(y, x) for y, x in np.argwhere(beam) if (5 * x + 3 * y) % 11 == 0][:pearls]:
        layer.paint(sheet.pixels((x, y)), 6).paint(sheet.pixels((x + 1, y + 1)) & shape.shrunk(), 1)
    return whole


DARK_WOOD = ("#1a100a", "#2e1d12", "#43291a", "#573722", "#6b462c", "#82583a")
LEATHER = ("#23130c", "#452716", "#66391f", "#85502d", "#a56c40", "#c48c5a")
STEEL = ("#14171c", "#2c323a", "#47505b", "#66717d", "#8794a0", "#abb7c1", "#d3dce2", "#ffffff")


def wood(layer, grain):
    """A handle: a lit side, a dark one, and fibres that run along it in strokes of their own length, never in step from one lane to the next."""
    sheet, shape = layer.sheet, grain.shape
    layer.paint(shape, banded(rounded(grain), (0.05, 0.62), first=2))
    lane = np.round(grain.across * grain.half)
    layer.shift(sheet.where((grain.far + 5 * lane) % 9 < 2.6) & shape.shrunk(), -1)
    layer.shift(sheet.where((grain.far + 5 * lane + 4) % 13 < 2.2) & shape.shrunk(), 1)
    return layer.outlined()


def wrapped(layer, grain, turn=3.4, lean=0.9):
    """A strap wound round a handle: each turn lies aslant, pale on its upper edge and dark where the next one covers it. `turn`: pixels from one to the next;
    `lean`: how far it slants over half the width."""
    at = (grain.far + lean * grain.across * grain.half) % turn / turn
    layer.paint(grain.shape, banded(rounded(grain), (0.0, 0.6), first=2))
    layer.shift(layer.sheet.where(at < 0.3), -1).shift(layer.sheet.where(at > 0.72), 1)
    return layer.outlined()


def forged(layer, shape, edge=None, ground=3.0, tone=3):
    """A plate of metal beaten flat, and the edge ground on it. `edge`: the shape of the line that cuts; `ground`: how wide the bevel behind it is. The bevel is
    a plane of its own, pale, parted from the flat by a dark line: that, not a fade, is what says steel."""
    from .light import bevelled
    from .shape import far_from
    sheet = layer.sheet
    layer.paint(shape, banded(bevelled(shape, 2, 1.1), (0.2, 0.5, 0.75), first=tone - 1))
    if edge:
        away = far_from(edge)
        layer.paint(shape & sheet.where(away < ground), tone + 2)
        layer.paint(shape & sheet.where((away >= ground) & (away < ground + 1)), tone - 1)
    layer.outlined()
    if edge:
        layer.paint(edge & shape, tone + 3)
    return layer
