"""What is eaten, by parts: bodies blown up inside their outline (`light.inflated`), a few flat planes of light on each, and what is laid on them (a rim of fat, a
bone, the marks of the grill, a string), which throws its shadow there. Each meat is a cut of its own; cooked, it is the same cut in the browns of the fire."""
import numpy as np

from art.forge import edged
from drawing import tidy
from drawing.canvas import Canvas
from drawing.light import banded, inflated, rounded
from drawing.paths import Limb, smooth, traced
from drawing.shape import far_from
from picture import among, of_parts
from rules import Excuse

# Seven tones: two for the edge, the shade, the plain, the light, the shine, the glint. Shadows turn to plum, lights to yellow.
RED = ("#2d0a1c", "#5e1028", "#991a2e", "#d02f35", "#ec5a48", "#fb9274", "#ffdcc4")
GOLDEN = ("#3a1a14", "#70401a", "#a96a1c", "#dc9a26", "#f6c744", "#fde68a", "#fffce2")
LEAF = ("#10221f", "#1d4329", "#2f6b2f", "#519a3a", "#86c452", "#c3e67f", "#effbc0")
BARK = ("#211015", "#43221f", "#673a28", "#8c5731", "#b17d45", "#d0a468", "#ecd09a")
CRUST = ("#33130f", "#65301a", "#96501f", "#c47c2f", "#e2a64b", "#f5cd7d", "#fff0c0")
FLESH = ("#3a0d22", "#6d1730", "#a3283c", "#cb4249", "#e2695f", "#f29a86", "#ffd3c0")
FAT = ("#5a2b2c", "#9a5f52", "#cf9a80", "#ecc8a8", "#f9e5cb", "#fff6e4", "#ffffff")
SEARED = ("#22100f", "#45201a", "#6b3520", "#925029", "#b87339", "#d99c57", "#f3ca88")
CRISP = ("#3a1a12", "#70391c", "#a86024", "#d08c38", "#e9b45c", "#f9da92", "#fff3c9")
PINK = ("#4d1a30", "#843a4b", "#bb6068", "#de8b88", "#f2b3a8", "#fdd6c8", "#fff1e6")
SKIN = ("#552a2b", "#93564a", "#c8896f", "#e8b294", "#f8d2b6", "#ffe9d5", "#fffaf0")
BONE = ("#4a3a3a", "#8a7668", "#bfae93", "#e2d6b8", "#f6efd9", "#ffffff", "#ffffff")
CUTS = (0.22, 0.56, 0.84, 0.975)


def body(canvas, name, ramp, shape, cuts=CUTS, full=1.0, first=2, lit=1, **more):
    layer = canvas.layer(name, ramp, **more).paint(shape, banded(inflated(shape, full), cuts, first=first))
    edged(layer, lit=lit)
    tidy.swept(layer)
    return layer


def closed(canvas, *points):
    return canvas.polygon(*(tuple(p) for p in smooth(points, closed=True)[::2])).trimmed()


def bone(canvas, foot, tip, under=None):
    """A shaft and the two knuckles of its end."""
    foot, tip = np.array(foot, float), np.array(tip, float)
    way = (tip - foot) / np.hypot(*(tip - foot))
    side = np.array((-way[1], way[0]))
    shaft = Limb([foot, tip], (3.4, 3.2), sawn=True).drawn(canvas).shape
    knuckles = [canvas.oval(*(tip + side * s + way * 0.6), 3.6) for s in (1.5, -1.5)]
    return body(canvas, "bone", BONE, shaft | knuckles[0] | knuckles[1], under=under)


