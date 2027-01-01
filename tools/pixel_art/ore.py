"""Ores: a mineral has a form of its own, known in any rock, and the rock goes on round it. It is flat, a part of the face that was cut
through: shaded as a ball it is a thing laid on the rock. Lumps are drawn by hand, as grids of letters; where they lie is another
matter in each rock, or five ores are one drawing."""
import random

from palette import rgba


def set_in(rock, lumps, tones, places, runs=(), seed=1):
    """The picture of `rock`, a tile, with the mineral in it. `lumps`: name -> grid, its letters named by `tones`; `places`: (name, x, y),
    the name after a `~` for its mirror: lumps that all lean one way are a pattern.
    `runs`: veins (see `vein`). The lower right lip of the rock catches the light, the one at the upper left does not: a mineral that is
    flush with the face, or a little under it."""
    filled, side = {}, rock.side
    for name, x, y in places:
        mirrored = name.startswith("~")
        for j, row in enumerate(lumps[name.lstrip("~")].strip("\n").split("\n")):
            for i, letter in enumerate(row.strip()[:: -1 if mirrored else 1]):
                if letter != ".":
                    filled[(x + i) % side, (y + j) % side] = tones[letter]
    for path in runs:
        filled.update({at: tones[letter] for at, letter in vein(path, side, seed).items()})
    lips = {((x + dx) % side, (y + dy) % side) for x, y in filled for dx, dy in ((0, 1), (1, 0))} - set(filled)
    eaves = {((x + dx) % side, (y + dy) % side) for x, y in filled for dx, dy in ((0, -1), (-1, 0))} - set(filled) - lips
    for group, way in ((lips, 1), (eaves, -1)):
        for x, y in group:
            rock.put(x, y, rock.get(x, y) + way)
    out = rock.image()
    for at, tone in filled.items():
        out.putpixel(at, rgba(tone))
    return out


def vein(path, side=32, seed=1):
    """A crooked vein: {(x, y): letter}. `path`: its points and, between two, how it is there: `m`, metal two pixels wide; `t`, a thread of
    one; `g`, gone green; `n`, lost in the rock. `b` is its plain tone, `k` its dark side, `c` where it shines, `p` and `q` its green."""
    out, rng = {}, random.Random(seed + len(path))
    for (x0, y0, kind), (x1, y1, _) in zip(path, path[1:]):
        steps = max(abs(x1 - x0), abs(y1 - y0))
        for i in range(steps):
            x, y = (round(a + (b - a) * i / steps) for a, b in ((x0, x1), (y0, y1)))
            flat = abs(x1 - x0) >= abs(y1 - y0)
            beside = ((x % side, (y + 1) % side) if flat else ((x + 1) % side, y % side))
            at = x % side, y % side
            if kind == "m":
                out[at] = "c" if rng.random() < 0.3 else "b"
                out.setdefault(beside, "k" if rng.random() < 0.75 else "b")
            elif kind == "t":
                out[at] = "k" if rng.random() < 0.4 else "b"
            elif kind == "g":
                out[at] = "q"
                out.setdefault(beside, "p" if rng.random() < 0.6 else "q")
    return out
