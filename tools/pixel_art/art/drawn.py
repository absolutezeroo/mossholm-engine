"""Things drawn by parts (`drawing/`): studies, in no pack until the owner chose them. Each is a few numbers; the same function gives its kin.

An antler is a limb that forks. An axe is a handle, a head said in its own places (along the handle, out to the edge), what holds them, and a grip."""
import numpy as np

from drawing import matter, tidy
from drawing.canvas import Canvas
from drawing.paths import Limb, smooth, traced
from drawing.shape import far_from
from picture import among, of_parts
from rules import Excuse


def antler(points, widths, forks, **more):
    """`forks`: (the share of the beam where it leaves, what it goes through, its widths)."""
    canvas, beam = Canvas(32), Limb(points, widths)
    for at, through, wide in forks:
        beam.fork(at, through, wide)
    horn = canvas.layer("horn", matter.HORN)
    matter.horn(horn, beam, beam.drawn(canvas, crotch=1), **more)
    # Where several limbs meet, their tones fall one by one; the points and the pearls are meant.
    tidy.gathered(horn, but=canvas.where(horn.tone >= 6))
    return canvas


LONG, SHORT = (4.6, 3.4, 1), (4.4, 2.8, 1)
ANTLERS = {
    # The one the pack has, and its kin: a straight beam that leans, a tine to each side.
    "elder": dict(points=[(6, 27), (9, 21), (15, 15), (19, 9), (20, 2)], widths=[6.4, 5.8, 5.4, 4.6, 1],
                  forks=[(0.24, [(6, 17), (3, 12)], LONG), (0.47, [(12, 11), (9, 5)], LONG), (0.72, [(24, 9), (28, 4)], LONG)]),
    # A stag's, chosen by the owner for the pack (`art/antler.py`): one bow, every tine on its outer side, a crown.
    "royal": dict(points=[(12, 27), (7, 21), (6, 14), (11, 7), (17, 5)], widths=[6, 5.6, 5.2, 4.8, 4.4],
                  forks=[(0.1, [(17, 25), (23, 24), (26, 19)], (4.4, 4, 3.2, 1)), (0.34, [(13, 18), (19, 17), (22, 12)], (4.4, 3.8, 3.2, 1)),
                         (0.99, [(23, 7), (29, 5)], (4.2, 3.4, 1)), (0.98, [(20, 4), (23, 1)], (4, 2.6, 1)), (0.78, [(9, 5), (11, 1)], SHORT)]),
    # A roebuck's: short, thick, three points, and pearls up the beam.
    "roe": dict(points=[(9, 27), (11, 21), (16, 15), (18, 9), (24, 3)], widths=[8, 7.6, 6.6, 5, 1], pearls=5, burr=8,
                forks=[(0.4, [(8, 13), (7, 6)], (5, 3.8, 1)), (0.74, [(16, 5), (15, 1)], (4.6, 3.2, 1))]),
    # A reindeer's: long and slender, swept back, then over the head.
    "rein": dict(points=[(5, 26), (13, 26), (22, 21), (26, 12), (21, 4), (14, 2)], widths=[6, 5.4, 5, 4.6, 3.8, 1], burr=5.5,
                 forks=[(0.14, [(7, 19), (4, 13)], (5, 4, 1)), (0.3, [(15, 19), (14, 12)], LONG), (0.62, [(30, 9), (30, 4)], (4, 3, 1)), (0.8, [(21, 9), (17, 11)], (4, 3, 1))]),
    # An elk's: a palm that opens in fingers.
    "palm": dict(points=[(5, 27), (9, 22), (14, 17), (18, 12)], widths=[6, 6, 10, 13],
                 forks=[(0.55, [(8, 15), (3, 11)], (6, 4, 1)), (0.8, [(10, 8), (7, 2)], (6, 4, 1)), (0.98, [(17, 7), (16, 1)], (6, 4, 1)), (1, [(22, 7), (24, 1)], (6, 4, 1)),
                        (0.97, [(25, 11), (30, 7)], (6, 4, 1)), (0.78, [(22, 18), (29, 16)], (6, 4, 1))]),
}

