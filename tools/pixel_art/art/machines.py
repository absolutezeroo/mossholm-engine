"""Cobblestone, and the machines built of it: the pistons, what carries a signal and what answers it, the furnace.

They are one workshop's: pale wood with iron on its corners, as the tools; cut stone round cobbles; and copper, for the wire is copper and
everything that carries a signal is made with it. A signal is heat: its copper is dark, and glows orange when it is on, as the wire's tint does.
Which way a machine faces and whether it is on are seen from ten blocks: an eye, a mouth or a socket, an arrow over it, and what glows.

The lamp and the block of signal were first a gem in a cage and hanks of wire, and the owner found both ugly: two drawings, where a lamp is glass
with light behind it, and a block of one matter wants one quiet matter."""
import numpy as np
from PIL import Image

from picture import Picture
from rules import Excuse
from workshop import MIDDLE, MOST, SIDE, Work, X, Y, beside, boards, cobbles, from_, inlay, leaded, panel, round_, uneven, within
import relief as R

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"

# Stones of (x, y, half width, half height, turn): a whole panel, one under a plate of eight rows, one over a base, one over an arch.
FULL = ((7.5, 7, 4.9, 3.9, -20), (17, 6, 4.6, 3.6, 10), (25.5, 7.5, 4.4, 4.2, -30), (5.5, 15.5, 3.6, 4.2, 20), (14, 14.5, 4.7, 4.2, -25), (23, 16, 4.8, 4.0, 15),
        (8.5, 24.5, 5.0, 3.9, 10), (18.3, 23.8, 4.5, 4.3, -30), (27, 25, 3.6, 4.3, 10), (29.5, 15.8, 2.4, 3.3, 0), (13, 29.5, 4, 2.2, 0), (23, 29.5, 4, 2.4, 0),
        (2.5, 22, 2, 3, 0))
LOW = ((7, 14, 4.8, 4.2, -20), (17, 14, 4.8, 3.9, 12), (26, 14.5, 4.0, 4.3, -25), (5.5, 22.5, 3.7, 4.0, 15), (13.3, 21.9, 4.3, 3.9, -25), (22, 22.4, 4.5, 4.0, 10),
       (29, 23, 2.7, 3.7, 0), (8.7, 29, 4.6, 3.0, 5), (18, 29, 4.4, 3.0, -8), (26.5, 29.2, 4.3, 2.9, 0))
HIGH = ((7, 7, 4.8, 3.9, -15), (16.6, 6.4, 4.5, 3.6, 10), (25.6, 7.3, 4.4, 4.1, -25), (5.4, 14.6, 3.5, 3.9, 10), (13.8, 14.2, 4.6, 4.0, -20), (23.3, 14.9, 4.9, 3.9, 12),
        (30, 14, 2, 3, 0))
OVER_ARCH = ((7, 6, 4.8, 3.4, -15), (16.6, 5.6, 4.5, 3.2, 10), (25.6, 6.3, 4.4, 3.5, -25), (4.4, 13.5, 3, 3.6, 10), (27.6, 13.6, 3, 3.6, -10))
# Those of the block itself: they go on from block to block.
FIELD = ((4.5, 4, 5.0, 4.1, -25), (14.6, 3.6, 4.6, 3.8, 15), (24.7, 4.6, 4.8, 4.3, -30), (31.2, 11.3, 3.9, 3.7, 20), (9.2, 11.6, 4.7, 4.0, -15), (19.4, 12.2, 5.1, 4.3, -25),
         (2.3, 19.3, 4.9, 4.0, 10), (12.6, 20.2, 4.4, 4.4, -30), (22.8, 20.4, 4.7, 3.9, 12), (30.2, 26.6, 4.9, 4.1, -20), (7.6, 27.4, 4.5, 3.7, -25), (17.4, 28.0, 4.6, 3.9, 15))


