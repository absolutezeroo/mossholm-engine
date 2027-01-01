"""Scales and shells: fine rows on a fish, large plates on what is armoured, a bare hide on the rest."""
import numpy as np

import tufts


def fish(surface, which, name):
    """Short strokes in staggered rows, on the flank alone: the back is plain and the belly smooth."""
    owner, mark = np.full(len(which), -1), np.zeros(len(which), int)
    for i in np.flatnonzero(which):
        if abs(surface.normal[i][0]) < 0.7:
            continue
        along, down = int(np.floor(surface.place[i][2] * 2)), int(np.floor(surface.place[i][1] * 2))
        if (along + 2 * (down // 2 % 2)) % 4 in (0, 1) and down % 2 == 0 and surface.light[i] > -0.45:
            mark[i] = -1
    return owner, mark, np.zeros(len(which), np.float32)


def plates(size=3.4):
    """Plates that overlap backwards, as a pangolin's: a dark edge where each ends, a light in its middle."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        seeds = tufts.spread(surface, which, 0.9 * size, name)
        texels, of, along, across, margin = tufts.belongs(
            surface, which, seeds, lambda along, across: (across / size) ** 2 + (np.where(along > 0, along, 1.4 * along) / size) ** 2)
        one = tufts.draw(seeds, name + " tone")[of]
        owner[texels], jitter[texels] = seeds[of], (one - 0.5) * 0.5
        mark[texels] = np.where((margin < 0.2) & (along > 0), -2, np.where((along < 0.1 * size) & (across < 0.45 * size) & (margin > 0.3), 1, 0))
        return owner, mark, jitter
    return cover


def hide(broad=3.4, folds=0.25):
    """Skin, bare or nearly: wide soft patches and, here and there, a fold."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        seeds = tufts.spread(surface, which, 0.8 * broad, name)
        texels, of, along, _, margin = tufts.belongs(surface, which, seeds, lambda along, across: (along ** 2 + across ** 2) / broad ** 2)
        one = tufts.draw(seeds, name + " tone")[of]
        # Its colours keep the borders their painter draws: nothing grows over them.
        jitter[texels] = (one - 0.5) * 0.8
        mark[texels] = np.where((margin < 0.16) & (one < folds) & (along > 0), -1, 0)
        return owner, mark, jitter
    return cover
