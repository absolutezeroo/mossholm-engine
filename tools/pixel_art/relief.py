"""Rock as a relief that light falls on. Flat patches of tone, however well placed, are paper cut out: what makes a face look like stone
is that it has hollows and humps, lit from the upper left, and that between a light and a dark there is always a tone.

A rock is a height at each point of a tile that joins itself, made of forms (`lumps`, `lenses`, `cracks`), and the tone its matter has of
itself. `lit` gives how light each pixel is; `toned` puts it in a few tones, so much of each, and takes away the pixels left alone.
It is worked out four times finer than it is drawn."""
import math
import random

import numpy as np

from tiling import Tile

FINE, SIDE = 4, 32
N = FINE * SIDE
_Y, _X = (np.mgrid[:N, :N] + 0.5) / FINE


def near(x, y):
    """From (x, y) to every point, the short way round."""
    return (_X - x + SIDE / 2) % SIDE - SIDE / 2, (_Y - y + SIDE / 2) % SIDE - SIDE / 2


def soft(field, wide, high=None):
    """`field` blurred by so many pixels; the tile goes on past its edges."""
    fy, fx = np.fft.fftfreq(N, 1 / FINE)[:, None], np.fft.fftfreq(N, 1 / FINE)[None, :]
    keep = np.exp(-2 * np.pi ** 2 * ((fx * wide) ** 2 + (fy * (wide if high is None else high)) ** 2))
    return np.fft.ifft2(np.fft.fft2(field) * keep).real


def rough(seed, wide, high=None):
    """An uneven ground, from about -2 to 2: what bends an edge that would be straight, or roughens a face."""
    field = soft(np.random.default_rng(seed).standard_normal((N, N)), wide, high)
    return field / field.std()


def seeds(seed, across, down=None, loose=0.4):
    """Points strewn evenly and not in rows: [(x, y)]."""
    rng, down = random.Random(seed), down or across
    wide, high = SIDE / across, SIDE / down
    return [((i + 0.5 * (j % 2) + 0.5 + rng.uniform(-loose, loose)) * wide, (j + 0.5 + rng.uniform(-loose, loose)) * high)
            for j in range(down) for i in range(across)]


def lumps(points, lean=0.0, turn=0.0, flat=1.0, corners=2.0, bend=None, sizes=None):
    """Stones one against the other, each a hump that falls to where it meets the next. Returns (height 0 to 1, which one, how near the
    joint: 0 on it). `turn` in degrees and `flat`, how much longer than high; `corners`: 2 round, 1 a lozenge, 4 a block; `bend`: two
    uneven grounds that bend their edges; `sizes`: how large each is, 1 as the others."""
    c, s = math.cos(math.radians(turn)), math.sin(math.radians(turn))
    far = []
    for k, (x, y) in enumerate(points):
        dx, dy = near(x, y)
        if bend is not None:
            dx, dy = dx + bend[0], dy + bend[1]
        along, across = (dx * c + dy * s) / flat ** 0.5, (dy * c - dx * s) * flat ** 0.5
        along = along + lean * across
        far.append((np.abs(along) ** corners + np.abs(across) ** corners) ** (1 / corners) / (sizes[k] if sizes else 1.0))
    far = np.array(far)
    which = far.argmin(axis=0)
    two = np.sort(far, axis=0)[:2]
    joint = two[1] - two[0]
    return 1 - two[0] / two[0].max(), which, joint


def lenses(seed, count, wide, high, turn=0.0, bend=None):
    """Long low swellings and hollows, one over the other: the beds of a rock. `wide` and `high`: from and to, half of each."""
    rng, out = random.Random(seed), np.zeros((N, N))
    c, s = math.cos(math.radians(turn)), math.sin(math.radians(turn))
    for k in range(count):
        dx, dy = near(rng.uniform(0, SIDE), rng.uniform(0, SIDE))
        if bend is not None:
            dx, dy = dx + bend[0], dy + bend[1]
        w, h = rng.uniform(*wide), rng.uniform(*high)
        out += (1 if k % 2 else -1) * np.exp(-(((dx * c + dy * s) / w) ** 2 + ((dy * c - dx * s) / h) ** 2))
    return out


def cracks(paths, wide=0.55, bend=None):
    """Broken lines, each [(x, y), ...], open in their middle and closed at their ends: 1 in a crack, 0 away from it."""
    out = np.zeros((N, N))
    for path in paths:
        long = len(path) - 1
        for k, ((x0, y0), (x1, y1)) in enumerate(zip(path, path[1:])):
            steps = max(2, round(4 * math.hypot(x1 - x0, y1 - y0)))
            for i in range(steps):
                u = (k + i / steps) / long
                dx, dy = near(x0 + (x1 - x0) * i / steps, y0 + (y1 - y0) * i / steps)
                if bend is not None:
                    dx, dy = dx + bend[0], dy + bend[1]
                open_ = wide * min(1.0, 3.5 * min(u, 1 - u) + 0.25)
                out = np.maximum(out, np.exp(-((dx ** 2 + dy ** 2) / open_ ** 2)))
    return out


def lit(height, matter=0.0, steep=1.0, hollow=0.6, even=0.8):
    """How light each of the 32 x 32 pixels is. `steep`: how much a slope takes the light, from the upper left and more from above;
    `hollow`: how dark it is at the bottom of things; `matter`: what its tone is of itself; `even`: how much of what is larger than a
    fourth of the tile is taken out, for that is what one counts from block to block."""
    dx, dy = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) * FINE / 2, (np.roll(height, -1, 0) - np.roll(height, 1, 0)) * FINE / 2
    light = steep * (0.55 * dx + 0.85 * dy) + hollow * (height - soft(height, 2.2)) + matter
    light = light - even * (soft(light, 5.0) - light.mean())
    return light.reshape(SIDE, FINE, SIDE, FINE).mean(axis=(1, 3))


def toned(light, tones, shares, alone=True):
    """A tile of `tones`, the darkest first, `shares` of a hundred of each. A pixel that no other of its tone touches goes to the tone most
    of its neighbours have, unless not `alone`."""
    edges = np.percentile(light, np.cumsum(shares)[:-1] * 100 / sum(shares))
    at = np.digitize(light, edges)
    for _ in range(2 if alone else 0):
        for y in range(SIDE):
            for x in range(SIDE):
                beside = [int(at[(y + b) % SIDE, (x + a) % SIDE]) for a, b in ((1, 0), (-1, 0), (0, 1), (0, -1))]
                corners = [int(at[(y + b) % SIDE, (x + a) % SIDE]) for a in (-1, 1) for b in (-1, 1)]
                if at[y, x] not in beside + corners:
                    at[y, x] = sorted(beside)[1 if at[y, x] < np.mean(beside) else 2]
    tile = Tile(tones)
    for y in range(SIDE):
        for x in range(SIDE):
            tile.put(x, y, int(at[y, x]))
    return tile