def apple(ramp=RED, leaf=LEAF):
    canvas = Canvas(32)
    fruit = closed(canvas, (16, 11.4), (20.6, 9.2), (26, 11.6), (27, 18), (23.6, 25.4), (19.4, 28), (16, 27), (12.4, 28), (8, 25.2), (4.8, 18), (6, 11.4), (11.2, 9.2))
    skin = body(canvas, "fruit", ramp, fruit)
    # The hollow the stalk grows from, and the light its lip takes.
    skin.paint(canvas.oval(16, 11.6, 7, 3), 2).paint(canvas.oval(16, 11.2, 4, 1.6), 1).paint(canvas.line((13, 13), (18, 13)), 4)
    skin.paint(canvas.oval(10, 15, 3, 4.6, turn=20), 6)
    stalk = Limb([(16, 12), (15.8, 8), (18, 4.4)], (1.8, 2, 2.8), sawn=True).drawn(canvas)
    edged(canvas.layer("stalk", BARK).paint(stalk.shape, 4), lit=3)
    blade = Limb([(17.4, 8.4), (21, 5), (26.6, 4.6)], (1, 5, 1)).drawn(canvas)
    green = edged(canvas.layer("leaf", leaf).paint(blade.shape, np.where(blade.across < 0, 4, 3)), lit=2)
    green.paint(blade.shape.shrunk() & canvas.where(abs(blade.across) < 0.22), 5)
    return canvas.shaded_by("leaf").shaded_by("stalk", by=-1)


def golden_apple():
    return apple(GOLDEN, ("#3a1a14", "#70401a", "#a96a1c", "#dc9a26", "#f6c744", "#fde68a", "#fffce2"))


def grilled(canvas, layer, shape, lines):
    """The bars of a grill, burnt in, and the juice that shines along one side of them."""
    for a, b in lines:
        line = canvas.line(a, b) & shape
        layer.paint(line.moved(0, 1) & shape, 1).paint(line, 0)


def beef(cooked=False):
    """A steak with its marrow bone: an eye of meat in a rim of fat, and its thickness below."""
    canvas = Canvas(32)
    whole = closed(canvas, (3.6, 16), (7, 9), (15, 5), (24, 4.6), (28.6, 10), (26.6, 18.4), (18.6, 24.4), (8.4, 25))
    body(canvas, "side", SEARED if cooked else FLESH, whole.moved(0, 2) | whole | whole.moved(0, 1), cuts=(0.9,), first=2, lit=1)
    body(canvas, "fat", CRISP if cooked else FAT, whole, cuts=(0.3, 0.7), first=3, full=0.6)
    # The fat is thick along the back and thin below.
    meat = whole.shrunk(2, corners=True) & whole.moved(-2, 2).shrunk()
    flesh = canvas.layer("meat", SEARED if cooked else FLESH).paint(meat, banded(inflated(meat, 0.7), (0.3, 0.62, 0.9), first=2))
    tidy.swept(flesh)
    flesh.paint(meat.edge(0, -1) | meat.edge(-1, 0), 1)
    if cooked:
        grilled(canvas, flesh, meat.shrunk(), [((5 + 5 * k, 24), (17 + 5 * k, 8)) for k in range(4)])
    else:
        # Fat runs through it in two or three branches, never in dots.
        for points in (((15, 21), (18, 17), (23, 14), (25, 9)), ((18, 17), (17, 12), (19, 8)), ((8, 16), (11, 12))):
            flesh.paint(canvas.pixels(*traced(smooth(points))) & meat.shrunk(), 5)
    ring = canvas.oval(10.5, 18.5, 7, 6)
    marrow = body(canvas, "bone", BONE, ring, cuts=(0.5,), first=3, lit=3)
    marrow.paint(canvas.oval(10.5, 18.5, 3, 2), 2)
    return canvas.shaded_by("bone", by=-1)


