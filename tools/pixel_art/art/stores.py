"""What is kept on a shelf: buckets, flasks, and what people gather (a stick, a hide, a feather, a quill, hay, seeds), with the shears."""
import numpy as np

from art.forge import CORD, HEADS, LEATHER, RAW, edged
from art.larder import BONE, body, closed
from drawing import tidy
from drawing.canvas import Canvas
from drawing.light import banded, inflated
from drawing.paths import Limb, smooth, traced
from picture import ITEMS, among, of_parts
from rules import Excuse

BARK = ("#211015", "#43221f", "#673a28", "#8c5731", "#b17d45", "#d0a468", "#ecd09a")
WATER = ("#10224a", "#1b3f83", "#2664b8", "#3f8fdc", "#74bdf0", "#b4e3fa", "#f2fdff")
LAVA = ("#45100c", "#8a1f0c", "#cc4310", "#f2761b", "#ffac36", "#ffdf73", "#fffbd6")
MILK = ("#5a5c74", "#9a9eb2", "#c9ccd8", "#e6e7ec", "#f7f6f4", "#ffffff", "#ffffff")
GLASS = ("#22324f", "#4b6c93", "#86acc8", "#bcdbe8", "#e6f7fb", "#ffffff")
CORK = ("#33190f", "#66381f", "#9a6336", "#c38c52", "#e2b87c")


def bucket(holds=None):
    """Sheet iron: a wall lit as a drum is, two hoops, a handle that lies back, and what it holds seen in its mouth."""
    canvas, iron = Canvas(32), HEADS["iron"]
    bail = Limb([(4.6, 11.6), (6.4, 5.6), (11.4, 2.4), (15.5, 1.8), (19.6, 2.4), (24.6, 5.6), (26.4, 11.6)], (1.8, 1.8, 1.8)).drawn(canvas)
    canvas.layer("bail", iron).paint(bail.shape, np.where(canvas.x < 15, 4, 2))
    hold = canvas.box(11, 1, 20, 3, round_=1)
    edged(canvas.layer("hold", BARK).paint(hold, 4), lit=5, dark=2)
    # Seen from a little above, its foot and its hoops bow as its mouth does.
    sag = 2.0 * (1 - ((canvas.x - 15.5) / 12.5) ** 2)
    wall = canvas.polygon((3.6, 11), (27.4, 11), (24.6, 31), (6.4, 31)) & canvas.where(canvas.y < 28.6 + sag)
    wide = (canvas.x - 15.5) / np.maximum(1, 12.6 - (canvas.y - 11) * 0.17)
    tin = canvas.layer("wall", iron).paint(wall, np.select([wide < -0.72, wide < -0.5, wide < -0.16, wide < 0.3, wide < 0.72], (3, 5, 4, 3, 2), 3))
    for y in (17, 24.4):
        hoop = wall & canvas.where((canvas.y - sag > y - 1.4) & (canvas.y - sag <= y + 0.6))
        tin.shift(hoop, 1).shift(hoop.moved(0, 1) - hoop & wall, -1)
    edged(tin, lit=2)
    tidy.swept(tin)
    lip = canvas.oval(15.5, 11, 25.4, 8.4)
    canvas.layer("lip", iron).paint(lip, np.where(canvas.y > 11, np.where(canvas.x < 19, 6, 4), 4)).paint(lip.edge(0, -1), 2).paint(lip.edge(0, 1) & canvas.where(canvas.x > 20), 2)
    mouth = canvas.oval(15.5, 11, 21.6, 5.6)
    canvas.layer("mouth", iron).paint(mouth, 1).paint(mouth & canvas.where((canvas.x > 17) & (canvas.y > 10)), 2)
    if holds:
        top = mouth & mouth.moved(0, 1)
        drink = canvas.layer("drink", holds).paint(top, 3).paint(top & canvas.where(canvas.x + canvas.y * 2 < 34), 4).paint(top.edge(0, -1), 2)
        drink.paint(canvas.box(8, 11, 12, 11) | canvas.box(18, 12, 21, 12), 5)
        if holds is LAVA:
            run = Limb([(21, 12), (21.4, 17), (21.2, 21.4)], (4, 2.8, 3.4)).drawn(canvas).shape
            drink.paint(run, 4).paint(run.edge(1, 0), 2).paint(run.edge(0, 1), 2).paint(canvas.oval(21, 20, 1.6, 2), 6)
            canvas.shaded_by("drink", by=-1)
    return canvas


SLOSH = {
    # What the flask holds says what it does, and so does its shape: known without its colour too.
    "round": [(16, 12.6), (21.4, 14.4), (25.4, 19.6), (23.6, 26.4), (16, 29.2), (8.4, 26.4), (6.6, 19.6), (10.6, 14.4)],
}


