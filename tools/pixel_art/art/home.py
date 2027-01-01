"""What stands in a house: the bench, the chest, the shelf of books, the door, the ladder, glass, the torch, wool, a cobweb.

Each is made of what the pack crafts it from: the oak of our planks, the iron of our tools, old wood for what holds things. A house is seen from
inside and for long, so nothing shouts: the books are of worn leather, glass is its edges and a glint."""
import numpy as np
from PIL import Image

import relief as R
from picture import Picture
from rules import Excuse
from workshop import MOST, SIDE, TONES, Work, X, Y, boards, fewer, uneven, within

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"

# The tools that hang on the bench: one letter a pixel.
LETTERS = {"h": ("old wood", 4), "H": ("old wood", 2), "D": ("old wood", 1), "d": ("old wood", 0), "w": ("iron", 7), "i": ("iron", 5.6), "I": ("iron", 4.2), "k": ("iron", 2), "K": ("iron", 0.6),
           "c": ("copper", 5), "C": ("copper", 3)}
SAW = ("hHHHHd", "Hd..Dd", "Hd..Dd", "hHHHDd", "wiiiIk", "kiiiIk", "wiiiIk", "kiiiIk", ".iiiIk", ".wiiIk", ".kiiIk", "..iiIk", "..wiIk", "..kiIk", "...iIk", "...wIk", "....kk")
HAMMER = (".wiiiiiI.", "wiiiiiiIk", "iIIhHIIIk", "kkkhHdkkK", *("...hHd...",) * 11, "...HDd...")
CHISEL = (".hHd", "hHHd", "hHHd", "hHDd", "hHDd", ".cC.", ".iI.", ".iI.", ".iI.", ".iI.", ".iI.", "wiIk", "wiik", "wwik")
AWL = (".hHd.", "hHHDd", "hHHDd", ".hHd.", ".cCC.", "..iI.", "..iI.", "..iI.", "..iI.", "..iI.", "..iI.", "..wI.", "..w..")
KNIFE = (".HDd", ".hHd", ".hHd", ".hHd", ".HDd", "kIIk", "wiIk", "wiIk", "wiIk", "wiIk", "wiIk", ".wIk", ".wIk", "..wk")


def _bench(*tools):
    """A thick top, two legs, boards between them, and what hangs there."""
    work = boards(Work("oak"), 4, 8, 27, 31, [15, 23], 51, 0.0, 3.3, "oak")
    boards(work, 0, 0, 31, 6, [], 12, 2.4, 4.9, "oak").plate(0, 0, 31, 0, "oak", 6.6, 2.4, 0).plate(0, 6, 31, 6, "oak", 1.6, 2.4, 0).add(within(4, 7, 27, 8), -2)
    for x in (0, 28):
        boards(work, x, 7, x + 3, 31, [], 13 + x, 1.6, 4.3, "oak", True)
    work.plate(0, 7, 31, 7, "oak", 0.2, 0, 0).plate(4, 28, 27, 31, "oak", 4.2, 1.2).plate(4, 31, 27, 31, "oak", 1.4, 1.2, 0)
    for x in (1, 29):
        work.rivet(x, 2)
    for rows, x, y in tools:
        work.hung(rows, LETTERS, x, y)
    return work.image()


def _bench_top():
    """Nine squares of wood, the grain of each across its neighbours': the grid things are made on."""
    work = boards(Work("oak"), 0, 0, 31, 31, [], 61, 2.0, 4.6, "oak")
    work.plate(0, 0, 31, 0, "oak", 6.6, 2, 0).plate(0, 0, 0, 31, "oak", 6, 2, 0).plate(0, 31, 31, 31, "oak", 1.6, 2, 0).plate(31, 0, 31, 31, "oak", 2, 2, 0)
    work.plate(4, 4, 27, 27, "old wood", 0.6, 0.4, 0)
    for i in range(3):
        for j in range(3):
            x, y = 5 + 8 * i, 5 + 8 * j
            boards(work, x, y, x + 5, y + 5, [], 70 + 3 * i + j, 1.4, 4.4 if (i + j) % 2 else 3.4, "wood" if (i + j) % 2 else "old wood", bool((i + j) % 2))
    return Image.fromarray(fewer(np.array(work.corners(6).image()), MOST))


