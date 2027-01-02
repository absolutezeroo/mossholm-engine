"""Ores: a mineral has a form of its own, known in any rock, and the rock goes on round it. Its form is drawn by hand, as a grid, or is a
vein; the light on it comes from a relief, as the rock's does (`relief.py`): facets with edges, never the one shade of a ball, which is a
thing laid on the rock. It stands out of the face a little, so the rock is in its shadow at its lower right. Where it lies is another
matter in each rock, or five ores are one drawing."""
import random
from dataclasses import dataclass

import numpy as np
from PIL import Image

import relief
from palette import rgba


@dataclass(frozen=True)
class Gleam:
    """A light that goes over a metal now and then, from the upper left to the lower right, and the sparks it strikes on the way. It is drawn
    on the metal, which the world lights: it shines by a torch and by day, and not in the dark, where it would tell of an ore from afar."""
    tones: tuple        # two, past the lightest of the metal: where the light is, and a spark
    sparks: int         # how many lumps strike one
    rest_ms: int        # how long nothing happens; not the same of two metals, or a wall of both blinks as one
    frames: int = 7     # that it takes to go over the block
    frame_ms: int = 100

    def meta(self, name):
        steps = ", ".join(f"(frame: {k})" for k in range(1, self.frames + 1))
        return f"""// Animation of {name}.png (`TextureMeta` in crates/game_content/src/texture_meta.rs), written with it by
// `tools/pixel_art/studio.py`: a light goes over the metal now and then, in each block at its own time. It fades from a frame
// to the next, so the long rest ends on the same frame it began with.
(
    animation: (
        frame_ms: {self.frame_ms},
        order: steps([(frame: 0, ms: {self.rest_ms}), (frame: 0), {steps}]),
        interpolate: true,
        start: scattered,
    ),
)
"""


def form(lumps, places, side=32):
    """{pixel: letter} of the lumps laid at `places`: (name, x, y), the name after a `~` for its mirror: lumps that all lean one way are
    a pattern. In a grid `#` is the mineral and `g` what the air made of it."""
    out = {}
    for name, x, y in places:
        for j, row in enumerate(lumps[name.lstrip("~")].strip("\n").split("\n")):
            for i, letter in enumerate(row.strip()[:: -1 if name.startswith("~") else 1]):
                if letter != ".":
                    out[(x + i) % side, (y + j) % side] = letter
    return out