def flask(ramp=None, shape=None, neck=(6, 13), level=17.0):
    """Blown glass: its edge alone is seen, dark away from the light; the drink in it is a body of its own, with a flat top; one long glint over both.
    `shape`: its belly, a closed curve; `neck`: from which row to which; `level`: how high it is filled."""
    canvas = Canvas(32)
    belly = closed(canvas, *(shape or SLOSH["round"]))
    top, foot = neck
    throat = canvas.box(13, top, 18, foot + 2)
    whole = belly | throat
    glass = canvas.layer("glass", GLASS).paint(whole, 2)
    inner = whole.shrunk()
    glass.clear(inner)
    glass.paint(whole.rim() & canvas.where(canvas.x + canvas.y * 0.6 < 27), 3).paint((whole.edge(1, 0) | whole.edge(0, 1)), 1)
    if ramp:
        drink = inner.shrunk() & belly | inner & belly & canvas.where(canvas.y > level + 1)
        drink = drink & canvas.where(canvas.y >= level)
        liquid = canvas.layer("drink", ramp).paint(drink, banded(inflated(drink, 0.9), (0.3, 0.62, 0.9), first=2))
        tidy.swept(liquid)
        liquid.paint(drink.edge(0, -1) & canvas.where(canvas.y <= level + 1), 5)
        liquid.paint(drink.edge(0, 1) | drink.edge(1, 0), 1)
        low = drink.box
        for dx, dy in ((0.62, 0.55), (0.45, 0.78)):
            liquid.paint(canvas.pixels((round(low[0] + (low[2] - low[0]) * dx), round(low[1] + (low[3] - low[1]) * dy))), 5)
    shine = canvas.layer("shine", GLASS)
    left = inner.shrunk().edge(-1, 0) & belly
    box = belly.box
    shine.paint(left & canvas.where((canvas.y > box[1] + 2) & (canvas.y < box[1] + (box[3] - box[1]) * 0.62)), 5)
    shine.paint(canvas.box(14, top + 3, 14, foot), 5)
    lip = canvas.box(11, top - 1, 20, top + 1, round_=1)
    edged(canvas.layer("lip", GLASS).paint(lip, 4), lit=3, dark=1)
    stopper = canvas.box(13, top - 5, 18, top - 1)
    edged(canvas.layer("cork", CORK).paint(stopper, np.where(canvas.x < 16, 3, 2)).paint(canvas.box(14, top - 4, 15, top - 4), 4), lit=1)
    return canvas


POTIONS = {
    # A tear that falls slowly.
    "feather_fall": dict(ramp=("#44456b", "#7679a3", "#a5aacb", "#ced3e6", "#eceff8", "#ffffff", "#ffffff"), shape=[(16, 11), (19.4, 15), (23.4, 20.6), (22.6, 26.6), (16, 29.4), (9.4, 26.6), (8.6, 20.6), (12.6, 15)], level=17),
    # A wide cone that stands on the embers.
    "fire_resistance": dict(ramp=LAVA, shape=[(16, 11.6), (18.8, 13), (22.6, 20), (26.6, 26.4), (24.6, 29), (16, 29.2), (7.4, 29), (5.4, 26.4), (9.4, 20), (13.2, 13)], level=19),
    # A small ball on a long neck, as if it had leapt.
    "leaping": dict(ramp=("#06302c", "#0c5a45", "#158f5e", "#2fc678", "#7ce89a", "#c8f9c2", "#f6fff0"), shape=[(16, 16), (21.4, 17.6), (23.6, 22.4), (21.4, 27.4), (16, 29.2), (10.6, 27.4), (8.4, 22.4), (10.6, 17.6)], neck=(6, 17), level=20),
    # Broad shoulders and a narrow jaw.
    "poison": dict(ramp=("#14240f", "#28471a", "#447522", "#6fa62c", "#a8d23f", "#dcf07a", "#fbffd6"), shape=[(16, 12), (22.4, 12.6), (26.2, 16.4), (25, 21.4), (21.4, 24), (20.8, 28.6), (16, 29.2), (11.2, 28.6), (10.6, 24), (7, 21.4), (5.8, 16.4), (9.6, 12.6)], level=16),
    # A heart.
    "regeneration": dict(ramp=("#431036", "#7f1d55", "#c03272", "#ec5b8c", "#ff94ab", "#ffcdd0", "#fff3f0"), shape=[(16, 15), (19.4, 11.4), (24.4, 10.6), (27.4, 14.4), (26.4, 19.6), (21.6, 25), (16, 30), (10.4, 25), (5.6, 19.6), (4.6, 14.4), (7.6, 10.6), (12.6, 11.4)], level=14),
    # A square jug, heavy on its foot.
    "slowness": dict(ramp=("#171a2e", "#2c3150", "#474f76", "#687299", "#929cbc", "#c4cbdd", "#f0f3f8"), shape=[(10, 13), (16, 12), (22, 13), (25.4, 16), (26, 22), (25.6, 28), (22, 29.2), (16, 29.2), (10, 29.2), (6.4, 28), (6, 22), (6.6, 16)], level=17),
    # Slim, drawn out.
    "swiftness": dict(ramp=WATER, shape=[(16, 11), (19.6, 13), (21.6, 18), (21.2, 24), (19.4, 28.6), (16, 29.4), (12.6, 28.6), (10.8, 24), (10.4, 18), (12.4, 13)], level=15),
}
HONEY = ("#4a1d0b", "#8a430d", "#c97412", "#f0a11f", "#ffca48", "#ffe98d", "#fffbdc")


