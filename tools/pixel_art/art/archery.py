"""The arrow, and two bows at rest and in three states of their draw. Only the draw is said (how far back the string is held); the rest follows, as on a real
bow: its limbs keep their length, so does its string, and so does the arrow. So the four pictures are the same bow, and its grip stays where the hand is.

Ahead is towards the upper left and up towards the upper right, as `assets/items/bow.ron` holds it; the lower limb is the upper one seen in that diagonal."""
import math
from dataclasses import dataclass

import numpy as np

from art.forge import CORD, LEATHER, edged
from art.forge import HEADS as HEADS_OF
from drawing import matter, tidy
from drawing.canvas import Canvas
from drawing.paths import Limb
from picture import ITEMS, among, of_parts
from rules import Excuse

# A limb of wood, from tip to tip.
WIDE = (2, 3.2, 3.8, 4, 4, 4, 3.8, 3.2, 2)
# How far down the diagonal the string is, from corner to corner in pixels: held by nobody, then at the three steps of `bow.ron`.
DRAWS = (None, 18.0, 21.0, 24.0)
ARROW = 17.5
# A head by hand, its point in a corner: towards the upper left, then the upper right, with the column of its point.
HEADS = (("""
bbbbbb
bfeeda
beeda.
beda..
bda...
ba....
""", 0), ("""
bbbbbb
beeefa
.bdeda
..bdca
...bca
....aa
""", 5))
FLETCH = ("#4a4353", "#8f8a98", "#c9c8cf", "#f6f5ee")
YEW = ("#26110f", "#542a1c", "#874a28", "#b57338", "#dca258")
SHAFT = ("#26150f", "#5c3a20", "#8a5f33", "#b98a4c")


@dataclass(frozen=True)
class Bow:
    """`grip`: where the hand is, on the diagonal; `long`: each limb; `bend`: how far it is bent by its string alone, in degrees; `tail`: how far its end
    turns back, ahead."""
    grip: float
    long: float
    bend: float = 58.0
    tail: float = 26.0

    def upper(self, bend):
        """The points of the upper limb, from the grip to its tip, `bend` degrees between the stiff grip and the stiff end."""
        at, out, step = np.array((self.grip, self.grip)), [(self.grip, self.grip)], 0.25
        for far in np.arange(0, self.long, step):
            share, back = np.clip((far - 2.5) / (self.long - 7), 0, 1), np.clip((far - self.long + 5) / 4, 0, 1)
            way = math.radians(-45 + bend * share - self.tail * back)
            at = at + step * np.array((math.cos(way), math.sin(way)))
            out.append(tuple(at))
        return out

    def held(self, draw):
        """The points of the upper limb and where the string is: of itself (None), or held at `draw`, by the bend for which half of it just reaches."""
        rest = self.upper(self.bend)
        x, y = rest[-1]
        if draw is None:
            return rest, (x + y) / 2
        half, low, high = (x - y) / math.sqrt(2), self.bend, 170.0
        for _ in range(40):
            middle = (low + high) / 2
            x, y = self.upper(middle)[-1]
            low, high = (middle, high) if math.hypot(x - draw, y - draw) > half else (low, middle)
        return self.upper(low), draw


WOODEN, ANTLER = Bow(8.5, 21.0), Bow(10.5, 18.5, bend=62)


# The item's own, seen nearer: a broad head with its two barbs.
BROAD = ("""
..bbbbbb
bbeeeefa
beeeefda
.bbefdca
..bfddca
..bddcca
...bacca
....aaa.
""", 7)


def arrow_on(canvas, nock, point, head=None):
    """An arrow from its nock to its point, on three layers."""
    nock, point = np.array(nock, float), np.array(point, float)
    way = (point - nock) / np.hypot(*(point - nock))
    side = np.array((-way[1], way[0]))

    def to(*places):
        return [tuple(nock + way * u + side * v) for u, v in places]
    long = float(np.hypot(*(point - nock)))
    core = canvas.line(*to((0, 0), (long - 3, 0)))
    canvas.layer("shaft", SHAFT).paint(core.moved(0, 1), 0).paint(core.moved(0, -1), 1).paint(core, 3)
    feathers = canvas.layer("feathers", FLETCH, under="shaft")
    far = (canvas.x - nock[0]) * way[0] + (canvas.y - nock[1]) * way[1]
    off = (canvas.x - nock[0]) * side[0] + (canvas.y - nock[1]) * side[1]
    for v in (1, -1):
        vane = canvas.polygon(*to((1.4, v * 0.6), (-0.4, v * 3), (5, v * 3), (7.4, v * 0.6))).trimmed()
        towards = v * (side[0] + side[1]) < 0 or abs(side[0] + side[1]) < 0.1 and v * side[1] < 0
        feathers.paint(vane, 3 if towards else 2).paint(vane & canvas.where(np.round(far) % 3 == 0), 1)
    rows, left = head or HEADS[int(way[0] > 0)]
    x, y = np.round(point).astype(int)
    canvas.layer("head", HEADS_OF["iron"]).letters(rows, dict(a=0, b=2, c=3, d=4, e=5, f=6), (x - left, y))
    return canvas