def pork(cooked=False):
    """A chop: a kidney of pale meat in its rim of fat, and the sawn end of the rib in its small lobe."""
    canvas = Canvas(32)
    whole = closed(canvas, (4, 19.6), (4, 13.6), (8.4, 11), (13.4, 11.6), (16.4, 8), (21, 4), (26.6, 5.4), (28.8, 11), (27.4, 18.4), (22, 24), (14, 26), (7.4, 24.4))
    body(canvas, "side", SEARED if cooked else PINK, whole | whole.moved(0, 1) | whole.moved(0, 2), cuts=(0.9,), first=2)
    body(canvas, "fat", CRISP if cooked else FAT, whole, cuts=(0.3, 0.7), first=3, full=0.6)
    meat = whole.shrunk(2, corners=True) & whole.moved(-1, 0).shrunk()
    flesh = canvas.layer("meat", SEARED if cooked else PINK).paint(meat, banded(inflated(meat, 0.8), (0.28, 0.6, 0.9), first=3 if cooked else 2))
    tidy.swept(flesh)
    flesh.paint((meat.edge(0, -1) | meat.edge(-1, 0)) & canvas.where(canvas.x > 11), 2)
    if cooked:
        grilled(canvas, flesh, meat.shrunk(), [((11 + 5 * k, 24), (17 + 5 * k, 9)) for k in range(3)])
    else:
        flesh.paint(canvas.pixels(*traced(smooth(((13, 21), (20, 18), (23, 11))))) & meat.shrunk(), 5)
    ring = canvas.oval(8.5, 17, 7, 7.6)
    body(canvas, "bone", BONE, ring, cuts=(0.5,), first=3, lit=3).paint(canvas.oval(8.5, 17, 3, 3.6), 2)
    return canvas.shaded_by("bone", by=-1)


def mutton(cooked=False):
    """A leg, cut across: its round face of red meat, and the shank that sticks out."""
    canvas = Canvas(32)
    bone(canvas, (20, 11), (26.6, 4.6))
    leg = closed(canvas, (4, 20), (6.6, 12.4), (14, 9), (20, 8.4), (22.8, 11.4), (21.6, 17.6), (18.4, 25), (12, 28.6), (6, 27))
    body(canvas, "leg", SEARED if cooked else FAT, leg, cuts=(0.2, 0.6, 0.9), first=2)
    # The cut: a ring of fat, the meat, the bone in its middle.
    face = canvas.oval(11.4, 19.6, 14, 15, turn=30)
    flesh = canvas.layer("meat", SEARED if cooked else RED).paint(face, banded(inflated(face, 0.7), (0.3, 0.64, 0.92), first=3 if cooked else 2))
    flesh.paint(face.edge(0, -1) | face.edge(-1, 0), 0 if cooked else 1)
    tidy.swept(flesh)
    if cooked:
        grilled(canvas, flesh, face.shrunk(), [((5.4 + 4.4 * k, 25), (11 + 4.4 * k, 14)) for k in range(3)])
    else:
        flesh.paint(canvas.pixels(*traced(smooth(((7, 23), (12, 25), (16, 21))))) & face.shrunk(), 5)
    body(canvas, "marrow", BONE, canvas.oval(12, 19, 5, 5), cuts=(0.5,), first=3, lit=3).paint(canvas.oval(12, 19, 1.4, 1.4), 1)
    return canvas.shaded_by("leg").shaded_by("marrow", by=-1)


def chicken(cooked=False):
    canvas = Canvas(32)
    bone(canvas, (12, 20), (6.4, 25.6))
    leg = closed(canvas, (9.6, 20.6), (12.2, 13), (16, 6.6), (22.6, 4), (27.6, 7.6), (27.4, 14.4), (22, 20), (14.6, 23.4), (10.8, 23.4))
    skin = body(canvas, "leg", CRUST if cooked else SKIN, leg)
    skin.paint(canvas.oval(17.6, 9.6, 3, 5.4, turn=40), 6)
    if cooked:
        # The skin has split, and browned where it was nearest to the fire.
        for points in (((20, 19), (23, 15.6), (26, 13)), ((16, 20.6), (19, 17.4))):
            skin.paint(Limb(points, (1.6, 2.4, 1.6)).drawn(canvas).shape & leg.shrunk(), 2)
    else:
        skin.paint(canvas.pixels((22, 16), (23, 16), (19, 19), (20, 19), (24, 12), (25, 12)), 2)
    return canvas.shaded_by("leg")