def _chest_side():
    """Boards between two straps, the line of the lid, and a latch over it."""
    work = boards(Work("old wood"), 0, 0, 31, 31, [5, 18, 25], 82, 1.0, 4.3, "old wood")
    work.plate(0, 0, 31, 1, "old wood", 5.4, 1.8).plate(0, 30, 31, 31, "old wood", 3.4, 1.8).plate(0, 10, 31, 10, "old wood", 5.8, 1.8).plate(0, 11, 31, 11, "old wood", 0, 0, 0)
    for x in (0, 28):
        boards(work, x, 0, x + 3, 31, [], 85 + x, 2.0, 4.4, "old wood", True)
    work.plate(0, 11, 31, 11, "old wood", 0, 0, 0)
    for x in (6, 22):
        work.plate(x, 0, x + 3, 31, "dark", 3.8, 2.6).plate(x, 11, x + 3, 11, "dark", 0, 0, 0)
        for y in (4, 27):
            work.rivet(x + 1, y)
    work.plate(13, 8, 18, 16, "iron", 4.4, 3.2).plate(15, 11, 16, 13, "void", 0.5, 0, 0).plate(15, 14, 15, 14, "void", 0.5, 0, 0)
    return work.image()


def _chest_lid(seed=91, straps=True):
    work = boards(Work("old wood"), 0, 0, 31, 31, [7, 15, 23], seed, 1.0, 4.3 if straps else 3.5, "old wood")
    edge = ~within(3, 3, 28, 28)
    work.lay(edge, "old wood", 4.6 if straps else 3.8, 2.0, 1).add(edge, 0.5 * uneven(seed + 5, 2, 2))
    for place, tone in (((0, 0, 31, 0), 6), ((0, 0, 0, 31), 5.4), ((0, 31, 31, 31), 1.4), ((31, 0, 31, 31), 1.8)):
        work.plate(*place, "old wood", tone, 2, 0)
    if straps:
        for x in (6, 22):
            work.plate(x, 0, x + 3, 31, "dark", 3.8, 2.6)
            for y in (1, 29):
                work.rivet(x + 1, y)
    return work.image()


def _door(top, behind):
    """Five upright boards held by two iron hinges; a small window with a bar, and a ring. The hinges are on the same side of it, seen from behind."""
    work = boards(Work("oak"), 0, 0, 31, 31, [6, 13, 19, 26], 101, 1.0, 4.5, "oak", True)
    work.plate(0, 0, 0, 31, "oak", 6.4, 1, 0).plate(31, 0, 31, 31, "oak", 1.6, 1, 0)
    strap = 7 if top else 20
    if top:
        work.plate(0, 0, 31, 1, "oak", 5.6, 1.6).plate(8, 12, 23, 25, "oak", 4.4, 2.0).plate(8, 12, 23, 12, "oak", 6, 2, 0)
        work.there[14:24, 10:22] = False
        for x in (13, 18):
            work.plate(x, 14, x, 23, "iron", 4.6, 1, 0)
            work.there[14:24, x] = True
        work.plate(25, 29, 28, 31, "iron", 4.4, 2.4)
    else:
        work.plate(0, 29, 31, 31, "oak", 3.6, 1.8).plate(0, 31, 31, 31, "oak", 1.4, 1.8, 0).plate(25, 0, 28, 2, "iron", 4.4, 2.4)
        # The ring hangs from its plate.
        ring = within(24, 2, 29, 8) & (abs(np.hypot((X - 26.5), (Y - 5.2) * 0.95) - 2.5) < 0.62)
        work.add(np.roll(ring, 1, 0) & ~ring, -1.6).lay(ring, "iron", np.where(Y < 6, 5.5, 4.2), 2.0)
    strap_ = within(0, strap, 20, strap + 2) | within(21, strap + 1, 22, strap + 1) | within(18, strap - 1, 19, strap + 3)
    work.lay(strap_, "iron", 3.2, 2.2, 1)
    for x in (3, 15):
        work.rivet(x, strap)
    return work.image(mirrored=behind)


def _ladder():
    """Two poles, four rungs a block, each tied with cord."""
    work = Work("oak")
    work.there[:] = False
    for x in (4, 24):
        for i, tone in enumerate((6.4, 5.2, 3.4, 1.4)):
            work.lay(within(x + i, 0, x + i, 31), "oak", tone)
        work.there[:, x:x + 4] = True
    work.add(work.there, 0.6 * uneven(111, 0.6, 3))
    for top in (2, 10, 18, 26):
        for j, tone in enumerate((6.2, 4.8, 3.2)):
            row = within(2, top + j, 29, top + j)
            work.lay(row, "oak", tone).add(row, 0.5 * uneven(113 + top, 3, 0.6))
        work.there[top:top + 3, 2:30] = True
        for x in (4, 24):
            # Two turns of cord across, lit on one end.
            for k in range(3):
                work.lay(within(x, top + k, x + 3, top + k), "wood", np.where((X + Y) % 4 < 2, 7.0, 2.6) - 0.5 * k)
            work.lay(within(x, top + 3, x + 3, top + 3), "oak", 0.8)
    return work.image()