def _cobblestone():
    tone = cobbles(3, FIELD, tone=3.75, much=1.85, goes_on=True)
    # The ground between the stones is in the shade, not black: a wall of it would be a net.
    return Work().lay(np.ones((SIDE, SIDE), bool), "stone", np.clip(np.where(tone < 2, 2 - (2 - tone) * 0.55, tone), 0.6, 7)).image()


def _slab(seed=41):
    """Cut and polished, one piece a block."""
    work = Work("pale", 4.2, 1.0)
    work.add(work.there, 0.55 * uneven(seed, 3.4, 1.0)).add(work.there, 0.25 * uneven(seed + 1, 1.2, 0.7))
    for place, tone in (((0, 0, 31, 0), 6), ((0, 0, 0, 31), 5.6), ((0, 31, 31, 31), 1.4), ((31, 0, 31, 31), 1.8)):
        work.plate(*place, "pale", tone, 1, 0)
    return work


# The pistons. Their sides are drawn with the front up, then turned, one picture a side: a look names a picture and never turns it.
TURNS = {"": 0, "_down": 2, "_left": 1, "_right": 3}


def _edge_of_plate(work):
    """The eight first rows: what is seen of the plate from the side, the same on the body and on the head that leaves it."""
    boards(work, 0, 0, 31, 7, [], 11, 2.0, 4.6)
    work.plate(0, 0, 31, 0, "wood", 6, 2.0, 0).plate(0, 7, 31, 7, "wood", 1.6, 1.5, 0)
    for x in (0, 14, 28):
        work.plate(x, 0, x + 3, 7, "iron", 4.7, 2.7).rivet(x + 1, 3)
    return work


def _piston_side(turn):
    work = _edge_of_plate(panel(LOW, 21, top=9, turn=turn).plate(2, 10, 29, 10, "stone", 1, 0.0).plate(0, 8, 31, 8, "stone", 0.2, 0.0, 0))
    return work.corner(0, 31).corner(31, 31).image(turn)


def _piston_arm(turn):
    """Under the plate, the rod: polished iron, eight pixels across from the twelfth column. What is beside it is never seen."""
    across = np.array([1.2, 3.2, 5.4, 6.8, 5.6, 4.4, 3.0, 1.4])[(X - 12) % 8]
    work = Work("iron").lay(np.ones((SIDE, SIDE), bool), "iron", across)
    for y in (9, 20):
        work.lay(within(0, y, 31, y + 2), "dark", across - 0.6)
    return _edge_of_plate(work.plate(0, 8, 31, 8, "void", 2, 0, 0)).image(turn)


def _piston_plate():
    work = boards(Work("wood", 4), 0, 0, 31, 31, [7, 15, 23], 31, 1.0)
    for x, y0, y1 in ((19, 0, 6), (9, 8, 14), (23, 16, 22), (12, 24, 31)):
        work.plate(x, y0, x, y1, "wood", 1.4, 0.3)
    for place, tone in (((0, 0, 31, 0), 6.2), ((0, 0, 0, 31), 5.6), ((0, 31, 31, 31), 1.8), ((31, 0, 31, 31), 2.2)):
        work.plate(*place, "wood", tone, 1, 0)
    return work.corners(7)


def _piston_top():
    """The end of the rod comes through."""
    work = _piston_plate().lay(round_(5.3), "iron", 4.5, 2.2, 1).lay(round_(3.2), "iron", 5, 3.2, 1)
    return work.plate(14, 14, 17, 17, "iron", 3.6, 2.4).image()


# (x, y, half width, half height) of what runs into one pool.
POOL = ((15.5, 15.5, 9.2, 8.6), (8.2, 9.5, 4.6, 4.2), (23.3, 9, 4.9, 4.5), (23.6, 22.3, 4.6, 4.7), (8.3, 22.6, 5, 4.3), (15.5, 6.3, 4, 2.9), (6, 16, 3, 3.2),
        (26, 15.6, 2.6, 3.2), (15, 25.6, 4, 3.2))


