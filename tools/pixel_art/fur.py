"""Fur: pointed locks that lie the way the hair goes, each over the root of the one behind. A lock is of one tone, so the
light of the body and the border of two colours go by locks, never by columns of texels."""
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
