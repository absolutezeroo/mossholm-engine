"""Wool: round tufts that swell, each with a light top and a shadow under it where it rests on the next one down. No line
all round a tuft: that makes stones of them."""
import numpy as np

import tufts
from fur import fur

UP = np.array((0, 1.0, 0), np.float32)


def wool(round_=2.4):
    """`round_`: how wide a tuft is, in units of 16 a block. Faces, ears and legs have short hair."""
    short = fur(1.8, 0.4)

    def cover(surface, which, name):
        woolly = which & np.isin(surface.ramp, ("wool", "warm"))
        owner, mark, jitter = short(surface, which & ~woolly, name)
        seeds = tufts.spread(surface, woolly, 0.86 * round_, name)
        if not len(seeds):
            return owner, mark, jitter
        texels, of, *_, margin = tufts.belongs(surface, woolly, seeds, lambda along, across: (along ** 2 + across ** 2) / round_ ** 2)
        away = surface.place[texels] - surface.place[seeds][of]
        # Down the face; on the back, towards the tail.
        flat = np.abs(surface.normal[texels][:, 1]) > 0.8
        high = np.where(flat, -away[:, 2], away @ UP) / round_
        side = np.where(flat, away[:, 0], away[:, 0] + away[:, 2]) / round_
        one = tufts.draw(seeds, name + " tone")[of]
        owner[texels] = seeds[of]
        # Wool is so pale that no tone is left above it: the whole of a tuft is a tone down, and its top is the wool itself.
        jitter[texels] = (one - 0.5) * 0.3 - 0.75
        round_light = high - 0.25 * side ** 2
        mark[texels] = np.where(round_light > 0.02, 1, np.where((margin < 0.30) & (round_light < -0.30), -1, 0))
        return owner, mark, jitter
    return cover