def rabbit_meat(cooked=False):
    """A hind leg, bent at the hock."""
    canvas = Canvas(32)
    bone(canvas, (9, 20.6), (5.8, 27.2))
    limb = closed(canvas, (6.6, 21.6), (6.6, 13.4), (11, 6.6), (18.6, 4), (26, 7), (28.4, 14), (25, 20.6), (19, 21.6), (15.4, 18), (13.4, 15.6), (12.2, 18.6), (11.4, 23))
    meat = body(canvas, "leg", CRUST if cooked else PINK, limb)
    fold = canvas.pixels(*traced(smooth(((13.4, 15), (17, 13), (19, 9.6))))) & limb.shrunk()
    meat.paint(fold, 2).paint(fold.moved(1, 1) & limb.shrunk() - fold, 4)
    if cooked:
        meat.paint(Limb([(19, 19.4), (22.6, 16.4), (26, 14)], (1.6, 2.4, 1.6)).drawn(canvas).shape & limb.shrunk(), 2)
    return canvas.shaded_by("leg")


def venison(cooked=False):
    """A roast rolled and tied: its cut end towards us, and three turns of string that bite into it."""
    canvas = Canvas(32)
    dark = ("#24060f", "#4c0f1f", "#79182b", "#a3283a", "#c5454c", "#e37c70", "#ffc9b5")
    ramp = SEARED if cooked else dark
    roll = Limb([(9.4, 21.6), (16, 15), (23.4, 8.6)], (14, 15.4, 13)).drawn(canvas)
    meat = canvas.layer("roll", ramp).paint(roll.shape, banded(rounded(roll), (-0.05, 0.42, 0.82), first=2))
    for far in (6.4, 12, 17.6):
        # It swells between two strings.
        meat.shift(roll.shape & canvas.where((roll.far > far - 1.6) & (roll.far < far + 1.8)), -1)
    edged(meat, lit=1)
    tidy.swept(meat)
    for k, far in enumerate((6.4, 12, 17.6)):
        turn = roll.shape & canvas.where(abs(roll.far + 1.6 * roll.across ** 2 - far) < 0.72)
        canvas.layer(f"string {k}", ("#4a3326", "#8f7650", "#d8c288", "#fbefc4")).paint(turn, np.select([roll.across < 0.1], (3,), 2)).paint(turn & roll.shape.rim(), 1)
    face = canvas.oval(9, 22, 12.4, 14, turn=45)
    body(canvas, "rim", CRISP if cooked else FAT, face, cuts=(0.5,), first=4, full=0.5, lit=2)
    inner = face.shrunk(2)
    cut = canvas.layer("cut", ramp).paint(inner, 3)
    cut.paint(canvas.oval(9, 22, 6, 7.4, turn=45).rim() & inner, 2).paint(canvas.oval(9, 22, 2.4, 3, turn=45), 4).paint(inner.edge(0, -1) | inner.edge(-1, 0), 1)
    return canvas


def bread():
    canvas = Canvas(32)
    loaf = closed(canvas, (3.6, 24), (6.6, 17.4), (13.4, 10.4), (20.6, 5), (27, 4), (28.6, 8.6), (24, 15.6), (17, 22.4), (9.4, 27.8), (4.4, 28))
    crust = body(canvas, "crust", CRUST, loaf)
    for x, y in ((9.6, 19.6), (15.4, 13.6), (21.4, 8.6)):
        slash = Limb([(x - 2.2, y - 2.6), (x + 1, y + 0.4), (x + 3, y + 4.4)], (1, 3.6, 1)).drawn(canvas)
        here = slash.shape & loaf.shrunk()
        crust.paint(here, np.where(slash.across > 0, 6, 5)).paint(here.moved(-1, 1) - here & loaf.shrunk(), 1)
    return canvas