def _piston_top_sticky():
    """A thick pool of slime over the plate; its shade falls on the wood, its thin edges let the light through."""
    work = _piston_plate()
    fine_y, fine_x = (np.mgrid[:R.N, :R.N] + 0.5) / R.FINE - 0.5
    thick = np.zeros((R.N, R.N))
    for x, y, wide, high in POOL:
        thick = thick + np.exp(-1.5 * (((fine_x - x + 0.35 * R.rough(5, 2)) / wide) ** 2 + ((fine_y - y + 0.35 * R.rough(6, 2)) / high) ** 2) ** 1.5)
    small = lambda field: field.reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3))
    light = R.lit(R.soft(3.2 / (1 + np.exp(-(thick - 0.42) * 9)) + 2.4 * np.minimum(thick, 1.5), 0.6), 0, 0.95, 0.1, 0.3)
    pool = small(thick - 0.42) > 0
    light = (light - light[pool].mean()) / light[pool].std()
    work.add(np.roll(np.roll(pool, 1, 0), 1, 1) & ~pool, -2.2)
    work.lay(pool, "slime", 3.3 + 1.1 * light + 0.9 * (1.25 - small(np.minimum(thick, 1.7))) + 0.3 * uneven(8, 2, 1.6), 2.0)
    for x, y, long in ((9, 8, 3), (22, 7, 3), (13, 13, 4), (23, 20, 2), (7, 21, 2)):
        work.tone[y, x:x + long], work.tone[y + 1, x] = 7, 6.6
    return work.image()


def _piston_inner():
    """What the plate leaves as it goes out: the iron collar the rod slides in."""
    work = panel(FULL, 7).corners().plate(6, 6, 25, 25, "stone", 0.6, 0, 0).plate(7, 7, 24, 24, "iron", 4.3, 2.4).plate(11, 11, 20, 20, "void", 1, 0, 0.4)
    work.plate(11, 11, 20, 11, "void", 0, 0, 0).plate(11, 20, 20, 20, "void", 4, 0, 0).plate(20, 12, 20, 20, "void", 3, 0, 0)
    for x in (8, 22):
        for y in (8, 22):
            work.rivet(x, y)
    return work.image()


def _furnace_side():
    """Cobbles over a course of pale stone."""
    work = panel(HIGH, 13)
    work.plate(0, 18, 31, 18, "stone", 0.8, 0, 0).plate(0, 19, 31, 31, "pale", 4.2, 2.2).add(Y >= 19, 0.6 * uneven(4, 3, 0.9))
    return work.plate(0, 31, 31, 31, "pale", 1.5, 2.2, 0).plate(15, 20, 15, 30, "pale", 1.3, 1.5).image()


def _furnace_front(lit):
    """An arch of cut stone, a mouth with a grate."""
    work = panel(OVER_ARCH, 13)
    work.plate(0, 18, 31, 31, "pale", 4.2, 2.2).plate(0, 17, 31, 17, "stone", 0.8, 0, 0).add(Y >= 18, 0.6 * uneven(4, 3, 0.9)).plate(0, 31, 31, 31, "pale", 1.5, 2.2, 0)
    arch = within(6, 10, 25, 28) & ((Y >= 17) | (np.hypot(X - MIDDLE, (Y - 17) * 1.3) <= 10))
    mouth = within(9, 13, 22, 27) & ((Y >= 18) | (np.hypot(X - MIDDLE, (Y - 18) * 1.25) <= 7))
    work.lay(arch, "pale", 4.6, 2.8, None).add(arch & (Y < 17) & (np.degrees(np.arctan2(17 - Y, X - MIDDLE)) % 36 < 5.5), -2.0)
    work.add(arch & (Y >= 17) & ((Y - 17) % 4 == 0), -1.6).lay(mouth, "void", 0.8).lay(mouth & ((Y <= 14) | (X == 9)), "void", 0)
    if lit:
        for x, high in enumerate((4, 7, 5, 8, 6, 9, 7, 6, 9, 5, 8, 6, 7, 4), 9):
            work.lay(mouth & (X == x) & (Y >= 26 - high), "hot", 2.2 + np.minimum(5, (Y - (26 - high)) * 0.9), 0, 1)
        # Before the fire the grate is a shadow, and its rods stop under the bar.
        return _grate(work, 23, 1).plate(9, 23, 22, 23, "iron", 1.2, 1, 0).glowing(np.hypot(X - MIDDLE, (Y - 20) * 0.9), 13)
    return _grate(work.plate(9, 23, 22, 23, "iron", 2.2, 1, 0), 22, 3).image()


