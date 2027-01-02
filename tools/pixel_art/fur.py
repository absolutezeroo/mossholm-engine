"""Fur: pointed locks that lie the way the hair goes, each over the root of the one behind. A lock is of one tone, so the
light of the body and the border of two colours go by locks, never by columns of texels."""
from dataclasses import dataclass

import numpy as np

import tufts

SHORT = {"head": 0.7, "leg": 0.85, "ear": 0.7}


def fur(long=3.0, strong=1.0, wide=1.15):
    """`long` and `wide` in units of 16 a block; `strong`: how much its locks show, 0 for a coat that lies flat."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        for part in sorted(set(surface.region[which])):
            here = which & (surface.region == part)
            size = SHORT.get(part, 1.0) * tufts.share(surface)
            l, w = long * size, max(wide * size, 0.8)
            seeds = tufts.spread(surface, here, 0.62 * (l * w) ** 0.5 + 0.35, f"{name} {part}")
            # A lock narrows to its point; its root goes under the one before it.
            measure = lambda along, across, l=l, w=w: (
                (across / (w * np.clip(1.05 - 0.75 * along / l, 0.25, 1.1))) ** 2 + (along / np.where(along > 0, l, 0.55 * l)) ** 2)
            texels, of, along, across, _ = tufts.belongs(surface, here, seeds, measure)
            one = tufts.draw(seeds, f"{name} {part} tone")
            two = tufts.draw(seeds, f"{name} {part} root")
            owner[texels] = seeds[of]
            jitter[texels] = (one[of] - 0.5) * 0.5
            lit = (one > 0.90 - 0.16 * strong)[of] & (along > 0.0) & (across < 0.6 * w)
            root = (two < 0.34 * strong)[of] & (along < -0.25 * l)
            mark[texels] = np.where(root, -1, np.where(lit, 1, 0))
        return owner, mark, jitter
    return cover


def spines(long=2.4, wide=0.55):
    """Spines: thin, close, each dark where it comes out from under the others and light at its tip."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        seeds = tufts.spread(surface, which, 1.15, name)
        measure = lambda along, across: (across / wide) ** 2 + (along / np.where(along > 0, long, 0.4 * long)) ** 2
        texels, of, along, across, _ = tufts.belongs(surface, which, seeds, measure)
        owner[texels] = seeds[of]
        mark[texels] = np.where(along > 0.30 * long, 2, np.where(along > 0.05 * long, 0, -2))
        return owner, mark, jitter
    return cover


@dataclass(frozen=True)
class Lay:
    """How the hair of one part of the body lies, in units of 16 a block."""
    long: float = 3.0
    # Half of a lock, across, at its widest.
    wide: float = 0.9
    # How many locks of a hundred part from the coat and throw a shade on those behind: the rest is where the eye rests.
    show: float = 0.5
    # How many of those catch the light at their tip, and how many have a dark strand up their middle.
    tip: float = 0.3
    strand: float = 0.2
    # How much one differs from its neighbours, in tones.
    own: float = 0.25


SMOOTH = {"trunk": Lay(3.4, 0.9, 0.30, 0.25, 0.25), "neck": Lay(3.2, 0.9, 0.5), "head": Lay(1.7, 0.6, 0.15, 0.2, 0.1, 0.15), "leg": Lay(2.2, 0.6, 0.15, 0.2, 0.2, 0.15),
          "ear": Lay(1.6, 0.5, 0.1, 0.1, 0.1, 0.1), "tail": Lay(3.0, 0.8, 0.5)}

# Texels: a patch of one colour smaller than this, inside another, is a crumb and not a lock.
CRUMB = 10


def combed(surface, sway=14.0, seed=7):
    """The way the hair lies all over the body, which `anatomy.lies` says with one line for a whole trunk: on a shoulder it falls down and back, along the flank it goes
    back, over the rump it turns down again, and nowhere is it quite straight: it wanders by `sway` degrees. Lines of (x, y, z), one a texel, along its face."""
    flow, trunk = surface.flow.copy(), surface.region == "trunk"
    if trunk.any():
        low, high = surface.place[trunk].min(0), surface.place[trunk].max(0)
        _, up, back = ((surface.place[trunk] - low) / np.maximum(high - low, 1e-3)).T
        fall = np.interp(back, (0, 0.22, 0.45, 0.72, 1), (1.3, 1.0, 0.35, 0.45, 1.5)) * np.interp(up, (0, 0.5, 1), (0.7, 1.1, 0.6))
        flow[trunk] = np.stack([np.zeros(len(back)), -fall, np.ones(len(back))], 1)
    x, y, z = surface.place.T
    way = np.radians(sway) * (np.sin(x * 0.9 + y * 0.55 + seed) + np.sin(z * 0.62 - y * 0.8 + 2.1 * seed)) / 1.6
    flat = flow - np.einsum("ij,ij->i", flow, surface.normal)[:, None] * surface.normal
    long = np.linalg.norm(flat, axis=1, keepdims=True)
    flat = np.where(long > 0.15, flat / np.maximum(long, 1e-6), surface.flow)
    return (np.cos(way)[:, None] * flat + np.sin(way)[:, None] * np.cross(surface.normal, flat)).astype(np.float32)


def pelt(lay=None, sway=14.0):
    """A coat of locks that lie one over the other from the nose to the tail, as slates do from the ridge down: of two on one place the one from nearer the nose is on
    top, and where its point ends a shade falls on the next. So the shades say the way the hair goes. `lay`: a `Lay` for each part that is not as in `SMOOTH`."""
    lays = {**SMOOTH, **(lay or {})}

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        kept, surface.flow = surface.flow, combed(surface, sway)
        for part in sorted(set(surface.region[which])):
            here, one = which & (surface.region == part), lays.get(part, lays["trunk"])
            size = tufts.share(surface)
            long, wide = one.long * size, max(one.wide * size, 0.5)
            seeds = tufts.spread(surface, here, 0.9 * (long * wide) ** 0.5, f"{name} {part} pelt")

            def measure(along, across, more=0.0):
                # Inside a lock the one that comes from farthest is on top; outside all, the nearest.
                l, w = long + more, wide + 0.4 * more
                edge = w * np.clip(1.08 - np.clip(along / l, 0, 1) ** 1.6, 0.1, 1)
                inside = (along < l) & (along > -0.35 * l) & (across < edge)
                return np.where(inside, 1.35 - along / l, 9 + (across / w) ** 2 + (along / l) ** 2)
            texels, of, along, across, _ = tufts.belongs(surface, here, seeds, measure)
            _, over, beyond, _, _ = tufts.belongs(surface, here, seeds, lambda a, b: measure(a, b, 0.55))
            dice = [tufts.draw(seeds, f"{name} {part} {what}") for what in ("own", "show", "tip", "strand")]
            shows = dice[1] < one.show
            owner[texels], jitter[texels] = seeds[of], (dice[0][of] - 0.5) * 2 * one.own
            shade = (over != of) & shows[over] & (beyond > 0.45 * long)
            lit = (shows & (dice[2] < one.tip))[of] & (along > 0.45 * long)
            strand = (dice[3] < one.strand)[of] & (across < 0.3) & (along > -0.1 * long) & (along < 0.55 * long)
            mark[texels] = np.where(shade, -1, np.where(lit, 1, np.where(strand, -1, 0)))
        surface.flow = kept
        return tufts.whole(surface, owner, surface.ramp, CRUMB), mark, jitter
    return cover
