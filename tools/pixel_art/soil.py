"""The ground one walks on: blades of grass, grains, pebbles. It is seen more than all the rest together, so it has volume
(`relief.py`) and stays quiet, and nothing in it is counted from block to block: each was picked among sixty by how even it is."""
import math
import random

import numpy as np
from PIL import Image

import relief as R
from palette import rgba

SIDE = R.SIDE


def of_tones(at, tones):
    """The picture of a grid of numbers of tones."""
    out = Image.new("RGBA", (SIDE, SIDE))
    for y in range(SIDE):
        for x in range(SIDE):
            out.putpixel((x, y), rgba(tones(x, y)[at[y][x]] if callable(tones) else tones[at[y][x]]))
    return out


def gathered(at, rounds=2):
    """Numbers of tones with no pixel alone: one that touches none of its tone comes a tone nearer those round it. What lies outside is `None`."""
    at = {(x, y): at[y][x] for y in range(SIDE) for x in range(SIDE)} if not isinstance(at, dict) else dict(at)
    for _ in range(rounds):
        for (x, y), tone in list(at.items()):
            beside = sorted(at[near] for dx in (-1, 0, 1) for dy in (-1, 0, 1) if (dx or dy) and (near := ((x + dx) % SIDE, (y + dy) % SIDE)) in at)
            if beside and tone not in beside:
                middle = beside[len(beside) // 2]
                at[x, y] = tone + (middle > tone) - (middle < tone)
    return at


def blades(seed, many=430, long=(3, 5), tones=6):
    """Grass seen from above and a little from the south: blades that stand one before the other, dark at their foot and light at their tip, this
    one higher than that. A grid of numbers of tones. Laid twice: what is at the top is covered by what grows under it, in the next block."""
    rng = random.Random(seed)
    grown = [(rng.uniform(0, SIDE), rng.uniform(0, SIDE), rng.choice((-0.5, -0.25, 0, 0, 0.25, 0.5)), rng.randint(*long), rng.choice((2, 3, 3, 4, 4, 5))) for _ in range(many)]
    at = np.full((SIDE, SIDE), 1)
    for x, y, lean, high, tip in sorted(((x, y + turn * SIDE, *more) for x, y, *more in grown for turn in (0, 1)), key=lambda blade: blade[1]):
        for i in range(high):
            # Two pixels at least of each tone: a blade is a stroke, and one pixel a grain.
            at[int(y - i) % SIDE, int(x + lean * i) % SIDE] = max(0, min(tones - 1, tip - (high - 1 - i) // 2))
    return at


def fringe(at, seed, deep=(4, 6), hang=(1, 4)):
    """How far down the side of a block each column of its grass `at` hangs: {(x, y): number of tone}. A few blades fall lower than the others,
    two columns or more apart, and each ends in the shade."""
    rng, out = random.Random(seed), {}
    level = rng.randint(*deep)
    low = [0] * SIDE
    for x in range(SIDE):
        level = max(deep[0], min(deep[1], level + rng.choice((-1, 0, 0, 1))))
        low[x] = level
    level_of, x = list(low), 1
    while x < SIDE - 1:
        low[x] += rng.randint(*hang)
        x += rng.randint(1, 3)
    for x in range(SIDE):
        for y in range(low[x]):
            # Lighter above, where it is the edge of the top; what hangs from it in the shade.
            tone = int(at[y][x]) + (y == 0)
            left = low[x] - y
            out[x, y] = max(0, min(5, tone if y < level_of[x] else 2 if (x * 7 + y) % 3 else 1) - (left == 1))
    return gathered(out)


def grains(tones, shares, seed):
    """Sand: grain by grain, with next to nothing of the small ridges the wind leaves. A tile."""
    ridges = R.lit(R.lenses(seed, 110, (2.5, 5), (1.0, 1.9), -24, (0, 0.8 * R.rough(seed + 50, 4))), 0, 0.5, 0.5, 1.0)
    grain = np.random.default_rng(seed).standard_normal((SIDE, SIDE))
    grain = grain + 0.55 * np.roll(np.roll(grain, 1, 1), -1, 0) + 0.3 * np.roll(np.roll(grain, 1, 1), 1, 0)
    return R.toned(ridges / ridges.std() + 2.2 * grain / grain.std(), tones, shares)


def pebbles(kinds, shares, seed, across=(8, 9), which=(0, 1, 0, 2, 0, 1)):
    """Small stones of several rocks thrown together, each lit on its own. `kinds`: the tones of each rock, close to one another, or some are
    counted; `which`: the rock of each, in turn. A picture."""
    points, rng = R.seeds(seed, *across, 0.46), random.Random(6)
    hump, owner, joint = R.lumps(points, corners=2.3, flat=1.25, turn=-25, bend=[0.5 * R.rough(k, 1.5) for k in (1, 2)],
                                 sizes=[rng.choice((0.7, 0.85, 1, 1.2, 1.4)) for _ in points])
    own = np.array([rng.uniform(-0.25, 0.25) for _ in points])[owner]
    at = R.toned(R.lit(R.soft(1.3 * np.minimum(joint, 1.7) + 3.6 * hump, 0.4), own, 0.9, 1.0), kinds[0], shares).cells
    of = owner[R.FINE // 2:: R.FINE, R.FINE // 2:: R.FINE]
    rock = [which[(k % across[0] + k // across[0] * 2) % len(which)] for k in range(len(points))]
    return of_tones(at, lambda x, y: kinds[rock[of[y, x]]])


def turned(mark, rng):
    """A mark as it is drawn or seen in a mirror, never upside down: its light stays above."""
    return tuple(row[::-1] for row in mark) if rng.random() < 0.5 else mark


def lettered(at, tones):
    """The picture of a grid of letters {(x, y): letter}, each a key of `tones`."""
    out = Image.new("RGBA", (SIDE, SIDE))
    for place, letter in at.items():
        out.putpixel(place, rgba(tones[letter]))
    return out


def strewn(clods, marks, stones, seed, across=(4, 5)):
    """Earth: a ground, clods over it, and small marks between them that keep their distance from those of their kind. Every form is rows of
    letters drawn by hand, "." the ground; "#" is shade, which falls on the ground alone. `clods`: their forms;
    `marks`: [(forms, how many)], the first laid first; `stones`: the same, one pair, laid on the clods. A grid of letters for `lettered`."""
    rng, at = random.Random(seed), {(x, y): "." for y in range(SIDE) for x in range(SIDE)}

    def cells(mark, x, y):
        return [((x + i) % SIDE, (y + j) % SIDE, letter) for j, row in enumerate(mark) for i, letter in enumerate(row) if letter != "."]

    def free(x, y):
        return at[x % SIDE, y % SIDE] == "."

    for x, y in R.seeds(seed, *across, 0.3):
        for i, j, letter in cells(turned(rng.choice(clods), rng), int(x), int(y)):
            if letter != "#" or free(i, j):
                at[i, j] = letter
    for x, y in R.seeds(seed + 900, 2, 3, 0.35)[:stones[1]]:
        at.update({(i, j): letter for i, j, letter in cells(turned(rng.choice(stones[0]), rng), int(x), int(y))})
    for forms, many in marks:
        laid = []
        for _ in range(many):
            best = None
            for _ in range(30):
                mark = turned(rng.choice(forms), rng)
                x, y = rng.randrange(SIDE), rng.randrange(SIDE)
                here = cells(mark, x, y)
                if not all(free(i, j) for i, j, _ in here):
                    continue
                touching = sum(not free(i + dx, j + dy) for i, j, _ in here for dx, dy in ((0, 1), (1, 0), (0, -1), (-1, 0)))
                away = min((math.hypot((x - p + 16) % SIDE - 16, (y - q + 16) % SIDE - 16) for p, q in laid), default=SIDE / 2)
                good = min(away, 7) - 0.3 * touching + rng.random()
                if best is None or good > best[0]:
                    best = (good, x, y, here)
            if best is not None:
                laid.append(best[1:3])
                at.update({(i, j): letter for i, j, letter in best[3]})
    return at


def hollowed(at, solid):
    """Earth of `strewn` with depth between its clods: the ground at the lower right of what is `solid`, and round a shade, darker ("-"), the
    heart of a shade darker still ("=")."""
    out = dict(at)
    for (x, y), letter in at.items():
        shades = sum(at[(x + i) % SIDE, (y + j) % SIDE] == "#" for i, j in ((0, 1), (1, 0), (0, -1), (-1, 0)))
        if letter == "." and (shades or at[x, (y - 1) % SIDE] in solid or at[(x - 1) % SIDE, y] in solid):
            out[x, y] = "-"
        elif letter == "#" and shades >= 2:
            out[x, y] = "="
    return out


def hung(under, over, seed, edge, shade):
    """The side of a block whose top is covered: the picture `over` of its top falls over `under`, uneven, a few tufts lower than the rest and
    ended by the tone `edge`; `shade` is what it casts below."""
    rng, out, low, level = random.Random(seed), under.copy(), [], 6
    for _ in range(SIDE):
        level = max(5, min(7, level + rng.choice((-1, 0, 0, 1))))
        low.append(level)
    x = 1
    while x < SIDE - 1:
        wide, more = rng.choice((1, 2, 2)), rng.randint(1, 3)
        for i in range(wide):
            low[(x + i) % SIDE] += more
        x += wide + rng.randint(2, 4)
    for x, deep in enumerate(low):
        for y in range(deep):
            out.putpixel((x, y), over.getpixel((x, y)))
        if deep > 7:
            out.putpixel((x, deep - 1), rgba(edge))
        for y in range(deep, deep + 1 + (rng.random() < 0.35)):
            out.putpixel((x, y), rgba(shade))
    return out