def _grate(work, top, tone):
    for x in (10, 13, 16, 19, 22):
        work.plate(x, top, x, 26, "iron", tone, 1, 0)
    return work


def _observer_front():
    """An eye of glass in a ring of copper."""
    work = panel(FULL, 17).lay(round_(12.4), "stone", 0.6).lay(round_(11.6), "copper", 4.6, 2.4, 1).lay(round_(9.2), "copper", 2.2, 1.2, 1)
    far = np.hypot(X - MIDDLE, Y - MIDDLE)
    work.lay(far <= 8.5, "glass", 1.3 + 2.2 * np.clip((X + Y - 31) / 12 + 0.3, -0.4, 1.3)).lay(round_(4.4), "void", 0.6)
    work.lay((far > 7.5) & (far <= 8.5) & (X + Y > 34), "glass", 5)
    for x, y, long in ((10, 10, 4), (9, 11, 4), (9, 12, 2), (10, 9, 2)):
        work.lay(within(x, y, x + long - 1, y), "glass", 7)
    work.lay(within(20, 19, 20, 19) | within(19, 20, 19, 20), "glass", 5)
    for x, y in ((15, 4), (15, 26), (4, 15), (26, 15)):
        work.rivet(x, y, "copper")
    return work.image()


def _observer_back(on):
    """A socket: where what the eye has seen comes out."""
    work = panel(FULL, 19).plate(8, 8, 23, 23, "stone", 0.6, 0, 0).plate(9, 9, 22, 22, "copper", 4.5, 2.2).plate(12, 12, 19, 19, "copper", 1, 0, 0.4)
    work.lay(round_(3.6), "hot" if on else "cold", 4.6 if on else 3.4, 1.6, 0.9)
    for x in (10, 20):
        for y in (10, 20):
            work.rivet(x, y, "copper")
    work.tone[14, 14:16], work.tone[15, 14] = 7, 7 if on else 6
    return work.glowing(np.hypot(X - MIDDLE, Y - MIDDLE), 11) if on else work.image()


def _observer_side():
    """The pipe from the eye to the socket, held by three straps."""
    work = panel(FULL, 23).plate(0, 11, 31, 20, "stone", 0.5, 0, 0).plate(0, 12, 31, 19, "dark", 3.2, 1).add(within(0, 12, 31, 19), 0.5 * uneven(8, 6, 0.7))
    for y, tone in enumerate((2.2, 4.4, 6.2, 5, 3.6, 2), 13):
        work.plate(0, y, 31, y, "copper", tone, 1.0, 0)
    for x in (4, 14, 24):
        work.plate(x, 11, x + 3, 20, "iron", 4.6, 2.4).rivet(x + 1, 12).rivet(x + 1, 18)
    return work.image()


def _observer_top():
    """An arrow with a ridge, from the eye to the socket."""
    arrow = (within(0, 5, 31, 16) & (abs(X - MIDDLE) <= (Y - 5) * 0.86 + 0.6)) | (within(0, 17, 31, 27) & (abs(X - MIDDLE) <= 3.6))
    work = panel(FULL, 29).lay(beside(arrow) & ~arrow, "stone", 0.7)
    return work.lay(arrow, "copper", np.where(X < 16, 5.0, 3.5), 2.0, 0.55).add(arrow, 0.35 * uneven(2, 3, 1.4)).image()