def egg():
    canvas = Canvas(32)
    shape = closed(canvas, (16, 4), (21.6, 8), (25, 15), (25.2, 21), (21.6, 26.6), (16, 28.4), (10.4, 26.6), (6.8, 21), (7, 15), (10.4, 8))
    shell = body(canvas, "shell", ("#54382f", "#96755c", "#cfae8a", "#ead2ad", "#f7e8cb", "#fff8e8", "#ffffff"), shape)
    shell.paint(canvas.oval(12.4, 12, 3, 5, turn=20), 6)
    for spot in ((19, 13), (15, 20), (20, 22), (11, 24)):
        shell.paint(canvas.pixels(spot, (spot[0] + 1, spot[1])), 2)
    return canvas


def bowl(stew=False):
    """Turned wood: its wall lit from the left, the rings the chisel left, the dark of its inside."""
    canvas = Canvas(32)
    wall = canvas.polygon((2, 13), (30, 13), (27.6, 19.4), (22.4, 25), (9.6, 25), (4.4, 19.4)).trimmed()
    foot = canvas.box(10, 25, 21, 27)
    wood = canvas.layer("wall", BARK).paint(wall | foot, np.select([canvas.x < 8, canvas.x < 18, canvas.x < 25], (4, 5, 4), 3)).paint(foot, np.where(canvas.x < 15, 3, 2))
    wood.shift(wall & canvas.where((canvas.y == 19) | (canvas.y == 23) & (canvas.x > 11)), -1)
    edged(wood, lit=2)
    lip = canvas.oval(15.5, 12, 28.4, 9)
    hollow = canvas.oval(15.5, 12, 25, 6.2)
    canvas.layer("lip", BARK).paint(lip, np.where(canvas.y > 12, np.where(canvas.x < 18, 6, 5), 4)).paint(lip.edge(0, -1), 2)
    dark = canvas.layer("hollow", BARK).paint(hollow, 1).paint(hollow & canvas.where(canvas.y > 12), 2).paint(hollow & canvas.where((canvas.y > 13) & (canvas.x > 9)), 3)
    if stew:
        soup = hollow.moved(0, 1) & hollow
        # Of the browns of the bowl and of two more ramps: a stew is one matter with pieces in it, not a heap of colours.
        broth = canvas.layer("broth", CRUST).paint(soup, 3).paint(soup & canvas.where((canvas.x < 11) & (canvas.y > 12)), 4)
        for k, (x, y) in enumerate(((10.5, 11), (20.5, 11.4))):
            cap = canvas.oval(x, y, 7, 5) & canvas.where(canvas.y <= y + 0.8)
            stem = canvas.box(int(x), int(y) + 1, int(x) + 1, int(y) + 2)
            piece = canvas.layer(f"mushroom {k}", FAT).paint(cap, 2).paint(cap.shrunk() | cap.edge(0, -1), 3).paint(stem, 4).paint(canvas.oval(x - 1, y - 1, 3, 1.4), 5)
            piece.paint(cap.edge(1, 0) | cap.edge(0, 1) - stem.moved(0, -1), 1)
            broth.shift(((cap | stem).moved(0, 1) | (cap | stem).moved(1, 1)) - cap - stem & soup, -1)
        canvas.layer("herbs", LEAF).paint(canvas.pixels((14, 13), (15, 13), (16, 12), (26, 12), (25, 13)), 4)
    return canvas


def dried_kelp():
    """Three fronds laid together and tied: dry, they curl at their edge, and their rib is pale."""
    canvas = Canvas(32)
    weed = ("#0a1617", "#132824", "#1d3d2f", "#2c543a", "#47704a", "#749660", "#a9bf88")
    for k, points in enumerate((((4.4, 19), (10, 13), (18, 8), (26, 3.6)), ((6.4, 28), (12, 21.4), (20.4, 15), (28.6, 8.6)))):
        frond = Limb(points, (5, 10, 8.4, 10, 4)).drawn(canvas)
        # Its edge curls: it waves, a lobe here against a hollow there.
        wave = np.sin(frond.far * 1.0 + 2.2 * k + np.where(frond.across > 0, 0, 2))
        shape = (frond.shape & canvas.where(abs(frond.across) * frond.half < frond.half - 0.7 + 0.9 * wave)).trimmed()
        layer = canvas.layer(f"frond {k}", weed).paint(shape, np.select([frond.across < 0], (4,), 3))
        layer.paint(shape & canvas.where((abs(frond.across) > 0.45) & (wave < -0.1)), 2)
        edged(layer, lit=1)
        tidy.swept(layer, least=4)
        rib = shape.shrunk() & canvas.where(abs(frond.across) * frond.half < 0.75)
        layer.paint(rib, 5).paint(rib.moved(1, 1) & shape.shrunk() - rib, 2)
        canvas.shaded_by(f"frond {k}")
    return canvas


