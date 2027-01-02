"""The blocks of the packs `examples` and `examples_bank`: what sells, what counts, what joins, what carries, what is locked.

Ten of them wore one grey plate in ten colours, and nobody could tell a kiosk from a cable. Each says now what it is for: an awning over what is
sold, a window with a grille, a slot for the coins, pictures on a wall. They are of the same workshop as the machines (`art/machines.py`): pale wood
and iron; what is sold adds its cloth or its paint, which is the colour the block has on maps.

Most of these blocks face no way: their four sides are one picture, and the stripes of an awning meet at the corners and over the top."""
import numpy as np

from picture import Picture
from rules import Excuse
from workshop import MIDDLE, SIDE, Work, X, Y, boards, round_, uneven, within

FIRST = "content/examples/assets/textures/blocks/"
BANK = "content/examples_bank/assets/textures/blocks/"
SURVIVAL = "content/mossholm_survival/assets/textures/blocks/"

# How far a stripe of an awning goes from the middle of a side: whole ones, and half a one at each corner.
STRIPE = 8


def _framed(matter, seed, tone=4.2, joints=(7, 15, 23)):
    """Upright boards between four beams of pale wood."""
    work = boards(Work("wood", 2), 3, 3, 28, 28, list(joints), seed, 0.0, tone, matter, upright=True)
    for x0, y0, x1, y1, seed in ((0, 0, 31, 2, 5), (0, 29, 31, 31, 6)):
        boards(work, x0, y0, x1, y1, [], seed, 2.0, 4.8)
    for x0 in (0, 29):
        boards(work, x0, 3, x0 + 2, 28, [], 7 + x0, 2.0, 4.4, upright=True)
    return work.add(within(3, 3, 28, 3) | within(3, 3, 3, 28), -0.9)


def _bottom():
    """What stands on the ground: boards, and the two beams under them."""
    work = boards(Work("wood", 3), 0, 0, 31, 31, [7, 15, 23], 51, 0.0, 3.4)
    for x in (3, 24):
        boards(work, x, 0, x + 4, 31, [], 52 + x, 1.6, 3.8, upright=True).rivet(x + 1, 3).rivet(x + 1, 27)
    return work.image()