def _dropper_front():
    """A mouth of iron, and the slope things slide down."""
    work = panel(FULL, 37).plate(5, 7, 26, 26, "stone", 0.6, 0, 0).plate(6, 8, 25, 25, "iron", 4.2, 2.4).plate(9, 11, 22, 22, "void", 0.6, 0, 0)
    for y, tone in enumerate((5.2, 3.6, 2.8, 2.2, 1.6), 18):
        work.plate(9, y, 22, y, "dark", tone, 0, 0)
    work.plate(9, 11, 22, 12, "void", 0, 0, 0).plate(9, 11, 9, 22, "void", 0, 0, 0).plate(22, 13, 22, 22, "dark", 3, 0, 0)
    for x in (7, 23):
        for y in (9, 23):
            work.rivet(x, y)
    return work.image()


def _hopper_outside():
    """Riveted sheets, darker as they go down."""
    work = Work("dark", 3.3, 1.0)
    work.add(work.there, 0.45 * uneven(12, 7, 1.2)).add(work.there, -0.9 * (Y - MIDDLE) / 16)
    work.plate(0, 0, 31, 5, "dark", 4.6, 2.2).plate(0, 26, 31, 31, "dark", 3.4, 2.2).plate(0, 12, 31, 12, "dark", 1.2, 0.3, 0).plate(15, 13, 15, 25, "dark", 1.2, 0.3, 0)
    for y, columns, matter in ((2, (2, 10, 20, 28), "iron"), (28, (2, 10, 20, 28), "dark"), (8, (3, 11, 18, 27), "dark")):
        for x in columns:
            work.rivet(x, y, matter)
    return work.image()


def _hopper_top():
    """Steps down to a hole."""
    work = Work("dark", 4.4, 3.0)
    work.add(work.there, 0.35 * uneven(14, 5, 1.5))
    for step, (at, tone) in enumerate(((4, 2.9), (6, 2.2), (8, 1.5))):
        work.plate(at, at, 31 - at, 31 - at, "dark", tone, 2 - step)
    work.plate(10, 10, 21, 21, "void", 1.0, -1.2, 0.6)
    for x in (1, 15, 29):
        for y in (1, 15, 29):
            if (x, y) != (15, 15):
                work.rivet(x, y)
    return work.image()


def _stick():
    """Four pixels across, twenty high: where the blocks' boxes take their pictures from."""
    work = Work("wood", 4)
    work.takes[:] = 0
    work.there[:] = False
    for y in range(12, SIDE):
        for i, tone in enumerate((5.6, 4.6, 3.2, 1.5)):
            work.tone[y, 14 + i] = tone + (0.9 if (y * 7 + i * 3) % 11 < 3 else 0) - (0.8 if (y * 5 + i) % 13 < 2 else 0)
            work.there[y, 14 + i] = True
    return work


def _rows(work, top, matter, rows):
    for y, row in enumerate(rows, top):
        work.lay(within(14, y, 17, y), matter, 0)
        work.tone[y, 14:18] = row
    return work


def _torch(on):
    """A stick, and a head of wound wire that glows; lit, with its light round it."""
    work = _rows(_stick(), 16, "copper", ((6, 6, 4, 2), (4, 4, 2, 2)))
    _rows(work, 12, "hot" if on else "cold", ((6, 7, 7, 5), (7, 7, 7, 5), (6, 7, 7, 5), (6, 6, 5, 5)) if on else ((5, 5, 5, 3), (5, 5, 3, 3), (5, 3, 3, 1), (3, 3, 1, 1)))
    if on:
        corners = ((X == 12) | (X == 19)) & ((Y == 10) | (Y == 16))
        light = within(12, 10, 19, 16) & ~within(14, 12, 17, 31) & ~corners
        work.lay(light, "hot", 4).lay(light & ~within(13, 11, 18, 15), "hot", 2.6)
        work.there |= light
    return work.image()


def _lever():
    return _rows(_stick(), 12, "copper", ((6, 6, 5, 4), (7, 6, 5, 3), (6, 5, 4, 3), (5, 4, 3, 2), (2, 2, 1, 1))).image()


# The wire, white: its block colours it, the brighter the stronger the signal. Two strands that turn round one another, eight rows a turn.
STRANDS = ("bdec.", ".bdec", ".acee", "aaace", "ddaac", "eedaa", "eeda.", "bedb.")
GREYS = {"a": 95, "b": 140, "c": 185, "d": 220, "e": 255}