def fish(back, belly, fin, eye, slim=1.0, hook=False, stripe=None, spots=(), cooked=None, tail=7.0):
    """`back` and `belly`: four tones each, the edge first and the edge last of the other way. A fish is dark above and pale below: that, and not the light, is
    what shapes it."""
    if cooked:
        back, belly, fin = cooked
        stripe = stripe and ("#c9743c",)
    canvas = Canvas(32)
    spine = Limb([(9.4, 22.8), (14, 18.4), (20.4, 11.6), (27.6, 4.6)], [wide * slim for wide in (3.6, 8.6, 12, 11.6, 5)])
    grain = spine.drawn(canvas)
    foot = spine.at(0.03)
    way, side = np.array((-0.72, 0.69)), np.array((-0.69, -0.72))
    fins = canvas.layer("fins", fin)
    fork = canvas.polygon(*(tuple(foot + way * a + side * b) for a, b in ((-1.6, 1.4), (tail * 0.5, 3.4), (tail, 6.4), (tail * 1.15, 3.6), (tail * 0.86, 0), (tail * 1.15, -3.6), (tail, -6.4), (tail * 0.5, -3.4), (-1.6, -1.4))))
    fins.paint(fork, 2)
    for t, out, long in ((0.5, 1, 8), (0.2, 1, 3), (0.56, -1, 5), (0.22, -1, 4)):
        # Each leans back towards the tail.
        root, along = spine.at(t), spine.way(t)
        edge = root + out * np.array((along[1], -along[0])) * grain.half.max() * (0.72 if 0.3 < t else 0.5)
        fins.paint(canvas.polygon(tuple(edge + along * long * 0.5), tuple(edge - along * long * 0.5), tuple(edge - along * long * 0.75 + out * np.array((along[1], -along[0])) * 4.2)), 2)
    fins.paint(fork & canvas.where(abs((canvas.x - foot[0]) * side[0] + (canvas.y - foot[1]) * side[1]) > 1.6), 3)
    edged(fins, lit=1)
    shape = grain.shape
    upper = shape & canvas.where(grain.across < -0.05)
    top = canvas.layer("back", back).paint(upper, np.where(grain.across < -0.5, 2, 3)).paint(shape.edge(-1, 0) & upper | shape.edge(0, -1) & upper, 1)
    under = canvas.layer("belly", belly).paint(shape - upper, np.select([grain.across < 0.3, grain.across < 0.66], (1, 2), 3)).paint((shape.edge(1, 0) | shape.edge(0, 1)) - upper, 0)
    for far, across in spots:
        here = shape.shrunk() & canvas.where((abs(grain.far - far) < 1) & (abs(grain.across * grain.half - across) < 0.9))
        top.paint(here & upper, 1)
    if stripe:
        canvas.layer("stripe", stripe).paint(shape.shrunk() & canvas.where((abs(grain.across - 0.06) < 0.16) & (grain.far > 3) & (grain.far < spine.long - 7.4)), 0)
    gill = shape.shrunk() & canvas.where(abs(grain.far + 0.25 * (grain.across * grain.half) ** 2 - spine.long + 6.8) < 0.6)
    top.paint(gill & upper, 1)
    under.paint(gill - upper, 1)
    if cooked:
        for far in (6.5, 11, 15.5):
            bar = shape.shrunk() & canvas.where(abs(grain.far - far + 0.5 * grain.across * grain.half) < 0.6)
            under.paint(bar - upper, 1).paint(bar & canvas.where(grain.across < 0.35) - upper, 0)
            top.paint(bar & upper, 1)
    x, y = np.round(spine.at(0.865) + side * 0.9).astype(int)
    canvas.layer("eye", ("#0d0b14", eye)).paint(canvas.box(x, y, x + 1, y + 1), 0).paint(canvas.pixels((x, y)), 1)
    mouth = canvas.pixels(*traced([spine.at(1.0) + (-0.4, 1.6), spine.at(0.9) + (1.0, 1.6)])) & shape
    under.paint(mouth - upper, 0)
    top.paint(mouth & upper, 0)
    return canvas.shaded_by("back", by=-1).shaded_by("belly", by=-1)