def _torch():
    """A stick, pitch round its head, and a flame with a tip."""
    work = Work("wood", 4)
    work.takes[:] = 0
    work.there[:] = False
    for x, tone in enumerate((5.5, 4, 3, 1), 14):
        # Long streaks of bark, two pixels at least.
        work.lay(within(x, 12, x, 31), "wood", tone).add(within(x, 12, x, 31) & ((Y + 5 * x) % 9 < 3), 1).add(within(x, 12, x, 31) & ((Y + 7 * x) % 11 < 2), -1)
    work.there[12:, 14:18] = True
    for y, row in zip((16, 17), ((4, 4, 2, 2), (3, 3, 1, 1))):
        work.lay(within(14, y, 17, y), "old wood", 0)
        work.tone[y, 14:18] = row
    flame = {9: (15, (2,)), 10: (15, (2, 2)), 11: (14, (2, 4, 4, 2)), 12: (14, (4, 6, 6, 4)), 13: (14, (4, 6, 7, 4)), 14: (14, (4, 7, 7, 4)), 15: (14, (4, 6, 6, 4))}
    for y, (x, row) in flame.items():
        for i, tone in enumerate(row):
            work.lay(within(x + i, y, x + i, y), "flame", tone)
            work.there[y, x + i] = True
    return work.image()


def _wool(seed=11):
    """Short locks laid close and a little aslant, hardly a shade: longer, they are marble."""
    locks = R.lenses(seed, 420, (1.3, 2.4), (0.6, 1.0), -18, (0, 0.5 * R.rough(seed + 5, 3))) + 0.45 * R.rough(seed + 1, 1.0, 0.6)
    return R.toned(R.lit(locks, 0, 0.6, 1, 1), ("#d3d1cc", "#dedcd8", "#e7e5e2", "#efeeeb", "#f7f6f4"), (7, 23, 36, 25, 9)).image()


def _line(mask, x0, y0, x1, y1):
    steps = max(1, round(max(abs(x1 - x0), abs(y1 - y0))))
    for k in range(steps + 1):
        x, y = round(x0 + (x1 - x0) * k / steps), round(y0 + (y1 - y0) * k / steps)
        if 0 <= x < SIDE and 0 <= y < SIDE:
            mask[y, x] = True


def _cobweb():
    """Threads from a middle that is not the middle, and turns that sag between them."""
    cx, cy = 14.5, 14
    ends = [(0, 0), (15, 0), (31, 1), (31, 14), (31, 31), (18, 31), (0, 31), (0, 17)]
    threads, turns = np.zeros((SIDE, SIDE), bool), np.zeros((SIDE, SIDE), bool)
    for x, y in ends:
        _line(threads, cx, cy, x, y)
    for part in (0.28, 0.54, 0.82):
        at = [(cx + (x - cx) * part * (1 + 0.06 * (-1) ** k), cy + (y - cy) * part * (1 - 0.05 * (-1) ** k)) for k, (x, y) in enumerate(ends)]
        for (ax, ay), (bx, by) in zip(at, at[1:] + at[:1]):
            sag = 0.14 * part
            mx, my = (ax + bx) / 2 + (cx - (ax + bx) / 2) * sag * 2, (ay + by) / 2 + (cy - (ay + by) / 2) * sag * 2
            _line(turns, ax, ay, mx, my)
            _line(turns, mx, my, bx, by)
    out = np.zeros((SIDE, SIDE, 4), np.uint8)
    out[turns] = (206, 210, 212, 255)
    out[threads] = (240, 242, 243, 255)
    return Image.fromarray(out)


# Leather and cloth, worn. Of a book: where it starts, how wide and high, its colour, and what is on its back.
COVERS = {
    "red": ("#3a1210", "#5c1e1a", "#7c2c25", "#984036", "#b45a4c"), "green": ("#16261a", "#243d29", "#35573a", "#4b724d", "#688f67"),
    "blue": ("#141f33", "#223352", "#334a70", "#4a658e", "#6a86ac"), "tan": ("#4a321a", "#6e4d2a", "#90693c", "#ad8652", "#c9a673"),
    "brown": ("#24160d", "#3a2517", "#523724", "#6b4b33", "#876347"), "plum": ("#25152a", "#3c2443", "#56365e", "#704c79", "#8d6995"),
    "cream": ("#8a7a5c", "#a89775", "#c4b48f", "#d9cba8", "#ebe0c4"),
}
GILT = ("#8f6a22", "#d6ab4a")
SHELVES = ((((31, 3, 11, "brown", "b"), (2, 4, 12, "red", "bb"), (6, 3, 10, "tan", ""), (9, 4, 13, "green", "t"), (13, 3, 11, "blue", "b"), (16, 2, 9, "cream", ""),
             (18, 4, 12, "plum", "bb"), (22, 3, 11, "brown", ""), (25, 4, 10, "red", "t"), (29, 2, 12, "blue", "")), 15),
           (((0, 4, 12, "green", "bb"), (4, 3, 10, "brown", ""), (7, 4, 11, "blue", "t"), (11, 2, 12, "tan", ""), (13, 4, 11, "red", "b"), (17, 3, 12, "cream", "b"),
             (29, 3, 11, "plum", "b")), 31))