def _white(grey, mask):
    return Image.fromarray(np.where(mask[..., None], np.dstack([grey, grey, grey, np.full_like(grey, 255)]), 0).astype(np.uint8))


def _wire(start):
    grey = np.zeros((SIDE, SIDE), int)
    for y in range(SIDE):
        for x, letter in enumerate(STRANDS[(y + start) % 8], 13):
            grey[y, x] = GREYS.get(letter, 0)
    return _white(grey, grey > 0)


def _knot():
    """Where wires meet, and where one ends: a small coil."""
    far = np.hypot(X - MIDDLE, Y - MIDDLE)
    turn = far % 3.1
    grey = np.where(turn < 1, 110, np.where(turn < 2.1, 225, 175)) - 45 * ((X - MIDDLE) * 0.55 + (Y - MIDDLE) * 0.85) / 6
    grey = np.where(far < 1.2, 120, grey) - 45 * (far > 5.6)
    steps = np.array((90, 120, 150, 185, 220, 255))
    return _white(steps[abs(grey[..., None] - steps).argmin(-1)], far <= 6.3)


def _lamp(on):
    """A leaded window of lozenges: a wall of lamps is a window, not a row of boxes."""
    lines = ~within(1, 1, 30, 30) | (abs((X + Y + 1) % 16 - 8) < 1) | (abs((X - Y) % 16 - 8) < 1)
    return leaded(lines, on).image()


def _signal_block():
    """One matter, dark in its middle, the heat gathered at its edges."""
    far = ((abs(X - MIDDLE) / MIDDLE) ** 3 + (abs(Y - MIDDLE) / MIDDLE) ** 3) ** (1 / 3)
    heat = 1.1 + 4.9 * np.clip((far - 0.12) / 0.9, 0, 1) ** 1.35
    return Work().lay(np.ones((SIDE, SIDE), bool), "ember", heat + 0.62 * uneven(5, 0.62, 0.55) + 0.3 * uneven(9, 1.9, 1.5)).image()


# Where a wire is joined to a plate: front, back, left, right.
PADS = ((13, 0, 18, 1), (13, 30, 18, 31), (0, 13, 2, 18), (29, 13, 31, 18))


def _wired(work, on):
    """The pads; then, if it is on, the light of what is hot."""
    for place in PADS:
        work.plate(*place, "hot" if on and place[0] == 13 else "copper", 4.6, 1.6)
    return work.glowing(from_(work.is_("hot")), 2.3, 0.45) if on else work.image()


def _repeater(on):
    """An arrow let into the slab: the line its torches stand on, and its two barbs."""
    line = within(14, 8, 17, 28)
    barbs = within(0, 9, 31, 19) & (abs(abs(X - MIDDLE) - ((Y - 9) * 0.8 + 3.0)) <= 1.7)
    work = inlay(_slab(), barbs, "hot" if on else "copper", 4.2 if on else 4.6)
    inlay(work, line | within(13, 3, 18, 8), "hot" if on else "cold", 4.4 if on else 2.4)
    for x, more in enumerate((-0.8, 0.9, 0.4, -1.2), 14):
        work.add(line & (X == x), more)
    return _wired(work, on)


def _comparator(on):
    """A triangle between its three torches, glass in its middle."""
    sides = within(0, 7, 31, 24) & (abs(abs(X - MIDDLE) - (Y - 7) * 0.36) <= 1.3)
    feet = ((13, 3, 18, 8), (7, 21, 12, 26), (19, 21, 24, 26))
    work = inlay(_slab(43), sides | within(7, 23, 24, 25) | within(*feet[0]) | within(*feet[1]) | within(*feet[2]), "hot" if on else "copper", 4.4)
    glass = within(0, 12, 31, 21) & (abs(X - MIDDLE) <= (Y - 8) * 0.36 - 1.6)
    work.lay(glass, "glass", 2.4 + 0.9 * np.clip((20 - Y) / 8 + (MIDDLE - X) / 8, -1, 1.6))
    for x0, y0, x1, y1 in feet:
        work.plate(x0, y0, x1, y1, "hot" if on else "cold", 3.4, 0, 0).plate(x0, y0, x1, y0, "hot" if on else "copper", 1, 0, 0)
    return _wired(work, on)