# Once cooked each keeps the colour of its own flesh: orange, ochre, grey-brown.
FIRE = {
    "salmon": (("#2c0f10", "#6a2716", "#a3431c", "#cf6a2a"), ("#4a1a14", "#dd7f38", "#f3a55c", "#ffd59c"), ("#2c0f10", "#6a2716", "#a3431c", "#cf6a2a")),
    "trout": (("#231408", "#4a3010", "#775018", "#a47a26"), ("#40260c", "#c79a3c", "#e3bf66", "#f9e6a6"), ("#231408", "#4a3010", "#8a5f1c", "#bb8f34")),
    "sardine": (("#171114", "#352a2b", "#564640", "#7b6757"), ("#332626", "#a28b6c", "#c9b38c", "#eedfb9"), ("#171114", "#352a2b", "#5f4e45", "#8c7862")),
}
FISH = {
    "salmon": dict(back=("#14162a", "#26344f", "#3f5f7e", "#6489a0"), belly=("#2d2a45", "#c9b9bd", "#ecd7d0", "#fff6ee"), fin=("#1f2238", "#46506a", "#74869a", "#a3b3bd"), eye="#f7f3da",
                   spots=((8, -3), (12, -4), (16, -3))),
    "trout": dict(back=("#14200f", "#2f3f1a", "#566a26", "#84923c"), belly=("#4a3216", "#cdae6c", "#ead69c", "#fff6d2"), fin=("#3a2612", "#6e4a1e", "#a5782e", "#d3a850"), eye="#fbe9a8",
                  stripe=("#e07a63",), spots=((5, -2), (8, -3.4), (11, -1.8), (13.4, -4), (16, -2.2), (18.4, -3.8))),
    "sardine": dict(back=("#0e1c33", "#173d5f", "#22698e", "#4b9db9"), belly=("#2f4a63", "#b4cfd8", "#deecea", "#ffffff"), fin=("#17304a", "#39617c", "#6c96aa", "#a3c3cc"), eye="#fdf6cf",
                    slim=0.8, spots=((8, -0.9), (12, -0.9), (16, -0.9)), tail=6.4),
}


def _meats(make):
    return {make.__name__: make, f"cooked_{make.__name__}": lambda: make(True)}


TRY = {"apple": apple, "golden_apple": golden_apple, "bread": bread, "egg": egg, "bowl": bowl, "mushroom_stew": lambda: bowl(True), "dried_kelp": dried_kelp,
       **_meats(beef), **_meats(pork), **_meats(mutton), **_meats(chicken), **_meats(rabbit_meat), **_meats(venison),
       **{f"{fire}{name}": lambda said=said, fire=fire, name=name: fish(**said, cooked=FIRE[name] if fire else None) for fire in ("", "cooked_") for name, said in FISH.items()}}
CUT = (Excuse("excessive_palette", "skin, fat, meat and bone: four matters, each with its own tones", most=18),)
PICTURES = {f"study_{name}": of_parts(make, excused=CUT if name in ("mutton",) else (), beside=among("apple", "bread", "beef", "cooked_chicken", "egg")) for name, make in TRY.items()}
