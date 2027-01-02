"""What light and hair do to what a painter said: the whole animal is laid out as one surface (`tools/pixel_art/anatomy.py`), what
covers it is spread over that surface (`fur.py`, `wool.py`, `feathers.py`, `scales.py` there), and each texel gets a whole tone of
its colour. A lock takes the colour and the light of the place where it grows: so the border of two colours goes by locks, and a
body that turns away from the light does so in a few flat tones."""
import math

import numpy as np

import blocky
import palette
from beasts import PLAIN
from modelling import checks

BASE = 4       # where the colour itself is among its eight tones
TURNS = 1.75   # tones between what looks up and what looks sideways
TALL = 0.9     # and between the belly and the back
SHUT = 1.9     # and where two boxes meet
NARROW = 3     # texels: a colour narrower than this is a detail, and hair never hides it
MASKED = 6     # and on a head or a neck, where the masks, the blazes and the bibs are
SMALL = 22     # texels: and so is a spot smaller than this


def shut_in(points, normal, name, others):
    """How much the other boxes shut in each point: 0 in the open, 1 in a corner."""
    shut = np.zeros(len(points))
    for far, weight in ((0.7, 0.5), (1.6, 0.3), (2.8, 0.2)):
        inside = np.zeros(len(points), bool)
        for other, (middle, axes, half) in others:
            if other != name:
                inside |= (np.abs((points + normal * far - middle) @ axes.T) < half + 0.6).all(axis=1)
        shut += weight * inside
    return shut


def buried(points, normal, name, others):
    """Which points are inside another box, where no one sees them: nothing grows there, or it would come out at the edge."""
    inside = np.zeros(len(points), bool)
    for other, (middle, axes, half) in others:
        if other != name:
            inside |= (np.abs((points + normal * 0.05 - middle) @ axes.T) < half).all(axis=1)
    return inside


def enclosed(points, normals, own, solids, cubes):
    """(which points are inside another part, how much the parts shut in each), as `buried` and `shut_in` say it of boxes, for an animal that has forms. `solids`: [(form, body, mesh)];
    `own`: the (form, body) these points are of, which shuts them in too where it is hollow."""
    hidden, shut = np.zeros(len(points), bool), np.zeros(len(points))
    for form, body, mesh in solids:
        if (form, body) != own:
            hidden |= checks.inside(points + normals * 0.05, mesh)
    hidden |= buried(points, normals, None, cubes)
    for far, weight in ((0.9, 0.5), (1.9, 0.3), (3.2, 0.2)):
        at = points + normals * far
        near = np.zeros(len(points), bool)
        for form, body, mesh in solids:
            near |= checks.inside(at, mesh)
        for _, (middle, axes, half) in cubes:
            near |= (np.abs((at - middle) @ axes.T) < half + 0.3).all(axis=1)
        shut += weight * near
    return hidden, shut


def details(said, part):
    """Where a face has a colour in so narrow a place, or so small a one, that hair would hide it: a stripe, a spot."""
    names = np.array([[ramp for ramp, _ in line] for line in said], object)
    high, wide = names.shape
    narrow = min(MASKED if part in ("head", "neck") else NARROW, high, wide)
    out = np.zeros(names.shape, bool)
    for name in set(names.flat):
        mine = names == name
        # What no square of `narrow` texels of this colour covers is narrow; past the edge of the face it goes on.
        room = np.pad(mine, narrow - 1, mode="edge")
        full = np.lib.stride_tricks.sliding_window_view(room, (narrow, narrow)).all(axis=(2, 3))
        covered = np.lib.stride_tricks.sliding_window_view(full, (narrow, narrow)).any(axis=(2, 3))
        out |= mine & ~covered
        left = mine.copy()
        while left.any():
            blob = [tuple(np.argwhere(left)[0])]
            left[blob[0]] = False
            for r, c in blob:
                for y, x in ((r - 1, c), (r + 1, c), (r, c - 1), (r, c + 1)):
                    if 0 <= y < high and 0 <= x < wide and left[y, x]:
                        left[y, x] = False
                        blob.append((y, x))
            edge = any(r in (0, high - 1) or c in (0, wide - 1) for r, c in blob)
            if len(blob) < SMALL and not edge:
                out[tuple(np.array(blob).T)] = True
    return out


def finish(surface, beast):
    """What covers the animal laid over it: the colour of each texel, and its tone among eight, the same for all its coats."""
    surface.settle()
    which = ~surface.drawn & ~surface.hidden
    owner, mark, jitter = beast.grain(surface, which, beast.name)
    grown = np.where(owner < 0, np.arange(len(owner)), owner)
    # What grows from a detail has the colour its painter said, or the detail would spread.
    own = surface.keeps | surface.keeps[grown]
    ramp = np.where(own, surface.ramp, surface.ramp[grown])
    shade = np.where(own, surface.shade, surface.shade[grown])
    tone = BASE + 7.0 * np.clip(shade - 0.55, -0.3, 0.3) + surface.light[grown] + np.clip(mark, -2, 2) + jitter
    surface.ramp, surface.tone = ramp, np.clip(np.floor(tone + 0.5), 0, 7).astype(int)
    surface.owner, surface.mark = owner, mark


def colours(surface, ramps, image):
    """The animal in one of its coats."""
    soft = {name: [palette.rgba(one)[:3] for one in palette.coat(c)] for name, c in ramps.items()}
    hard = {name: blocky.ramp(c, 0.42, 1.32) for name, c in ramps.items()}
    put = image.putpixel
    for i, at in enumerate(surface.pixel):
        name = surface.ramp[i]
        if surface.drawn[i]:
            lit = 0 if name in PLAIN else 0.5 * surface.light[i]
            put(at, (*hard[name][min(max(math.floor(surface.shade[i] * 7 + lit + 0.5), 0), 7)], 255))
        else:
            put(at, (*soft[name][surface.tone[i]], 255))
    return image
