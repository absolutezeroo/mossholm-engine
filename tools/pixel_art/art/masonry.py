"""What masons make of the rocks: each dressed block is still its rock, whose crystals, beds or ash show in every brick.

A face is numbers of tones of the rock itself, one darker added for the joints. What the tool did is laid on them pixel by pixel, not by a light on a relief: an edge that
was cut is one line, pale above and at the left, dark under and at the right."""
import math
import random

import numpy as np

import materials
import relief as R
from art.machines import BLOCKS, FIELD
from art.rocks import ROCKS
from drawing.face import Face, cut, merged, over, picture, small
from drawing.paths import arc, smooth, traced
from palette import from_oklch, to_oklch
from picture import Picture
from workshop import cobbles

SIDE = 32


class Dressed:
    """A rock under the chisel: `at`, its tones by number, 0 the joint."""

    def __init__(self, rock, seed=1, calm=0.5, span=1.0):
        tile = ROCKS[rock]()
        cells = np.array(tile.cells, float)
        light, chroma, hue = to_oklch(tile.tones[int(np.median(cells))])
        # The joint, as far under the plain tone of every rock, or that of a dark one is a black net; then the shade of an edge; then the rock, without what is darker than these.
        joint, shade = light - 0.21, light - 0.135
        kept = [tone for tone in tile.tones if to_oklch(tone)[0] > shade + 0.02]
        gone = len(tile.tones) - len(kept)
        self.tones = (from_oklch(joint, chroma * 0.8, hue), from_oklch(shade, chroma * 0.9, hue), *kept)
        cells = np.maximum(cells - gone, 0)
        self.middle = float(np.median(cells))
        # Cut flat, a rock shows its matter and no more its breaks: nearer its middle tone.
        grain = R.soft(np.kron(cells, np.ones((R.FINE, R.FINE))), 0.35)
        self.grain = (small(grain) - self.middle) * calm
        self.seed, self.dice, self.high = seed, random.Random(f"{rock} {seed} masonry"), len(self.tones) - 1
        self.level = np.full((SIDE, SIDE), self.middle + 2.0)
        # What the sweeping of crumbs may not touch: joints, and lines that were cut.
        self.joint, self.held = np.zeros((SIDE, SIDE), bool), np.zeros((SIDE, SIDE), bool)
        # The shade between stones that lie loose, which no mason drew.
        self.between = np.zeros((SIDE, SIDE), bool)

    def framed(self, x0, y0, wide, high, lit=1.0, dark=1.0, own=0.0):
        """A stone with its edges cut: the one above and the one at the left take the light."""
        xs, ys = np.arange(x0, x0 + wide) % SIDE, np.arange(y0, y0 + high) % SIDE
        self.level[np.ix_(ys, xs)] += own
        self.level[ys[0], xs] += lit
        self.level[ys[1:], xs[0]] += 0.7 * lit
        self.level[ys[-1], xs] -= dark
        self.level[ys[1:-1], xs[-1]] -= 0.7 * dark
        return self

    def carved(self, mask, deep=2.0):
        """Lines that were cut in: dark, and the lip under each, towards the light, pale."""
        lip = (np.roll(mask, 1, 0) | np.roll(mask, 1, 1)) & ~mask
        self.level[mask] = np.minimum(self.level[mask] - deep, 1.9)
        self.grain[mask] *= 0.3
        self.level[lip] += 1.0
        self.held |= mask
        return self

    def numbers(self):
        at = np.clip(np.floor(self.level + self.grain + 0.5), 1, self.high).astype(int)
        # A joint is a line: its pixels are held, what lies in a stone is gathered.
        at = merged(np.where(self.joint, 0, at), 2, self.joint | self.held)
        return at

    def image(self):
        return picture(self.numbers(), self.tones)


def polished(rock, seed=1):
    face = Dressed(rock, seed, 0.55).framed(0, 0, SIDE, SIDE, 1.3, 1.5)
    # Its sheen: two wide slanting bands, hardly lighter.
    x, y = np.meshgrid(np.arange(SIDE), np.arange(SIDE))
    way = (x + y * 1.0 + 1.5 * small(R.rough(seed, 4))) % 64
    face.level += 0.45 * ((way > 14) & (way < 24) | (way > 40) & (way < 45))
    return face


