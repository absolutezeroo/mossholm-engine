"""Stone: tones close to one another, in strokes that lie along its beds, or round stones with a shadow between."""
import math
import random

from tiling import Tile


def strata(tones, seed, strokes=150, long=(3, 9)):
    """Raw stone: strokes one pixel high, laid level, a second one often half under the first. `tones` are four."""
    rng = random.Random(seed)
    tile = Tile(tones, fill=1)
    for _ in range(strokes):
        x, y, size = rng.randrange(32), rng.randrange(32), rng.randint(*long)
        tone = rng.choices((0, 1, 2, 3), (4, 5, 6, 2))[0]
        for i in range(size):
            tile.put(x + i, y, tone)
        if rng.random() < 0.55:
            shift, under = rng.randint(-2, 3), max(2, size - rng.randint(1, 4))
            for i in range(under):
                tile.put(x + shift + i, y + 1, tone)
    return tile


def cobbles(tones, stones, seed=1):
    """Round stones of (x, y, half width, half height, turn in degrees), lit from the upper left. Each fades into the
    joint round it: a joint drawn as a line makes marbles. `tones`: six, the joints the darkest."""
    tile = Tile(tones)
    rng = random.Random(seed)
    # Pits two pixels long here and there, never one pixel out of two: a chequer is a pattern one sees.
    pits = [[0.0] * 32 for _ in range(32)]
    for _ in range(150):
        x, y, deep = rng.randrange(32), rng.randrange(32), rng.choice((-0.75, -0.6, 0.6))
        pits[y][x] = deep
        if rng.random() < 0.6:
            pits[(y + rng.choice((0, 1))) % 32][(x + 1) % 32] = deep
    for y in range(32):
        for x in range(32):
            best = None
            for cx, cy, wide, high, turn in stones:
                dx, dy = tile.near(x, y, cx, cy)
                c, s = math.cos(math.radians(turn)), math.sin(math.radians(turn))
                along, across = (dx * c + dy * s) / wide, (dy * c - dx * s) / high
                # Between a round and a square: stones have shoulders.
                far = (abs(along) ** 2.6 + abs(across) ** 2.6) ** (1 / 2.6)
                if best is None or far < best[0]:
                    best = far, dx / wide, dy / high
            far, dx, dy = best
            # Rough stone: pitted where it is lit, broken along each border.
            rough = pits[y][x]
            lit = 4.5 - 1.5 * dx - 2.0 * dy - 2.3 * far ** 2.4
            tile.put(x, y, max(0, round(lit + rough * (far < 1.05))))
    return tile