def set_in(rock, held, tones, shares, facets, seed=1, gone=None, gleam=None, host=None, light=None):
    """The picture of `rock`, a tile, with the mineral `held` in it ({pixel: letter}). `tones` and `shares`: as for `relief.toned`, of the
    mineral alone; `facets`: how many across the tile and how much each has a light of its own; `gone`: the tones of what the air
    made of it, where its letter is `g`, three; `gleam`: the strip of its frames then, the first as it is at rest;
    `host`: ({pixel: how light, 0 to 1}, tones) of a paler stone the mineral came with, which lies in the rock and under it; `light`: how light each of its pixels is, when its maker knows its facets."""
    side = rock.side
    there = np.zeros((side, side))
    for x, y in held:
        there[y, x] = 1
    if light is None:
        fine = np.kron(there, np.ones((relief.FINE, relief.FINE)))
        across, own = facets
        points = relief.seeds(seed, across)
        bend = [0.5 * relief.rough(seed + k, 1.5) for k in (1, 2)]
        hump, which, joint = relief.lumps(points, corners=1.5, bend=bend)
        light = relief.lit(2.4 * relief.soft(fine, 0.6) + 1.0 * np.minimum(joint, 1.2) + 2.0 * hump, own * np.random.default_rng(seed).uniform(-1, 1, len(points))[which],
                           0.9, 0.5, 0.0)
    at = sorted(held)
    level = np.array([light[y, x] for x, y in at])
    steps = np.digitize(level, np.percentile(level, np.cumsum(shares)[:-1] * 100 / sum(shares)))
    # A facet of one pixel is dirt: it comes a tone nearer those beside it.
    step_at = dict(zip(at, map(int, steps)))
    for _ in range(2):
        for (x, y), step in list(step_at.items()):
            beside = sorted(step_at[near] for dx in (-1, 0, 1) for dy in (-1, 0, 1) if (dx or dy) and (near := ((x + dx) % side, (y + dy) % side)) in step_at)
            if len(beside) > 2 and step not in beside:
                step_at[x, y] = step + (1 if beside[len(beside) // 2] > step else -1)
    # The rock in the shadow of what stands out of it, and a hair lighter where that faces it.
    for dx, dy, way in ((-1, 0, 1), (0, -1, 1), (1, 1, -1), (1, 0, -1), (0, 1, -2)):
        for x, y in {((x + dx) % side, (y + dy) % side) for x, y in held} - set(held):
            rock.put(x, y, max(0, min(len(rock.tones) - 1, rock.get(x, y) + way)) if way < 0 else rock.get(x, y))
    ground = rock.image()
    if host:
        at_host, ramp_host = host
        under = {((x + dx) % side, (y + dy) % side) for x, y in held for dx, dy in ((1, 1), (0, 1), (1, 0))}
        for pixel, lit in at_host.items():
            k = min(len(ramp_host) - 1, int(lit * len(ramp_host)))
            ground.putpixel(pixel, rgba(ramp_host[max(0, k - (pixel in under))]))

    def at_moment(more, sparks=()):
        out = ground.copy()
        ramp = (*tones, *(gleam.tones if gleam else ()))
        for pixel, step in step_at.items():
            green = gone and held[pixel] == "g"
            out.putpixel(pixel, rgba(gone[min(2, step * 3 // len(tones))] if green else ramp[min(len(tones), step + more(pixel))]))
        for (x, y), arms in sparks:
            for way in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                for far in range(1, arms + 1):
                    pixel = (x + far * way[0]) % side, (y + far * way[1]) % side
                    out.putpixel(pixel, rgba(ramp[-2] if far == 1 else ramp[-3]))
            out.putpixel((x, y), rgba(ramp[-1]))
        return out

    still = at_moment(lambda pixel: 0)
    if not gleam:
        return still
    along = lambda x, y: x + 0.6 * y
    struck = _struck({pixel: step for pixel, step in step_at.items() if held[pixel] != "g"}, gleam.sparks, side)
    strip = Image.new("RGBA", (side, side * (gleam.frames + 1)))
    strip.paste(still, (0, 0))
    before, last = (way(along(*pixel) for pixel in step_at) for way in (min, max))
    reach = last - before
    for k in range(gleam.frames):
        middle = before + reach * (k + 0.5) / gleam.frames
        away = lambda pixel: abs(along(*pixel) - middle)
        more = lambda pixel: 2 if away(pixel) < 3.2 else 1 if away(pixel) < 6.5 else 0
        sparks = [(pixel, 2) for pixel in struck if away(pixel) <= reach / gleam.frames / 2]
        strip.paste(at_moment(more, sparks), (0, side * (k + 1)))
    return strip


def _struck(level, many, side):
    """The lightest pixels of a metal that are far from one another: where the light strikes a spark."""
    out = []
    for pixel in sorted(level, key=lambda p: (-level[p], p[0] * 7 % 11, p)):
        if len(out) < many and all(max(min((a - b) % side, (b - a) % side) for a, b in zip(pixel, other)) > 8 for other in out):
            out.append(pixel)
    return out


def vein(path, side=32, seed=1):
    """A crooked vein: {pixel: letter}. `path`: its points and, between two, how it is there: `m`, metal two or three pixels wide; `t`, a
    thread of one or two; `g`, gone green; `n`, lost in the rock."""
    out, rng = {}, random.Random(seed + len(path))
    for (x0, y0, kind), (x1, y1, _) in zip(path, path[1:]):
        steps = max(abs(x1 - x0), abs(y1 - y0))
        flat = abs(x1 - x0) >= abs(y1 - y0)
        for i in range(steps if kind != "n" else 0):
            x, y = (round(a + (b - a) * i / steps) for a, b in ((x0, x1), (y0, y1)))
            wide = {"m": 2 + (rng.random() < 0.45), "g": 2, "t": 1 + (rng.random() < 0.3)}[kind]
            for k in range(wide):
                out.setdefault(((x + (0 if flat else k)) % side, (y + (k if flat else 0)) % side), "g" if kind == "g" else "#")
    return out
