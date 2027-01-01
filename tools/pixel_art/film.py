"""An animated texture as the game plays it: a strip of frames and its `.mossmeta`, each block at its own time, on a wall. A strip on a
sheet shows what is drawn; whether it is a shine or a blink is seen only as it moves."""
import random

import numpy as np
from PIL import Image

import ron

A_SECOND = 20


def steps(meta):
    """[(frame, milliseconds)] of a `.mossmeta` that gives its steps, as `TextureAnimation::compile` reads them."""
    said = ron.read(meta)["animation"]
    order = said["order"]
    return [(one["frame"], one.get("ms", said.get("frame_ms", 100))) for one in (order[1][0] if isinstance(order, tuple) else order)]


def at(strip, played, ms):
    """The picture at a moment: a frame fading into the next."""
    ms %= sum(long for _, long in played)
    for k, (now, long) in enumerate(played):
        if ms < long:
            return strip[now] + (strip[played[(k + 1) % len(played)][0]] - strip[now]) * (ms / long)
        ms -= long


def wall(pictures, ground, seconds=6.0, across=7, down=4, times=4, seed=3):
    """`pictures`: (strip, meta) of each kind, strewn in a wall of `ground`; the frames of a film."""
    rng, side = random.Random(seed), ground.width
    lay = lambda image: np.asarray(image.convert("RGB")).astype(float)
    kinds = [([lay(strip.crop((0, y, side, y + side))) for y in range(0, strip.height, side)], steps(meta)) for strip, meta in pictures]
    cells = {}
    for k, (x, y) in enumerate(rng.sample([(x, y) for x in range(across) for y in range(down)], across * down // 2)):
        kind = kinds[k % len(kinds)]
        cells[x, y] = kind, rng.random() * sum(long for _, long in kind[1])
    plain, out = np.tile(lay(ground), (down, across, 1)), []
    for k in range(round(seconds * A_SECOND)):
        whole = plain.copy()
        for (cx, cy), ((strip, played), ahead) in cells.items():
            whole[cy * side:(cy + 1) * side, cx * side:(cx + 1) * side] = at(strip, played, ahead + 1000 * k / A_SECOND)
        out.append(whole.astype("uint8"))
    # A palette by what colours there are, not by how much of each: most of a wall is rock.
    seen = np.unique(np.concatenate([one.reshape(-1, 3) for one in out]) // 4, axis=0) * 4 + 2
    palette = Image.fromarray(seen[None].astype("uint8")).quantize(256, Image.Quantize.MEDIANCUT)
    return [Image.fromarray(one).quantize(palette=palette, dither=Image.Dither.NONE).resize((across * side * times, down * side * times), Image.Resampling.NEAREST) for one in out]
