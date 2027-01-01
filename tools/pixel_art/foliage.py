"""Crowns: leaves laid one over another with holes between them. Those behind are in the shade and plain, those before have a side to the light, a
side away from it and a rib, and a dark line parts them from what is behind: without it they are one stain. Each leaf turns as it likes; by
quarter turns they make a tartan. A picture is a grid of numbers of tones, 1 the darkest to 5, {(x, y): tone}; no number is a hole."""
import math
import random

import numpy as np

import relief as R

SIDE = R.SIDE
_Y, _X = np.mgrid[:SIDE, :SIDE] + 0.5


def _from(x, y):
    """How far each pixel is from (x, y), the short way round."""
    return (_X - x + SIDE / 2) % SIDE - SIDE / 2, (_Y - y + SIDE / 2) % SIDE - SIDE / 2


def leaf(x, y, way, long, wide, lobes=0.0, bend=0.0, blunt=0.8, rib=True):
    """A leaf that goes from (x, y) towards `way` (radians). `wide`: half of it; `lobes`: how deep its edge goes in and out; `bend`: how it
    curves; `blunt`: under 1 it is broad near its stalk, above near its tip."""
    dx, dy = _from(x, y)
    along, across = dx * math.cos(way) + dy * math.sin(way), dy * math.cos(way) - dx * math.sin(way)
    part = np.clip(along / long, 0, 1)
    across = across - bend * np.sin(part * math.pi) * long * 0.18
    half = wide * np.sin(np.pi * part ** blunt) ** 0.75 * (1 + 0.3 * lobes * np.cos(part * math.pi * 6 + 0.6))
    light = across * (1 if 0.5 * math.sin(way) + 0.8 * math.cos(way) > 0 else -1) < 0
    out = {}
    for j, i in zip(*np.where((along >= 0) & (along <= long) & (np.abs(across) <= half))):
        off = abs(across[j, i])
        tone = 4 if light[j, i] else 3
        if rib and off < 0.5 and part[j, i] < 0.85:
            tone = 2
        elif light[j, i] and 0.25 < part[j, i] < 0.7 and half[j, i] - off > 0.6 and off > 0.9:
            tone = 5
        out[int(i), int(j)] = tone
    return out


def spray(x, y, way, long, needle):
    """A twig aslant, needles on both its sides that lean to its tip: every other pixel, so that each is seen; filled near the twig."""
    sx, sy = ((1, -1), (1, 1), (-1, 1), (-1, -1))[int(way / (math.pi / 2)) % 4]
    x, y, long, out = int(x), int(y), int(long * 0.72), {}
    for k in range(long):
        far = max(1, round(needle * min(1, (long - k) / long * 1.5) * min(1, (k + 2.5) / 3.5)))
        for z in range(1, far + 1):
            for dx, dy in ((0, sy * z), (sx * z, 0)):
                at = ((x + sx * k + dx) % SIDE, (y + sy * k + dy) % SIDE)
                if k % 2 == 0:
                    out[at] = (5 if z >= far - 1 else 4) if dy < 0 or dx < 0 else (4 if z == far else 3)
                elif z <= far * 0.45:
                    out[at] = 2
    for k in range(long):
        out[(x + sx * k) % SIDE, (y + sy * k) % SIDE] = 2
    return out


def bloom(x, y, way, wide, petals=5):
    """A flower open towards us: round petals with a line between them, its heart dark."""
    hearts = [(x + math.cos(way + k * 2 * math.pi / petals) * wide * 0.62, y + math.sin(way + k * 2 * math.pi / petals) * wide * 0.62) for k in range(petals)]
    nearest, second = np.sort(np.array([np.hypot(*_from(*heart)) for heart in hearts]), 0)[:2]
    dx, dy = _from(x, y)
    out = {}
    for j, i in zip(*np.where(nearest < wide * 0.52)):
        out[int(i), int(j)] = 3 if second[j, i] - nearest[j, i] < 0.7 else 5 if dx[j, i] * 0.6 + dy[j, i] * 0.8 < 1.2 else 4
    for i, j, tone in ((0, 0, 1), (1, 0, 2), (-1, 0, 2), (0, 1, 2), (0, -1, 2)):
        out[math.floor(x + i) % SIDE, math.floor(y + j) % SIDE] = tone
    return out


def _centred(x, y, form):
    """The form with its middle on (x, y)."""
    away = [((i - x + SIDE / 2) % SIDE - SIDE / 2, (j - y + SIDE / 2) % SIDE - SIDE / 2) for i, j in form]
    mx, my = sum(i for i, _ in away) / len(away), sum(j for _, j in away) / len(away)
    return {(math.floor(i - mx + 0.5) % SIDE, math.floor(j - my + 0.5) % SIDE): tone for (i, j), tone in form.items()}


def _lay(at, form, parted):
    """`form` over what is there; `parted`: (tone, is it under it or at its right) -> the tone of a pixel beside it."""
    for i, j in form:
        for di, dj in ((1, 0), (0, 1), (1, 1), (-1, 0), (0, -1)):
            beside = ((i + di) % SIDE, (j + dj) % SIDE)
            if beside not in form and beside in at:
                at[beside] = parted(at[beside], di + dj)
    at.update(form)


def crown(seed, behind, before, far, near):
    """Leaves in two depths. `behind`, `before`: (random, x, y, way) -> a form; `far`, `near`: how many across and down."""
    rng, at = random.Random(seed), {}
    for depth, (form, many) in enumerate(((behind, far), (before, near))):
        places = R.seeds(seed + depth * 31, *many, 0.34)
        rng.shuffle(places)
        turn = rng.uniform(0, 6.28)
        for k, (x, y) in enumerate(places):
            one = _centred(x, y, form(rng, x, y, turn + k * 2.4))
            if depth == 0:
                _lay(at, {place: 2 if tone > 3 else 1 for place, tone in one.items()}, lambda tone, way: 1 if way > 0 else max(1, tone - 1))
            else:
                _lay(at, one, lambda tone, way: 1)
    return at


def blossom(seed, behind, before, far, near, leaves=(3, 3)):
    """Flowers over loose petals, with a few leaves between: theirs are the tones "a" to "d"."""
    rng, at = random.Random(seed), {}
    for depth, (form, many) in enumerate(((behind, far), (before, near))):
        places = R.seeds(seed + depth * 31, *many, 0.34)
        rng.shuffle(places)
        turn = rng.uniform(0, 6.28)
        for k, (x, y) in enumerate(places):
            one = _centred(x, y, form(rng, x, y, turn + k * 2.4))
            if depth == 0:
                _lay(at, {place: 3 if tone > 3 else 2 for place, tone in one.items()}, lambda tone, way: 2)
            else:
                _lay(at, one, lambda tone, way: 1 if way > 1 else 2)
        if depth == 0:
            for x, y in R.seeds(seed + 77, *leaves, 0.4):
                at.update({place: " abcd"[tone - 1] for place, tone in leaf(x, y, rng.uniform(0, 6.28), 8, 2.3).items()})
    return at