def arrow():
    return arrow_on(Canvas(32), (3, 29), (30, 2), BROAD)


def bow(draw=None, horn=False):
    canvas, kind = Canvas(32), ANTLER if horn else WOODEN
    up, string = kind.held(draw)
    down, nock = [(y, x) for x, y in up], (string, string)
    canvas.layer("string", CORD).paint(canvas.line(down[-1], nock, up[-1]), 4)
    limb = Limb([*down[::-4], *up[4::4]], (1, 3.4, 4.6, 5, 4.6, 5, 4.6, 3.4, 1) if horn else WIDE)
    if horn:
        for share, long in ((0.7, 4.4), (0.86, 4)):
            for at, turn in ((share, -1), (1 - share, 1)):
                # Out of its back, and a little towards its tip.
                way = limb.way(at) * (1 if at > 0.5 else -1)
                out = np.array((way[1], -way[0])) * (1 if at > 0.5 else -1)
                foot = limb.at(at)
                limb.fork(at, [tuple(foot + out * long * 0.7 + way * 0.6), tuple(foot + out * (long + 1.2) + way * 2.2)], (3.6, 2.6, 1))
        limbs = canvas.layer("limbs", matter.HORN)
        grain = limb.drawn(canvas, crotch=1)
        matter.horn(limbs, limb, grain, burr=0, worn=3.0)
        # So small, a worn point is one tone.
        pale, point = canvas.where(limbs.tone >= 5.5), canvas.where(matter.to_tip(grain, limb) < 2.4)
        limbs.paint(pale - point, 5).paint(pale & point, 7)
        tidy.swept(limbs, but=canvas.where(limbs.tone >= 6))
        # It is two antlers, tip out: the lower one is worn as the upper.
        x, y = np.round(limb.curve[0]).astype(int)
        limbs.paint(canvas.pixels((x, y), (x, y - 1)), 7)
    else:
        grain = limb.drawn(canvas)
        # Two woods glued: a pale back towards the target, a dark belly towards who draws.
        limbs = canvas.layer("limbs", YEW).paint(grain.shape, np.where(grain.across < 0, 3, 2))
        edged(limbs, lit=1).paint(grain.shape.shrunk() & canvas.where((grain.across < 0) & (abs(grain.along - 0.28) < 0.09) | (grain.across < 0) & (abs(grain.along - 0.72) < 0.09)), 4)
        tidy.swept(limbs)
        for ends in (0.05, 0.95):
            cord = Limb([limb.at(ends - 0.025), limb.at(ends + 0.025)], (2.9, 2.9), sawn=True).drawn(canvas).shape
            canvas.layer(f"binding {ends}", CORD).paint(cord, 3).paint(cord.edge(1, 0) | cord.edge(0, 1), 1)
    held = Limb([limb.at(t) for t in (0.42, 0.5, 0.58)], (5, 5, 5), sawn=True).drawn(canvas)
    grip = canvas.layer("grip", LEATHER).paint(held.shape, np.where((held.far + 0.1) % 2.83 < 1.3, 1, np.where(held.across < 0, 4, 3)))
    grip.paint(held.shape.edge(1, 0) | held.shape.edge(0, 1), 0)
    canvas.shaded_by("grip", by=-1)
    if draw is not None:
        arrow_on(canvas, nock, (draw - ARROW,) * 2)
        canvas.shaded_by("head", by=-1)
    return canvas


MANY = (Excuse("excessive_palette", "limbs, grip, string and an arrow of wood, steel and feather", most=24),)
SIDE = among("bow", "antler_bow", "arrow", "iron_sword", "wooden_sword")
PICTURES = {"arrow": of_parts(arrow, ITEMS + "arrow.png", beside=SIDE)} | {
    (full := f"{name}{f'_pulled_{k}' if k else ''}"): of_parts(lambda draw=draw, horn=horn: bow(draw, horn), f"{ITEMS}{full}.png", beside=SIDE, excused=MANY if k else ())
    for name, horn in (("bow", False), ("antler_bow", True)) for k, draw in enumerate(DRAWS)}