# A head: its upper line, the line that cuts, its lower line. Places are (along the handle towards its top, out to the edge) from the eye, in pixels.
HEADS = {
    "broad": ([(2.8, -4), (2.6, 2), (4, 6), (7, 9.5)], [(7, 9.5), (0, 14.4), (-8.5, 10.5)], [(-8.5, 10.5), (-4, 6.5), (-2.8, 2), (-3.2, -4)]),
    "bearded": ([(2.8, -4), (2.8, 3), (3.8, 7), (5.6, 10)], [(5.6, 10), (0, 14.4), (-10.5, 11)], [(-10.5, 11), (-8.5, 7.5), (-4, 5.5), (-2.8, 1), (-3.2, -4)]),
    "hatchet": ([(3, -5.4), (3, 1), (3.8, 5.5), (5.4, 9)], [(5.4, 9), (0, 12.4), (-5.8, 9)], [(-5.8, 9), (-4, 5.5), (-3.4, 1), (-3.6, -5.4)]),
    "double": ([(5.5, -9), (2.4, -4), (2, 0), (2.4, 4), (5.5, 9)], [(5.5, 9), (0, 12.6), (-5.5, 9)], [(-5.5, 9), (-2.4, 4), (-2.2, 0), (-2.4, -4), (-5.5, -9)],
               [(-5.5, -9), (0, -12), (5.5, -9)]),
}


def axe(head="broad", bend=1.4, wood=matter.DARK_WOOD, metal=matter.STEEL, rivets=2, grip=0.36, eye=0.8):
    """`bend`: how far the middle of the handle lies off the straight; `eye`: how far up it the head sits; `grip`: how much of the handle the leather covers."""
    canvas = Canvas(32)
    foot, top = np.array((4.5, 29.0)), np.array((26.0, 7.5))
    up = (top - foot) / np.hypot(*(top - foot))
    out = np.array((up[1], -up[0]))
    handle = Limb([foot, (foot + top) / 2 - out * bend, top], [4.6, 4, 4.6], sawn=True)
    matter.wood(canvas.layer("handle", wood), handle.drawn(canvas))
    eye = handle.at(eye)
    lines = [smooth([eye + up * u + out * v for u, v in line]) for line in HEADS[head]]
    shape = canvas.polygon(*(tuple(point) for point in np.concatenate(lines)[::2]))
    cuts = canvas.pixels(*(place for line in lines[1::2] for place in traced(line)))
    steel = matter.forged(canvas.layer("head", metal), shape, canvas.where(far_from(cuts) < 1.3) & shape.rim())
    for k in range(rivets):
        x, y = np.round(eye + up * (2.8 * k - 2) - out * 0.5).astype(int)
        steel.letters("ab\nbc", dict(a=7, b=5, c=0), (x, y))
    if grip:
        matter.wrapped(canvas.layer("grip", matter.LEATHER), Limb([handle.at(t) for t in (0.04, grip / 2, grip)], [5.2, 4.8, 5.2], sawn=True).drawn(canvas))
    return canvas


THREE = (Excuse("excessive_palette", "wood, leather and steel: three matters, each with its own tones", most=20),)
AXES = {"broad": {}, "bearded": dict(head="bearded", bend=2.2), "hatchet": dict(head="hatchet", bend=-1.2, rivets=1), "double": dict(head="double", bend=0, eye=0.68)}
PICTURES = {f"study_antler_{name}": of_parts(lambda said=said: antler(**said), beside=among("antler", "feather", "leather", "stick", "egg")) for name, said in ANTLERS.items() if name != "royal"} | {
    f"study_axe_{name}": of_parts(lambda said=said: axe(**said), beside=among("iron_axe", "stone_axe", "iron_sword", "iron_pickaxe", "wooden_hammer"), excused=THREE) for name, said in AXES.items()}
