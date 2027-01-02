"""Bars of metal: each metal cast or forged its own way, in the colours its tools have (`forge.HEADS`)."""
import numpy as np

from art.forge import HEADS, edged
from drawing import tidy
from drawing.canvas import Canvas
from picture import ITEMS, among, of_parts

def bar(canvas, ramp, name, x=0.0, y=0.0, wide=17.0, deep=9.0, high=6.4, slope=2.2):
    """A cast bar seen from above its corner: its top, the long side that faces us, its end in the shade."""
    def at(a, b, c):
        # a along it (to the right and up), b across (to the right and down), c up.
        return 15.5 + x + (a - wide / 2) * 0.9 + (b - deep / 2) * 0.86, 17 + y - (a - wide / 2) * 0.45 + (b - deep / 2) * 0.5 - c
    foot = [at(0, 0, 0), at(0, deep, 0), at(wide, deep, 0), at(wide, 0, 0)]
    top = [at(slope, slope, high), at(slope, deep - slope, high), at(wide - slope, deep - slope, high), at(wide - slope, slope, high)]
    whole = canvas.polygon(foot[0], foot[1], foot[2], foot[3], top[3], top[0]) | canvas.polygon(*top)
    whole = whole.trimmed()
    layer = canvas.layer(name, ramp).paint(whole, 3)
    layer.paint(canvas.polygon(foot[0], foot[1], top[1], top[0]), 3).paint(canvas.polygon(foot[1], foot[2], top[2], top[1]), 2)
    lid = canvas.polygon(*top) & whole.shrunk()
    layer.paint(lid, 4)
    edged(layer, lit=1)
    # The rim of the top takes the light on the two edges that look up to it.
    layer.paint((canvas.line(top[0], top[1]) | canvas.line(top[1], top[2])) & whole.shrunk(), 5)
    tidy.swept(layer)
    return layer, lid, at, top


def iron_ingot():
    """Forged square and drawn long."""
    canvas = Canvas(32)
    layer, lid, at, top = bar(canvas, HEADS["iron"], "bar", wide=21, deep=10.4, high=6.4)
    # Steel is the palest of the three: all its faces a tone up, and one hard sheen across its top.
    layer.shift(layer.shape.shrunk(), 1)
    sheen = lid.shrunk() & canvas.where((canvas.x - canvas.y > 4) & (canvas.x - canvas.y < 9))
    layer.paint(sheen, 6).paint(sheen.moved(4, 0) & lid.shrunk() - sheen, 4)
    layer.paint(canvas.line(top[1], top[2]) & layer.shape.shrunk(), 6)
    return canvas


def copper_ingot():
    """Cast in a mould of sand: round corners, a hollow on its top where it shrank."""
    canvas = Canvas(32)
    layer, lid, at, top = bar(canvas, HEADS["copper"], "bar", wide=19, deep=12, high=6, slope=2)
    well = lid.shrunk(2)
    layer.paint(well, 3).paint(well.edge(0, -1) | well.edge(-1, 0), 2).paint(well.edge(0, 1) | well.edge(1, 0), 5)
    return canvas


def gold_ingot():
    """Two small bars, one laid across the other, each struck with a seal."""
    canvas = Canvas(32)
    for name, y in (("low", 4.4), ("high", -3.0)):
        layer, lid, at, top = bar(canvas, HEADS["golden"], name, y=y, wide=18.4, deep=10, high=4.6, slope=1.6)
        if name == "high":
            seal = canvas.oval(*at(9.2, 5, 4.6), 5, 3.2)
            layer.paint(seal, 3).paint(seal.edge(0, 1) | seal.edge(1, 0), 6)
            canvas.shaded_by("high")
    return canvas


PICTURES = {make.__name__: of_parts(make, f"{ITEMS}{make.__name__}.png", beside=among("raw_iron", "raw_gold", "coal", "iron_sword", "golden_axe")) for make in (copper_ingot, iron_ingot, gold_ingot)}