# A pile laid flat, where nothing stands: (x, how wide, colour), from the bottom.
PILE = ((20, 9, "red"), (21, 8, "tan"), (20, 8, "green"))


def _hex(colour):
    return tuple(int(colour[k:k + 2], 16) for k in (1, 3, 5)) + (255,)


def _books(left, right):
    """Two shelves; `left` and `right`: whether the case ends there, or goes on in the next block with the book that is cut by the edge."""
    out = np.zeros((SIDE, SIDE, 4), np.uint8)
    dark = TONES["old wood"]
    put = lambda x, y, colour: out.__setitem__((y, x % SIDE), _hex(colour))
    grain = uneven(131, 4, 0.6)
    for y in range(SIDE):
        for x in range(SIDE):
            put(x, y, "#1d140b" if y % 16 > 4 else "#150e07")
    for books, floor in SHELVES:
        for x0, wide, high, cover, back in books:
            tones = COVERS[cover]
            for y in range(floor - high, floor - 1):
                for i in range(wide):
                    # A back is round: lit on its left, dark where it turns to the next.
                    tone = 3 if i == 0 else 1 if i == wide - 1 else 2
                    tone += (i == 0 and y < floor - high + 3) - (y > floor - 4 and i > 0)
                    put(x0 + i, y, tones[max(0, tone)])
            for i in range(wide):
                put(x0 + i, floor - high, tones[4 if i < wide - 1 else 3])
            for row in {"b": (3,), "bb": (3, high - 4), "t": (4, 5, 6)}.get(back, ()):
                for i in range(1 if back == "t" else 0, wide - (1 if back == "t" else 0)):
                    put(x0 + i, floor - high + row, GILT[1] if i == 0 or back == "t" and row == 4 else GILT[0])
    for k, (x0, wide, cover) in enumerate(PILE):
        for i in range(wide):
            y = 29 - 3 * k
            for j, tone in enumerate((4, 2, 1)):
                # The cover over and under, the pages between them, the back at one end.
                leaf = j == 1 and i > 1
                put(x0 + i, y - 2 + j, COVERS["cream"][3 if i % 3 else 2] if leaf else COVERS[cover][tone])
    oak = TONES["oak"]
    for y, tone in ((0, 6), (15, 6), (16, 3), (31, 4)):
        for x in range(SIDE):
            put(x, y, oak[int(np.clip(round(tone + 0.6 * grain[y, x]), 0, 7))])
    for end, columns in ((left, ((0, 6), (1, 4))), (right, ((31, 2), (30, 4)))):
        for x, tone in columns if end else ():
            for y in range(SIDE):
                put(x, y, oak[int(np.clip(round(tone + 0.6 * grain[x, y]), 0, 7))])
        if end:
            for y in range(1, SIDE - 1):
                inner = 2 if columns[0][0] == 0 else 29
                if y not in (15, 16):
                    out[y, inner, :3] = out[y, inner, :3] // 2
    return Image.fromarray(out)


def _bookshelf():
    """Four tiles, one under the other: the left end, the middle, the right end, alone."""
    return _strip([_books(True, False), _books(False, False), _books(False, True), _books(True, True)])


def _strip(tiles):
    out = Image.new("RGBA", (SIDE, SIDE * len(tiles)))
    for k, tile in enumerate(tiles):
        out.paste(tile, (0, SIDE * k))
    return out


PANE = {"light": "#e9fbfa", "edge": "#b4dfe2", "low": "#7fb9c2"}


