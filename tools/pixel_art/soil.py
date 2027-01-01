"""The ground one walks on: clods of earth, blades of grass, grains, pebbles. It is seen more than all the rest together, so it has volume
(`relief.py`) and stays quiet, and nothing in it is counted from block to block: each was picked among sixty by how even it is."""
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


def clods(tones, shares, seed, across=(8, 9), crumbly=1.0):
    """Earth, at two sizes at once: clods lit as a relief, and over them, pixel by pixel, what crumbles off. Clods alone are soft, a paved floor;
    crumbs alone are mud. `crumbly`: how much of the second. A tile."""
    points, rng = R.seeds(seed, *across, 0.45), random.Random(seed)
    hump, _, joint = R.lumps(points, bend=[R.rough(seed + k, 1.6) for k in (1, 2)], sizes=[rng.choice((0.65, 0.85, 1, 1.2, 1.45)) for _ in points])
    large = R.lit(R.soft(1.5 * np.sqrt(np.clip(joint / 2.6, 0, 1)) + 2.4 * hump, 0.45), 0, 0.9, 1.4, 1.0)
    small = np.random.default_rng(seed).standard_normal((SIDE, SIDE))
    # Two or three pixels together, most of them aslant.
    small = small + 0.6 * np.roll(np.roll(small, 1, 1), -1, 0) + 0.35 * np.roll(small, 1, 1) + 0.2 * np.roll(small, 1, 0)
    return R.toned(large / large.std() + crumbly * small / small.std(), tones, shares)


def strewn(image, lumps, tones, places):
    """`image` with small things drawn by hand on it: `lumps` name -> rows of letters of `tones`; `places`: (name, x, y)."""
    for name, x, y in places:
        for j, row in enumerate(lumps[name]):
            for i, letter in enumerate(row):
                if letter != ".":
                    image.putpixel(((x + i) % SIDE, (y + j) % SIDE), rgba(tones[letter]))
    return image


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
