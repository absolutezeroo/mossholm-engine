"""Feathers: on the body small ones that overlap as tiles do, smaller on the head; on the wing and the tail long ones side
by side, a pale shaft to some and a dark edge where the next begins."""
import numpy as np

import tufts

SIZES = {"head": 1.25, "neck": 1.5, "leg": 1.2}


def feathers(size=1.9, strong=1.0):
    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        for part in sorted(set(surface.region[which])):
            here = which & (surface.region == part)
            if part in ("wing", "tail"):
                quills(surface, here, mark, jitter, name)
                continue
            r = SIZES.get(part, size) * tufts.share(surface)
            seeds = tufts.spread(surface, here, 0.92 * r, f"{name} {part}")
            # Round at its end, its root under the one before.
            measure = lambda along, across, r=r: (across / r) ** 2 + (np.where(along > 0, along, 1.5 * along) / (1.15 * r)) ** 2
            texels, of, along, across, margin = tufts.belongs(surface, here, seeds, measure)
            one = tufts.draw(seeds, f"{name} {part} tone")[of]
            owner[texels] = seeds[of]
            jitter[texels] = (one - 0.5) * 0.8
            rim = (margin < 0.30) & (along > 0.15 * r) & (one < 0.72 * strong)
            light = (np.abs(along) < 0.45 * r) & (across < 0.4 * r) & (one > 0.62)
            mark[texels] = np.where(rim, -1, np.where(light, 1, 0))
        return owner, mark, jitter
    return cover


def quills(surface, here, mark, jitter, name):
    """The long ones: three texels wide, along the way they lie."""
    for i in np.flatnonzero(here):
        n, f = surface.normal[i], surface.flow[i]
        across = float(np.dot(np.cross(n, f), surface.place[i])) * 2
        line = int(np.floor(across)) % 3
        which = int(np.floor(across / 3))
        mark[i] = -1 if line == 0 else 1 if line == 1 and which % 2 else 0