def glass(joined):
    """One tile. `joined`: the sides and corners where glass goes on, of `n`, `e`, `s`, `w`, `ne`, `se`, `sw`, `nw`."""
    out = np.zeros((SIDE, SIDE, 4), np.uint8)
    last = SIDE - 1
    for side, place, colour in (("s", (last, slice(None)), "low"), ("e", (slice(None), last), "low"), ("n", (0, slice(None)), "light"), ("w", (slice(None), 0), "edge")):
        if side not in joined:
            out[place] = _hex(PANE[colour])
    for corner, x, y in (("nw", 0, 0), ("ne", last, 0), ("sw", 0, last), ("se", last, last)):
        if corner not in joined and corner[0] in joined and corner[1] in joined:
            out[y, x] = _hex(PANE["edge"])
    # The light on a pane is in its upper left corner; where glass goes on all round there is hardly any, or a window is a pattern.
    glints = (((4, 9), (5, 8), (6, 7), (7, 6), (8, 5), (9, 4)), ((4, 13), (5, 12), (6, 11))) if not {"n", "w"} & joined else ((((6, 8), (7, 7), (8, 6))),)
    for stroke in glints:
        for x, y in stroke:
            out[y, x] = _hex(PANE["light"])
    if not {"s", "e"} & joined:
        for x, y in ((24, 27), (25, 26), (26, 25), (27, 24)):
            out[y, x] = _hex(PANE["edge"])
    return Image.fromarray(out)


# The 47 tiles in the order the game reads them: where glass goes on in each.
JOINED = (
    ", e, e w, w, e s, s w, n e s, e s w, n e s w ne, n e s w se, n e s w sw nw, n e s w ne nw, s, e s se, e s w se sw, s w sw, n e, n w, n e w, "
    "n s w, n e s w nw, n e s w sw, n e s w se sw, n e s w ne se, n s, n e s ne se, n e s w ne se sw nw, n s w sw nw, n e s se, e s w sw, "
    "n e s ne, e s w se, n e s w ne sw nw, n e s w ne se nw, n e s w ne sw, n e s w se nw, n, n e ne, n e w ne nw, n w nw, n e w ne, n s w nw, "
    "n e w nw, n s w sw, n e s w se sw nw, n e s w ne se sw, n e s w"
).split(", ")


def _glass():
    return _strip([glass(frozenset(joined.split())) for joined in JOINED])


def _tiles(name, said, method):
    return (f"// How `{name}.png` is drawn (ADR 0022 stage C). Format: `TextureMeta` in\n// crates/game_content/src/texture_meta.rs.\n// {said}\n(tiles: {method})\n")


def _picture(name, draw, kind, *near, **more):
    return Picture(f"{BLOCKS}{name}.png", draw, kind=kind, beside=tuple(f"{BLOCKS}{other}.png" for other in near), **more)


MATTERS = (Excuse("excessive_palette", "oak, old wood, iron and copper in one face, and each has its own tones", most=MOST),)
BINDINGS = (Excuse("excessive_palette", "seven books, each of a leather of its own in four tones, and gilt", most=60),)
MANY = {"crafting_table_front", "crafting_table_side", "crafting_table_top", "barrel_side"}
PICTURES = {name: _picture(name, draw, kind, *near, excused=MATTERS if name in MANY else ()) for name, draw, kind, *near in (
    ("crafting_table_front", lambda: _bench((SAW, 18, 9), (HAMMER, 6, 10)), "face", "crafting_table_side", "oak_planks"),
    ("crafting_table_side", lambda: _bench((CHISEL, 6, 11), (AWL, 13, 11), (KNIFE, 21, 11)), "face", "crafting_table_front", "oak_planks"),
    ("crafting_table_top", _bench_top, "face", "crafting_table_front", "oak_planks"),
    ("barrel_side", _chest_side, "face", "barrel_top", "oak_planks"),
    ("barrel_top", _chest_lid, "face", "barrel_side", "oak_planks"),
    ("barrel_bottom", lambda: _chest_lid(95, False), "face", "barrel_side", "oak_planks"),
    ("oak_door_top", lambda: _door(True, False), "plant"),
    ("oak_door_bottom", lambda: _door(False, False), "face", "oak_planks", "cobblestone"),
    ("oak_door_top_back", lambda: _door(True, True), "plant"),
    ("oak_door_bottom_back", lambda: _door(False, True), "face", "oak_planks", "cobblestone"),
    ("ladder", _ladder, "plant"),
    ("torch", _torch, "plant"),
    ("wool", _wool, "block", "snow", "oak_planks"),
    ("cobweb", _cobweb, "plant"),
)} | {
    "bookshelf": _picture("bookshelf", _bookshelf, "face", "oak_planks", "crafting_table_front", excused=BINDINGS,
                          meta=_tiles("bookshelf", "4 tiles: the left end, the middle, the right end, alone.", "horizontal")),
    "glass": _picture("glass", _glass, "plant", meta=_tiles("glass", "A strip of 47 tiles, one for each way the sides and corners join.", "full")),
}