def _stripes(along):
    """Which stripe each pixel is of, counted from the middle; the coloured ones are odd, and one is at each corner."""
    return ((abs(along - MIDDLE) + STRIPE / 2) // STRIPE).astype(int)


def _awning(work, colour, low=9):
    """Cloth that hangs over a side: each stripe ends in a round, and throws its shade on what is under it."""
    at = (X - 4) % STRIPE
    ends = low + np.array((-2, -1, 0, 0, 0, 0, -1, -2))[at]
    cloth = Y <= ends
    for by, much in ((1, -1.8), (2, -1.1), (3, -0.6)):
        work.add(np.roll(cloth, by, 0) & ~np.roll(cloth, by - 1, 0) & ~cloth, much)
    tone = np.select([Y == 0, Y <= 2, Y <= 5], [6.2, 5.3, 4.7], 4.1) + np.array((0.3, 0.6, 0.4, 0, 0, -0.2, -0.5, -0.9))[at]
    tone = np.where(Y == ends, tone - 1.5, tone)
    odd = _stripes(X) % 2 == 0
    return work.lay(cloth & odd, colour, tone, 3).lay(cloth & ~odd, "cream", tone, 3)


def _canopy(colour):
    """The awning from above: four slopes that meet in a pole's knob, each striped as the side it hangs over."""
    across, down = X - MIDDLE, Y - MIDDLE
    level = abs(down) >= abs(across)
    odd = _stripes(np.where(level, X, Y)) % 2 == 0
    # Lit from the upper left: the slope of each side has its own light, and a seam runs down each edge between two.
    light = np.select([level & (down < 0), ~level & (across < 0), ~level], [5.7, 4.9, 3.5], 2.8) + 0.2 * uneven(61, 2.2, 1.4)
    work = Work("cream", 4)
    work.takes[:] = 0
    work.lay(~odd, "cream", light).lay(odd, colour, light)
    seam = abs(abs(across) - abs(down)) < 0.5
    work.lay(seam, colour, 1.4).add(np.roll(seam, 1, 1) & ~seam & (across + down < 2), 0.5)
    work.add((X == 0) | (Y == 0), 0.8).add((X == 31) | (Y == 31), -0.8)
    work.add(round_(4.0, 16.5, 16.5), -1.2)
    return work.lay(round_(2.6), "gold", 3.6, 2.0, 1.0).lay(within(14, 14, 15, 15), "gold", 6.6).image()


def _counter(work, top, seed):
    """What the seller leans on, and the boards under it."""
    boards(work, 0, top, 31, 31, [7, 15, 23], seed, 0.0, 4.0, upright=True)
    boards(work, 0, top, 31, top + 2, [], seed + 1, 2.4, 5.2)
    work.add(within(0, top + 3, 31, top + 3), -1.6).add(within(0, top + 4, 31, top + 4), -0.7)
    boards(work, 0, 29, 31, 31, [], seed + 2, 1.8, 4.2)
    for x in (1, 28):
        work.rivet(x, top + 1).rivet(x, 29)
    return work


def _posts(work, top, low):
    for x in (0, 29):
        boards(work, x, top, x + 2, low, [], 71 + x, 2.0, 4.2, upright=True)
    return work


INSIDE = ("old wood", 1.3)
ROLL = ("..aaaab...", ".abbbbcb..", "abcaabbcb.", "abaddabcb.", "abaddabcb.", "abcaabbcb.", ".abbbbcbaa", "..cccccbbc")
TICKET_ROLL = {"a": ("cream", 6), "b": ("cream", 5), "c": ("cream", 3.2), "d": ("cream", 0.6)}
COINS = ("......vuus", "......qqqq", "......vuus", "vuus..qqqq", "qqqq..vuus", "vuus..qqqq", "qqqq..vuus")
GOLD = {"q": ("gold", 0.6), "s": ("gold", 2), "t": ("gold", 3), "u": ("gold", 5), "v": ("gold", 6.6)}


def _stall_side():
    """How many tickets? A roll of them on the counter, and the coins they cost."""
    work = Work(*INSIDE).add(Y < 20, 0.5 * uneven(81, 4, 0.7))
    _posts(_counter(work, 20, 82), 8, 19)
    work.hung(ROLL, TICKET_ROLL, 5, 12).hung(COINS, GOLD, 17, 13)
    return _awning(work, "ochre").image()


APPLE = ("..g..", ".rfr.", "rffrd", "rrrrd", ".rdd.")
FRUITS = {"g": ("green", 3), "r": ("ember", 2.6), "f": ("ember", 6), "d": ("ember", 0.6), "o": ("gold", 2), "p": ("gold", 5), "q": ("gold", 0), "l": ("green", 4.6), "m": ("green", 6.6), "n": ("green", 2)}
ORANGE = ("..n..", ".opo.", "oppoq", "ooooq", ".oqq.")
CABBAGE = (".mml.", "mllln", "mllln", "llnln", ".lnn.")


def _market_side():
    """Forty offers in rows: crates of everything, leaning towards who buys."""
    work = Work(*INSIDE)
    _posts(work, 8, 31)
    for top, seed, heap in ((11, 91, ((APPLE, 4), (APPLE, 9), (ORANGE, 18), (ORANGE, 23))),
                            (21, 94, ((CABBAGE, 4), (CABBAGE, 9), (APPLE, 18), (APPLE, 23)))):
        for picture, x in heap:
            for j, row in enumerate(picture):
                for i, letter in enumerate(row):
                    if letter != ".":
                        work.lay(within(x + i, top + j, x + i, top + j), *FRUITS[letter])
        front = top + 4
        boards(work, 3, front, 28, front + 5, [front + 3], seed, 2.2, 4.8)
        work.plate(15, front, 16, front + 5, "wood", 3.2, 2.8).add(within(3, front + 5, 28, front + 5), -1.2)
        for x in (4, 26):
            work.rivet(x, front + 1)
    return _awning(work, "green").image()


def _booth_side():
    """Tickets are sold at a window, through a grille, by lamplight."""
    work = _framed("plum", 101)
    arch = lambda wide, top: within(0, top, 31, 21) & (((Y >= top + wide) & (abs(X - MIDDLE) <= wide)) | (np.hypot(X - MIDDLE, Y - top - wide) <= wide))
    frame, hole = arch(9.5, 5), arch(7.5, 7)
    work.add(np.roll(np.roll(frame, 1, 0), 1, 1) & ~frame, -1.5)
    work.lay(frame, "wood", 5, 2.2, 1).lay(hole, "lit amber", 3.0 + 2.4 * np.clip((Y - 7) / 10, 0, 1) - 0.3 * abs(X - MIDDLE) / 3)
    work.add(hole & ~np.roll(hole, 1, 0), -1.6).add(hole & ~np.roll(hole, 1, 1), -1.1)
    bars = hole & (((X - 9) % 4 == 2) | (Y == 13)) & (Y <= 18)
    work.lay(bars, "dark", np.where(Y == 13, 4.6, 2.6))
    boards(work, 4, 21, 27, 23, [], 104, 3.2, 5.4).add(within(4, 24, 27, 24) & work.is_("plum"), -1.6)
    return work.hung(("aaaaaaa", "abbabba", "aaaaaac"), {"a": ("cream", 6), "b": ("plum", 3), "c": ("cream", 3.4)}, 12, 19).image()


def _roof(matter, seed):
    """Boards from above, a beam all round them."""
    work = boards(Work("wood", 3), 3, 3, 28, 28, [9, 15, 22], seed, 0.0, 4.4, matter)
    for place, upright in (((0, 0, 31, 2), False), ((0, 29, 31, 31), False), ((0, 3, 2, 28), True), ((29, 3, 31, 28), True)):
        boards(work, *place, [], seed + place[0] + place[1], 2.0, 4.8, upright=upright)
    return work.add(within(3, 3, 28, 3) | within(3, 3, 3, 28), -0.9).corners(6)


VIEWS = (
    # A hill under the sun, a flower, a gem, a sea at night.
    ("kkkkkkkkkk", "kkkkkkkssk", "kkkkkkkssk", "kkkkkkkkkk", "kkkhhkkkkk", "kkhhhhkkhh", "khhhhhhhhh", "ggggghhhgg", "gggggggggg"),
    ("cccccccccc", "cccrrrcccc", "ccrrrrrccc", "ccrrorrccc", "ccrrrrrccc", "cccrrrcccc", "ccccgccccc", "ccggggcccc", "ccccgccccc"),
    ("oooooooooo", "oooooooooo", "oowwttaoo", "owwtttaao", "ottttttao", "oottttaoo", "ooottaooo", "ooootoooo", "oooooooooo"),
    ("nnnnnnnnnn", "nnwnnnwwnn", "nnnnnwwnnn", "nnnnnwwnnn", "nnwnnnwwnn", "nnnnnnnnnn", "bbbwbbbbbb", "bbbbbbwwbb", "bwwbbbbbbb"),
)
PAINTS = {"k": ("blue", 6.4), "s": ("gold", 5), "h": ("green", 3), "g": ("green", 5), "c": ("cream", 5), "r": ("plum", 5), "o": ("violet", 1.6), "w": ("cream", 7),
          "t": ("glass", 5), "a": ("glass", 3), "n": ("violet", 1.2), "b": ("blue", 2.6)}


def _gallery_side():
    """Offers told by their pictures: four, framed in gold on a wall of cloth."""
    work = _framed("violet", 111, 3.0, joints=())
    for (x, y), view in zip(((4, 4), (17, 4), (4, 17), (17, 17)), VIEWS):
        frame = within(x, y, x + 10, y + 10)
        work.add(np.roll(np.roll(frame, 1, 0), 1, 1) & ~frame & work.is_("violet"), -1.6)
        work.lay(frame, "gold", 2.8).lay(frame & ((X == x) | (Y == y)), "gold", 5).lay(frame & ((X == x + 10) | (Y == y + 10)), "gold", 1)
        for j, row in enumerate(view):
            for i, letter in enumerate(row[:9]):
                work.lay(within(x + 1 + i, y + 1 + j, x + 1 + i, y + 1 + j), *PAINTS[letter])
    return work.image()


TICKET = ("aaaaaaaaaaaa", "abbbbbbbdbba", ".abcccbbdba.", ".abbbbbbdba.", "abbcccbbdbba", "eeeeeeeeeeee")
MARK = ("..aabbaa..", ".abbbbbba.", "abcbbbbcbe", "abccbbccbe", "abcbccbcbe", "abcbbbbcbe", ".abbbbbbe.", "..aeeeee..")


def _kiosk_side(paint, emblem):
    """A machine that sells by itself: what it sells on its sign, a slot for the coins, a tray where the ticket falls."""
    work = _framed(paint, 121).corners(6)
    work.plate(7, 5, 24, 14, "iron", 4.6, 2.2).plate(8, 6, 23, 13, "void", 2.2, 0.8, 0.5)
    for j, row in enumerate(emblem):
        for i, letter in enumerate(row):
            if letter != ".":
                x, y = 16 - len(row) // 2 + i, 10 - len(emblem) // 2 + j
                work.lay(within(x, y, x, y), *{"a": ("gold", 5), "b": ("gold", 6.4), "c": (paint, 2), "d": ("gold", 1), "e": ("gold", 2)}[letter])
    work.plate(19, 17, 24, 24, "gold", 3.4, 2.0).plate(21, 19, 22, 22, "void", 0, 0.6, 0)
    work.plate(7, 18, 16, 24, "iron", 4.2, 2.0).plate(8, 19, 15, 23, "void", 0.8, 0.4, 0)
    work.plate(9, 21, 14, 23, "cream", 5.4, 0.4, 0).plate(9, 21, 14, 21, "cream", 6.6, 0.4, 0).plate(12, 21, 12, 23, "cream", 2.6, 0.4, 0)
    return work.image()


def _post_side():
    """Who came, and how often: strokes by fives on a sheet pinned to a board."""
    work = _framed("old wood", 131, 4.0)
    sheet = within(6, 5, 25, 26) & ~within(24, 25, 25, 26) & ~within(6, 26, 6, 26) & ~within(25, 5, 25, 5)
    work.add(np.roll(np.roll(sheet, 1, 0), 1, 1) & ~sheet, -2.0)
    work.lay(sheet, "cream", 5.2 + 0.5 * uneven(132, 4, 1.4)).add(sheet & ((X == 25) | (Y == 26)), -1.6).add(sheet & ((X == 6) | (Y == 5)), 1.0)
    work.lay(within(23, 24, 24, 24) | within(23, 25, 23, 25), "cream", 3)
    for y, groups in ((10, 2), (16, 2), (22, 1)):
        for group in range(groups):
            x = 8 + 9 * group
            full = not (y == 22)
            strokes = np.zeros_like(sheet)
            for k in range(4 if full else 3):
                strokes |= within(x + 2 * k, y - 2, x + 2 * k, y + 1)
            work.lay(strokes, "old wood", 0.6)
            if full:
                for k in range(8):
                    work.lay(within(x - 1 + k, y + 1 - k // 2, x - 1 + k, y + 1 - k // 2) & sheet, "hot", 0.2)
    return work.lay(within(15, 5, 16, 6), "copper", 5).lay(within(15, 5, 15, 5), "copper", 7).lay(within(16, 6, 16, 6), "copper", 2).image()


def _sheath(seed=141):
    """Dark sheets round what runs inside, shut at each corner."""
    work = Work("dark", 2.9, 1.0).add(np.ones((SIDE, SIDE), bool), 0.4 * uneven(seed, 5, 1.2))
    for x in (0, 23):
        for y in (0, 23):
            work.plate(x, y, x + 8, y + 8, "dark", 4.0, 2.0).rivet(x + 3, y + 3)
    return work


def _conduit():
    """Three strands of copper cross each side and go on in the next block."""
    work = _sheath()
    work.plate(11, 0, 20, 31, "void", 1.0, 0, 0).plate(0, 11, 31, 20, "void", 1.0, 0, 0)
    strand = np.array((0, 3.0, 5.6, 2.4, 3.0, 5.6, 2.4, 3.0, 5.6, 2.0))
    work.lay(within(12, 0, 20, 31), "copper", strand[np.clip(X - 11, 0, 9)]).lay(within(0, 12, 31, 20), "copper", strand[np.clip(Y - 11, 0, 9)])
    for at in (4, 25):
        work.plate(10, at, 21, at + 2, "iron", 4.2, 2.6).plate(at, 10, at + 2, 21, "iron", 4.2, 2.6)
    return work


def _cable():
    """Where the strands cross, a box of iron."""
    work = _conduit().plate(9, 9, 22, 22, "iron", 3.8, 3.0).plate(12, 12, 19, 19, "copper", 4.2, 3.8).plate(14, 14, 17, 17, "copper", 2.2, 3.2)
    for x in (10, 20):
        for y in (10, 20):
            work.rivet(x, y)
    return work.image()


def _meter():
    """The cable, and a dial over where it crosses: how many blocks are joined."""
    work = _conduit().lay(round_(11.6), "void", 0.6).lay(round_(10.9), "gold", 3.6, 3.0, 1).lay(round_(8.9), "cream", 5.6, 1.6, 0.5)
    far, angle = np.hypot(X - MIDDLE, Y - 17.5), np.degrees(np.arctan2(17.5 - Y, X - MIDDLE))
    face = round_(8.4)
    work.lay(face & (abs(far - 7.5) <= 0.9) & (angle >= 0) & (angle <= 62), "green", 4).lay(face & (abs(far - 7.5) <= 0.9) & (angle > 62) & (angle <= 180) & (angle.round() // 20 % 2 == 0), "old wood", 1)
    for k in range(7):
        work.lay(within(16 + round(k * 0.62), 17 - k, 16 + round(k * 0.62), 17 - k), "hot", 0.4)
    work.lay(within(15, 17, 16, 18), "iron", 1.4).lay(within(15, 17, 15, 17), "iron", 5)
    return work.plate(12, 21, 19, 22, "void", 1.4, 1.0, 0).lay(within(13, 21, 13, 21) | within(15, 21, 15, 21) | within(17, 21, 18, 21), "green", 6).image()


# The rows of a roller, four to a block: the gap, then its round lit from above.
ROLLER = (0.3, 3.2, 5.4, 6.3, 5.0, 3.6, 2.2, 0.8)


def _rollers_top():
    """Rollers of iron that lie across the way they carry, held by a rail at each end."""
    work = Work("iron", 3)
    work.takes[:] = 0
    work.tone[:] = np.array(ROLLER)[Y % 8] + 0.25 * uneven(151, 6, 0.6)
    work.lay(Y % 8 == 0, "void", 1)
    for x in (4, 26):
        work.add(within(x, 0, x + 1, 31) & (Y % 8 > 0), -1.0)
    for x0, tones in ((0, (4.6, 3.6, 1.2)), (29, (1.2, 4.6, 3.0))):
        for k, tone in enumerate(tones):
            work.lay(within(x0 + k, 0, x0 + k, 31), "dark", tone + 0.3 * uneven(152, 0.8, 3))
    for y in range(3, SIDE, 8):
        work.lay(within(0, y, 0, y) | within(30, y, 30, y), "iron", 6).lay(within(1, y + 1, 1, y + 1) | within(31, y + 1, 31, y + 1), "dark", 1)
    return work.image()


def _rollers_side():
    """Only its foot is seen: four rows, and two more of the rail over them."""
    work = Work("dark", 3.4, 1.0).add(np.ones((SIDE, SIDE), bool), 0.35 * uneven(161, 5, 0.9))
    for top in range(1, SIDE, 6):
        work.plate(0, top, 31, top, "dark", 5.4, 1, 0).plate(0, top + 5, 31, top + 5, "dark", 1.0, 1, 0)
    work.plate(0, 26, 31, 26, "dark", 6, 1, 0).plate(0, 27, 31, 27, "dark", 4.4, 1, 0).plate(0, 28, 31, 28, "dark", 4.8, 1, 0).plate(0, 31, 31, 31, "dark", 1, 1, 0)
    for x in (3, 11, 19, 27):
        work.rivet(x, 29)
    return work.image()


def _riveted():
    """Sheet iron in a frame of its own, two bands across it."""
    work = Work("iron", 3.7, 1.0).add(np.ones((SIDE, SIDE), bool), 0.5 * uneven(171, 6, 1.0))
    work.plate(3, 3, 28, 28, "iron", 3.3, 0.0).add(within(3, 3, 28, 28), 0.5 * uneven(172, 7, 1.0))
    work.add(within(3, 3, 28, 3) | within(3, 3, 3, 28), -0.9)
    for place, tone in (((0, 0, 31, 0), 5.8), ((0, 0, 0, 31), 5.3), ((0, 31, 31, 31), 1.4), ((31, 0, 31, 31), 1.8)):
        work.plate(*place, "iron", tone, 1, 0)
    for y in (7, 21):
        work.plate(0, y, 31, y + 3, "dark", 4.4, 2.0)
        for x in (2, 10, 20, 28):
            work.rivet(x, y + 1)
    return work


def _lock():
    """A plate of brass and its keyhole."""
    work = _riveted()
    brass = within(10, 7, 21, 24) & ~((X == 10) | (X == 21)) | within(10, 8, 21, 23)
    work.add(np.roll(np.roll(brass, 1, 0), 1, 1) & ~brass, -1.8).lay(brass, "gold", 3.0, 3.2, 1).lay(within(12, 9, 19, 22), "gold", 3.6, 2.6, 0.6)
    hole = round_(2.2, 15.5, 13.5) | (within(14, 15, 17, 19) & (abs(X - MIDDLE) <= 0.5 + (Y - 15) * 0.26))
    work.lay(within(14, 20, 17, 20), "gold", 6.6).lay(hole, "void", 0.2)
    for x in (11, 19):
        for y in (8, 21):
            work.rivet(x, y, "gold")
    return work.image()


MATTERS = (Excuse("excessive_palette", "a stall is its wood, its cloth and what it sells in one face, and each has its own tones", most=40),)
# Those made of one or two matters.
FEW = {"mark_kiosk_bottom", "riveted_plate", "rollers_side", "rollers_top", "stall_bottom"}


def _picture(name, draw, *near, folder=FIRST):
    return Picture(f"{folder}{name}.png", draw, kind="face", beside=tuple(f"{SURVIVAL}{other}.png" for other in near), excused=() if name in FEW else MATTERS)


PICTURES = {name: _picture(name, draw, *near) for name, (draw, *near) in {
    "stall_side": (_stall_side, "barrel_side", "crafting_table_side"),
    "stall_top": (lambda: _canopy("ochre"), "crafting_table_top", "oak_planks"),
    "stall_bottom": (_bottom, "oak_planks", "barrel_bottom"),
    "market_side": (_market_side, "barrel_side", "bookshelf"),
    "market_top": (lambda: _canopy("green"), "crafting_table_top", "oak_planks"),
    "booth_side": (_booth_side, "crafting_table_side", "bookshelf"),
    "booth_top": (lambda: _roof("plum", 105).image(), "crafting_table_top", "oak_planks"),
    "gallery_side": (_gallery_side, "bookshelf", "crafting_table_side"),
    "gallery_top": (lambda: _roof("violet", 115).image(), "crafting_table_top", "oak_planks"),
    "kiosk_side": (lambda: _kiosk_side("blue", TICKET), "crafting_table_side", "dropper_front"),
    "kiosk_top": (lambda: _roof("blue", 125).image(), "crafting_table_top", "oak_planks"),
    "post_side": (_post_side, "crafting_table_side", "bookshelf"),
    "post_top": (lambda: _roof("old wood", 135).image(), "crafting_table_top", "oak_planks"),
    "cable": (_cable, "hopper_outside", "observer_side"),
    "meter": (_meter, "hopper_outside", "observer_front"),
    "rollers_top": (_rollers_top, "conveyor_belt_top", "iron_block"),
    "rollers_side": (_rollers_side, "conveyor_belt_side", "hopper_outside"),
    "riveted_plate": (lambda: _riveted().image(), "iron_block", "hopper_outside"),
    "riveted_lock": (_lock, "iron_block", "barrel_side"),
}.items()} | {
    "mark_kiosk_side": _picture("mark_kiosk_side", lambda: _kiosk_side("violet", MARK), "crafting_table_side", "dropper_front", folder=BANK),
    "mark_kiosk_top": _picture("mark_kiosk_top", lambda: _roof("violet", 126).image(), "crafting_table_top", "oak_planks", folder=BANK),
    "mark_kiosk_bottom": _picture("mark_kiosk_bottom", _bottom, "oak_planks", "barrel_bottom", folder=BANK),
}
