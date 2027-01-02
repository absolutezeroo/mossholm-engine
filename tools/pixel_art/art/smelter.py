"""Charcoal, and bars of metal: each metal cast or forged its own way, in the colours its tools have (`forge.HEADS`)."""
import numpy as np

from art.forge import HEADS, edged
from drawing import tidy
from drawing.canvas import Canvas
from drawing.light import banded, rounded
from drawing.paths import Limb
from picture import among, of_parts

CHAR = ("#120e0e", "#241d1b", "#392f2a", "#53463c", "#746557", "#9d8d78", "#cbbda2")


def charcoal():
    """A billet burnt through: the rings of its end, and cracks across it in squares."""
    canvas = Canvas(32)
    log = Limb([(10, 21.4), (23.6, 8.6)], (12.4, 11), sawn=True).drawn(canvas)
    bark = canvas.layer("log", CHAR).paint(log.shape, banded(rounded(log), (-0.05, 0.4, 0.8), first=1))
    inner = log.shape.shrunk()
    for k, far in enumerate((5, 9.4, 13.6, 17)):
        bark.paint(inner & canvas.where(abs(log.far + (0.8 if k % 2 else -0.8) * log.across - far) < 0.55), 0)
    for across, low, high in ((-0.35, 5, 9.4), (0.2, 9.4, 13.6), (-0.4, 13.6, 17), (0.3, 0, 5)):
        bark.paint(inner & canvas.where((abs((log.across - across) * log.half) < 0.55) & (log.far > low) & (log.far < high)), 0)
    edged(bark, lit=1)
    face = canvas.oval(9.4, 22, 9, 13, turn=45)
    end = canvas.layer("end", CHAR).paint(face, 4).paint(canvas.oval(9.4, 22, 5.4, 8.4, turn=45).rim(), 2).paint(canvas.oval(9.4, 22, 1.6, 3, turn=45), 2)
    end.paint(face.edge(-1, 0) | face.edge(0, -1), 5).paint(face.edge(1, 0) | face.edge(0, 1), 1)
    end.paint(canvas.line((9, 22), (13, 26)) & face, 1)
    return canvas.shaded_by("end")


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


TRY = {make.__name__: make for make in (charcoal, copper_ingot, iron_ingot, gold_ingot)}
PICTURES = {f"study_{name}": of_parts(make, beside=among("raw_iron", "raw_gold", "coal", "iron_sword", "golden_axe")) for name, make in TRY.items()}