def stick():
    canvas = Canvas(32)
    limb = Limb([(4, 28.6), (10.4, 21.4), (18, 14.6), (26.6, 4.4)], (4, 4, 3.8, 3.6), sawn=True)
    limb.fork(0.56, [(21, 15), (24.6, 15.6)], (3, 2.6, 2.2))
    grain = limb.drawn(canvas, crotch=1)
    wood = canvas.layer("wood", RAW).paint(grain.shape, np.select([grain.across < -0.3, grain.across < 0.35], (4, 3), 2))
    edged(wood)
    tidy.swept(wood)
    for t in (0.24, 0.8):
        x, y = np.round(limb.at(t)).astype(int)
        wood.letters("22\n21", {"2": 2, "1": 1}, (x - 1, y - 1))
    return canvas


def feather():
    canvas = Canvas(32)
    white = ("#3d4560", "#7d88a6", "#b3bdd1", "#d9dfea", "#f1f4f8", "#ffffff")
    rib = Limb([(4, 28.4), (10.4, 21.6), (18, 13), (27.4, 3.4)], (1, 1, 1, 1))
    vane = Limb([(8.8, 23.4), (13, 18.8), (20, 11), (27.8, 3)], (4, 11, 11.4, 3)).drawn(canvas)
    # Two splits, where the barbs came apart.
    gaps = canvas.polygon((21, 20), (17, 15.6), (19.4, 20.4)) | canvas.polygon((10.4, 9.6), (15.6, 14.4), (12.2, 8.6))
    shape = (vane.shape - gaps).trimmed()
    plume = canvas.layer("vane", white).paint(shape, np.where(vane.across < 0, 4, 3))
    barb = (vane.far + 1.1 * abs(vane.across) * vane.half) % 6.6 < 1.2
    plume.paint(shape.shrunk() & canvas.where(barb), np.where(vane.across < 0, 3, 2))
    edged(plume, lit=2)
    tidy.swept(plume)
    quill = canvas.pixels(*traced(rib.curve))
    canvas.layer("rib", ("#4a3018", "#a07038", "#d6ab68", "#f4dca8")).paint(quill, 2).paint(quill - shape, 3).paint(quill.moved(0, 1) - quill - shape & canvas.where(canvas.x < 11), 0)
    return canvas


def quill():
    """A porcupine's: bands of black and ivory, and a point as fine as a needle."""
    canvas = Canvas(32)
    grain = Limb([(3.6, 28.6), (11, 21), (19.4, 12.4), (28.4, 2.6)], (2.4, 4.2, 4, 1)).drawn(canvas)
    dark = canvas.where((abs(grain.far - 9.5) < 2.6) | (abs(grain.far - 18.5) < 2.8) | (abs(grain.far - 28) < 2.6) | (grain.far < 1.6))
    ivory = canvas.layer("ivory", BONE).paint(grain.shape, np.select([grain.across < -0.1, grain.across < 0.45], (5, 4), 3))
    edged(ivory, lit=2, dark=1)
    tidy.swept(ivory)
    black = ("#0e0b12", "#241d2a", "#3f3546", "#675a6c")
    edged(canvas.layer("bands", black).paint(grain.shape & dark, np.where(grain.across < -0.1, 3, 2)), lit=1)
    canvas["bands"].paint(grain.shape.shrunk() & dark, 2)
    return canvas