def _picture(name, draw, kind, *near):
    return Picture(f"{BLOCKS}{name}.png", draw, kind=kind, beside=tuple(f"{BLOCKS}{other}.png" for other in near), excused=MATTERS if name in MANY else ())


MATTERS = (Excuse("excessive_palette", "a machine is four or five matters in one face, and each has its own tones", most=MOST),)
MANY = {"piston_top_sticky", "piston_inner", *(f"piston_{part}{way}" for part in ("side", "arm") for way in TURNS), "furnace_front", "furnace_front_on", "observer_front",
        "observer_back", "observer_back_on", "observer_side", "dropper_front", "repeater_on", "comparator_on"}


_FACES = {
    "piston_top": (_piston_top, "piston_side", "oak_planks"),
    "piston_top_sticky": (_piston_top_sticky, "piston_top", "slime_block"),
    "piston_bottom": (lambda: panel(FULL, 5).corners().image(), "piston_side", "cobblestone"),
    "piston_inner": (_piston_inner, "piston_side", "piston_arm"),
    **{f"piston_side{way}": (lambda turn=turn: _piston_side(turn), "piston_top", "cobblestone") for way, turn in TURNS.items()},
    **{f"piston_arm{way}": (lambda turn=turn: _piston_arm(turn), "piston_top", "piston_inner") for way, turn in TURNS.items()},
    "furnace_top": (lambda: panel(FULL, 9).image(), "furnace_side", "cobblestone"),
    "furnace_side": (_furnace_side, "furnace_top", "smooth_stone"),
    "furnace_front": (lambda: _furnace_front(False), "furnace_side", "furnace_top"),
    "furnace_front_on": (lambda: _furnace_front(True), "furnace_front", "furnace_side"),
    "observer_front": (_observer_front, "observer_side", "observer_top"),
    "observer_back": (lambda: _observer_back(False), "observer_side", "observer_top"),
    "observer_back_on": (lambda: _observer_back(True), "observer_back", "observer_side"),
    "observer_side": (_observer_side, "observer_front", "observer_top"),
    "observer_top": (_observer_top, "observer_front", "observer_side"),
    "dropper_front": (_dropper_front, "furnace_side", "furnace_top"),
    "hopper_outside": (_hopper_outside, "hopper_top_filled", "iron_block"),
    "hopper_top_filled": (_hopper_top, "hopper_outside", "iron_block"),
    "redstone_lamp": (lambda: _lamp(False), "redstone_lamp_on", "redstone_block"),
    "redstone_lamp_on": (lambda: _lamp(True), "redstone_lamp", "redstone_block"),
    "redstone_block": (_signal_block, "redstone_lamp", "copper_block"),
    "repeater": (lambda: _repeater(False), "smooth_stone", "comparator"),
    "repeater_on": (lambda: _repeater(True), "repeater", "comparator_on"),
    "comparator": (lambda: _comparator(False), "smooth_stone", "repeater"),
    "comparator_on": (lambda: _comparator(True), "comparator", "repeater_on"),
}
_THIN = {"lever": _lever, "redstone_torch": lambda: _torch(True), "redstone_torch_off": lambda: _torch(False), "redstone_dust_dot": _knot,
         "redstone_dust_line0": lambda: _wire(0), "redstone_dust_line1": lambda: _wire(4)}
PICTURES = {
    "cobblestone": _picture("cobblestone", _cobblestone, "block", "stone", "andesite"),
    "smooth_stone": _picture("smooth_stone", lambda: _slab().image(), "face", "stone", "cobblestone"),
} | {name: _picture(name, draw, "face", *near) for name, (draw, *near) in _FACES.items()} | {name: _picture(name, draw, "plant") for name, draw in _THIN.items()}