def laid(rock, seed=1, rows=4, each=2, calm=0.75):
    """Bricks: four courses, each off the last by half a brick, a joint of one pixel under and at the right of each."""
    face = Dressed(rock, seed, calm)
    high, wide = SIDE // rows, SIDE // each
    for row in range(rows):
        for k in range(each):
            x, y = k * wide + (row % 2) * wide // 2, row * high
            face.framed(x, y, wide - 1, high - 1, 0.9, 0.9, face.dice.choice((-0.45, -0.2, 0, 0, 0.25, 0.4)))
            face.joint[y:y + high, (x + wide - 1) % SIDE] = True
            # A corner gone here and there, by a pixel or two.
            for cx, cy in ((0, 0), (wide - 2, 0), (0, high - 2), (wide - 2, high - 2)):
                if face.dice.random() < 0.22:
                    face.joint[(y + cy) % SIDE, (x + cx) % SIDE] = True
        face.joint[row * high + high - 1] = True
    return face


# Where bricks gave way: each crack crosses a joint or two, and splits once. (x, y, which way it sets out.)
GIVEN = ((6, 0, 70), (21, 9, 110), (10, 17, 60), (27, 20, 100), (30, 2, 120))


def cracked(rock, seed=1):
    """The same bricks, broken: cracks as dark as a joint, a chip gone where each begins, and a brick that sank."""
    face = laid(rock, seed)
    for x, y, way in GIVEN:
        path, twig = [(x, y)], []
        for k in range(4):
            way += face.dice.uniform(-45, 45)
            x, y = x + 3.0 * math.cos(math.radians(way)), y + 2.8 * max(0.35, math.sin(math.radians(way)))
            path.append((x, y))
            if k == 1:
                aside = math.radians(way + face.dice.choice((-65, 65)))
                twig = [(x, y), (x + 3.2 * math.cos(aside), y + 2.2 * abs(math.sin(aside)) + 0.6)]
        line, thin = (small(R.cracks([one], 0.6)) > 0.36 for one in (path, twig))
        face.carved(line & ~face.joint, 3.5)
        face.joint |= line
        face.carved(thin & ~face.joint, 2.4)
        px, py = (int(v) % SIDE for v in path[0])
        for dx, dy in ((0, 0), (1, 0), (-1, 0), (0, 1)):
            face.joint[(py + dy) % SIDE, (px + dx) % SIDE] = True
    return face


def mossed(face, seed=1, share=0.27):
    """Moss in the joints, where water stays, hanging over the stone below."""
    near = np.zeros((SIDE, SIDE))
    for far, much in ((0, 1.0), (1, 0.75), (2, 0.4)):
        near = np.maximum(near, much * np.roll(face.joint | face.between, far, 0))
    wet = near * 0.9 + 1.0 * small(R.rough(seed + 21, 2.8)) + 0.3 * small(R.rough(seed + 22, 0.9))
    green = merged((wet > np.percentile(wet, 100 * (1 - share))).astype(int), 6).astype(bool)
    under = (np.roll(green, 1, 0) | np.roll(green, (1, 1), (0, 1))) & ~green
    face.level[under] -= 1.2
    # On a white rock it is young and pale, or each patch is counted.
    pale = max(0.0, to_oklch(face.tones[3])[0] - 0.68) * 0.6
    image = face.image()
    tufts = Face(seed + 31).masses(across=8, corners=2.0, tilt=0.3, deep=0.9, own=0.3, soft=1.6)
    light = tufts.light(0.9, 0.9, 0.5) + 0.25 * small(R.soft(np.kron(green.astype(float), np.ones((R.FINE, R.FINE))), 1.0))
    return over(image, merged(cut(light, green, (16, 28, 34, 22)), 2, ~green), materials.MOSS.calm(2, 1, light=pale), green)


def _lines(*curves):
    out = np.zeros((SIDE, SIDE), bool)
    for curve in curves:
        for x, y in traced(curve):
            if 0 <= x < SIDE and 0 <= y < SIDE:
                out[y, x] = True
    return out


def _mirrored(*curves):
    return [*curves, *([(31 - x, y) for x, y in np.asarray(curve, float)] for curve in curves)]