def shears():
    """A single bow of spring steel, its two blades crossing nowhere: they slide one over the other."""
    canvas, iron = Canvas(32), HEADS["iron"]
    spring = Limb([(11.6, 15.4), (5, 19.4), (3.6, 25), (7.4, 28.6), (12.6, 27), (16, 20.6)], (3, 3, 3.2, 3.2, 3, 3)).drawn(canvas)
    edged(canvas.layer("spring", iron).paint(spring.shape, np.where(spring.across > 0, 3, 4)))
    for name, points, widths in (("under", ((15, 21), (20.6, 14.6), (28.6, 8)), (4, 6.4, 1)), ("over", ((10.6, 15.6), (16.4, 10), (26.6, 2.6)), (4, 6.4, 1))):
        grain = Limb(points, widths).drawn(canvas)
        blade = canvas.layer(name, iron).paint(grain.shape, np.where(grain.across < 0.1, 4, 3))
        edged(blade)
        inside = grain.shape.edge(1, 0) | grain.shape.edge(0, 1) if name == "over" else grain.shape.edge(-1, 0) | grain.shape.edge(0, -1)
        blade.paint(inside & canvas.where(grain.far > 3), 6)
        tidy.swept(blade, but=canvas.where(blade.tone >= 6))
        canvas.shaded_by(name, by=-1)
    for k, points in enumerate((((12, 15), (8, 17.2)), ((15, 22), (12.8, 26)))):
        wrap = Limb(points, (4.6, 4.6), sawn=True).drawn(canvas)
        grip = canvas.layer(f"grip {k}", LEATHER).paint(wrap.shape, np.where(wrap.far % 2.83 < 1.3, 1, np.where((wrap.across < 0) == (k == 1), 4, 3)))
        grip.paint(wrap.shape.edge(1, 0) | wrap.shape.edge(0, 1), 0)
    return canvas


def hay():
    """A sheaf: stalks that run together where the cord holds them, and ears that spread."""
    canvas = Canvas(32)
    straw = ("#38210c", "#6f4a14", "#a67a20", "#d2a835", "#edcf62", "#fbeb9f", "#fffbe0")
    knot, ends = np.array((12.4, 20.6)), ((15.4, 3.6), (20.4, 2.8), (25, 4.6), (28.2, 9), (28.8, 14), (26.4, 18))
    for k in (0, 5, 1, 4, 2, 3):
        end = np.array(ends[k])
        stalk = Limb([knot, knot + (end - knot) * 0.5 + (0, 0.4), end], (3, 5, 2.4)).drawn(canvas)
        layer = canvas.layer(f"ear {k}", straw).paint(stalk.shape, np.where(stalk.across < 0, 4, 3))
        layer.paint(stalk.shape.shrunk() & canvas.where((stalk.far % 4 < 1.6) & (stalk.far > 9)), 5)
        edged(layer, lit=2, dark=1)
        tidy.swept(layer, least=4)
        canvas.shaded_by(f"ear {k}", by=-1)
    for k, end in enumerate(((3.4, 24.6), (8.4, 29.4), (5, 28))):
        stalk = Limb([knot, end], (3.4, 4)).drawn(canvas)
        edged(canvas.layer(f"foot {k}", straw).paint(stalk.shape, np.where(stalk.across < 0, 4, 3)), lit=2, dark=1)
    tie = Limb([(9.6, 17.2), (15.6, 23.6)], (4, 4), sawn=True).drawn(canvas)
    cord = canvas.layer("cord", LEATHER).paint(tie.shape, np.where(tie.far % 2.83 < 1.2, 1, 4))
    cord.paint(tie.shape.edge(1, 0) | tie.shape.edge(0, 1), 0)
    return canvas.shaded_by("cord", by=-1)


def seeds():
    canvas = Canvas(32)
    husk = ("#33200d", "#694717", "#a17a28", "#ceab43", "#ebd277", "#fbf0b4", "#fffdea")
    for k, (x, y, turn) in enumerate(((7, 6, 40), (22.8, 6.2, -35), (16.4, 16, 50), (25, 17.4, 75), (6.8, 20.4, -20), (17.4, 25.6, 20))):
        middle, way = np.array((x, y)), np.array((np.cos(np.radians(turn)), np.sin(np.radians(turn))))
        # A drop: round where it grew, a point where it will sprout.
        seed = Limb([middle - way * 3.4, middle, middle + way * 5.4], (5, 7, 1)).drawn(canvas)
        layer = body(canvas, f"seed {k}", husk, seed.shape, cuts=(0.16, 0.55, 0.86, 0.97))
        groove = seed.shape.shrunk() & canvas.where((abs(seed.across) * seed.half < 0.6) & (seed.far > 3))
        layer.paint(groove, 2)
    return canvas


MAKES = {"bucket": bucket, "water_bucket": lambda: bucket(WATER), "lava_bucket": lambda: bucket(LAVA), "milk_bucket": lambda: bucket(MILK),
       "glass_bottle": flask, "honey_bottle": lambda: flask(HONEY, level=15), **{f"potion_of_{name}": lambda said=said: flask(**said) for name, said in POTIONS.items()},
       **{make.__name__: make for make in (stick, feather, quill, shears, hay, seeds)}}
CLEAR = (Excuse("broken_outline", "an empty flask is seen by its edge alone, whose inner side is measured with the outer"),)
PICTURES = {name: of_parts(make, f"{ITEMS}{name}.png", excused=CLEAR if name == "glass_bottle" else (), beside=among("apple", "iron_sword", "leather", "bread", "bow")) for name, make in MAKES.items()}