def _turned(curve, times):
    """A curve, then the same turned round the middle of the block, `times` in all."""
    points = np.asarray(curve, float) - 15.5
    return [points @ np.array(((math.cos(a), math.sin(a)), (-math.sin(a), math.cos(a)))) + 15.5 for a in (2 * math.pi * k / times for k in range(times))]


def _spiral(turns=2.4, least=1.2, most=9.4):
    way = np.linspace(0, 2 * math.pi * turns, 160)
    far = least + (most - least) * (way / way[-1]) ** 1.15
    return np.stack([15.5 + far * np.cos(way + 0.6), 15.5 + far * np.sin(way + 0.6)], -1)


# What each rock is carved with. Stone: the antlers of the stag. Andesite, which parts in slanting plates: waves. Diorite, white with crystals: a crystal of snow. Granite, red
# and born of fire: the sun. Calcite, made of shells: a shell. Tuff, ash: a flame.
MOTIFS = {
    "stone": lambda: _mirrored(smooth([(14.5, 25), (14, 21), (10, 17.5), (7, 13), (7.5, 6)]), smooth([(12, 19), (14, 14.5), (13, 9)]), smooth([(8, 15), (11, 11.5), (10.5, 7)]), smooth([(7, 12.5), (5, 10)])),
    "andesite": lambda: [smooth([(5, y + 3), (9, y), (13, y + 3), (18, y), (22, y + 3), (26, y)]) for y in (8, 14, 20)],
    "diorite": lambda: _turned([(15.5, 14), (15.5, 5)], 6) + _turned([(15.5, 10), (12.5, 7)], 6) + _turned([(15.5, 10), (18.5, 7)], 6),
    "granite": lambda: [arc(15.5, 15.5, 4.6, 0, 360), *_turned([(15.5, 8), (15.5, 4.8)], 8)],
    "calcite": lambda: [_spiral()],
    "tuff": lambda: [smooth([(13, 26), (8, 22), (7.5, 17), (10, 13), (11, 9)]), smooth([(11, 9), (13, 13), (16, 9), (15, 5)]), smooth([(15, 5), (20, 9), (20, 14), (22.5, 11)]),
                     smooth([(22.5, 11), (24, 17), (23, 22), (18, 26)]), smooth([(13, 26), (12.5, 22), (15.5, 17), (18.5, 21), (18, 26)])],
}


def chiseled(rock, seed=1):
    """A polished block with a frame cut in it, and in the frame a figure."""
    face = Dressed(rock, seed, 0.45).framed(0, 0, SIDE, SIDE, 1.2, 1.4)
    frame = np.zeros((SIDE, SIDE), bool)
    frame[2, 2:30] = frame[29, 2:30] = frame[2:30, 2] = frame[2:30, 29] = True
    face.carved(frame, 1.9)
    return face.carved(_lines(*MOTIFS[rock]()), 2.7)


# What the break of a cobble shows of its rock: how much of its grain, and of 49 places how many hold a pale crystal and how many a dark one, as shares.
SHOWS = {"stone": (0.0, 0, 0), "andesite": (0.2, 0.1, 0), "diorite": (0.3, 0, 0.5), "granite": (0.2, 0.35, 0.4), "calcite": (0.3, 0, 0), "tuff": (0.3, 0.1, 0.15)}

# Of seventy ways the stones of each may lie, those whose shade draws no line across the block: a wall would be striped.
LIES = {"stone": 3, "andesite": 65, "diorite": 23, "granite": 16, "calcite": 4, "tuff": 47}


def cobbled(rock, seed=1):
    """Stones as they came off the rock, rounded, one against the other, in the shade between them as our cobblestone: tones of their own, evenly apart. The rock's would not do:
    its palest is a crystal's, a pixel here and there, and the top of every stone would be one."""
    face = Dressed(rock, seed)
    rough = ROCKS[rock]()
    cells = np.array(rough.cells, int)
    # The colour of the rock as it is seen from afar: the mean of its tones, on the plane of colours.
    each = np.array([(light, chroma * math.cos(math.radians(hue)), chroma * math.sin(math.radians(hue))) for light, chroma, hue in map(to_oklch, rough.tones)])
    middle, a, b = np.average(each, 0, np.bincount(cells.ravel(), minlength=len(each)))
    # Its shade and its breaks dull that mean: a stone of it is a little more coloured.
    chroma, hue = 1.15 * math.hypot(a, b), math.degrees(math.atan2(b, a)) % 360
    # A white rock has no room above it: all of it goes under.
    middle = min(middle, 0.985 - 3 * 0.043)
    face.tones = tuple(from_oklch(middle + (0.06 if k < 0 else 0.043) * k, chroma * (1 + 0.06 * min(k, 0)), hue) for k in range(-4, 4))
    face.high = 7
    tone = cobbles(LIES[rock], FIELD, tone=3.75, much=1.85, goes_on=True)
    # The ground between the stones is in the shade, not black: a wall of it would be a net.
    face.level = np.where(tone < 2, 2 - (2 - tone) * 0.6, tone) + 0.35
    face.joint = np.zeros((SIDE, SIDE), bool)
    face.between = tone < 1.5
    much, pale, dark = SHOWS[rock]
    grain = np.kron(cells, np.ones((R.FINE, R.FINE)))
    face.grain = np.clip(small(R.soft(grain, 0.3)) - np.median(cells), -2, 2) * much * (tone > 2)
    # Crystals in the break, two pixels long at most, on the stones and never in the shade between.
    for share, by, sown in ((pale, 2, 40), (dark, -2, 41)):
        for k, (x, y) in enumerate(R.seeds(seed + sown, 7, 7, 0.48)):
            x, y = int(x) % SIDE, int(y) % SIDE
            if k * 19 % 49 < share * 49 and tone[y, x] > 2.8:
                for dx in range(1 + k % 2):
                    face.level[y, (x + dx) % SIDE] = np.clip(face.level[y, (x + dx) % SIDE] + by, 1, 7)
                    face.held[y, (x + dx) % SIDE] = True
    return face


FORMS = {"cobbled": cobbled, "polished": polished, "bricks": laid, "cracked_bricks": cracked, "chiseled": chiseled}


# Of two dozen of each, the moss with the least to count.
MOSS = {
    ("stone", "mossy_bricks"): 23, ("stone", "mossy_cobbled"): 20,
    ("andesite", "mossy_bricks"): 22, ("andesite", "mossy_cobbled"): 9,
    ("diorite", "mossy_bricks"): 14, ("diorite", "mossy_cobbled"): 38,
    ("granite", "mossy_bricks"): 13, ("granite", "mossy_cobbled"): 26,
    ("calcite", "mossy_bricks"): 21, ("calcite", "mossy_cobbled"): 38,
    ("tuff", "mossy_bricks"): 17, ("tuff", "mossy_cobbled"): 19,
}


def form(rock, what, seed=None):
    seed, moss = seed or 3 + 2 * list(ROCKS).index(rock), MOSS.get((rock, what), 1)
    if what.startswith("mossy"):
        less = (0.75 if what == "mossy_bricks" else 0.62) if rock in ("diorite", "calcite") else 1
        return mossed(laid(rock, seed), moss, 0.27 * less) if what == "mossy_bricks" else mossed(cobbled(rock, seed), moss, 0.33 * less)
    return FORMS[what](rock, seed).image()


# The name each form gives its block. The pack's own cobblestone and mossy cobblestone are stone's.
NAMES = {
    "cobbled": "cobbled_{}", "mossy_cobbled": "mossy_cobbled_{}", "polished": "polished_{}", "chiseled": "chiseled_{}",
    "bricks": "{}_bricks", "cracked_bricks": "cracked_{}_bricks", "mossy_bricks": "mossy_{}_bricks",
}
MADE = {NAMES[what].format(rock): (rock, what) for rock in ROCKS for what in NAMES if (rock, what) not in (("stone", "cobbled"), ("stone", "mossy_cobbled"))}
PICTURES = {name: Picture(f"{BLOCKS}{name}.png", lambda rock=rock, what=what: form(rock, what), "face" if what in ("polished", "chiseled") else "block",
                          beside=(f"{BLOCKS}{rock}.png", f"{BLOCKS}oak_planks.png")) for name, (rock, what) in MADE.items()}
