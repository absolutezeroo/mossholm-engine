"""Natural markings, said in the animal's own space, so that they go on from its side over its back.

Each answers for a place, or for a texel of a box: a painter asks, and the coat gives the border its locks."""
import math


def waver(x, y, z, broad=5.0):
    """-1 to 1, without a jump anywhere on the body: what moves a border off a straight line."""
    k = 2 * math.pi / broad
    return (math.sin(k * (0.9 * x + 0.5 * z) + 1.3) + math.sin(k * (0.7 * z - 0.6 * y) + 4.1) + math.sin(k * 1.7 * (0.5 * x - 0.6 * z) + 2.2)) / 3


def patch(place, blobs, edge=0.25):
    """Whether the place is in a patch made of `blobs`, each (x, y, z, half sizes along x, y, z): near ones melt together."""
    x, y, z = place
    pull = sum(math.exp(-1.2 * (((x - bx) / rx) ** 2 + ((y - by) / ry) ** 2 + ((z - bz) / rz) ** 2)) for bx, by, bz, rx, ry, rz in blobs)
    return pull > 0.30 * (1 + edge * waver(x, y, z, 7.0))


def _drawn(*at):
    """0 to 1, the same for the same whole numbers."""
    h = 0x9E3779B9
    for n in at:
        h = ((h ^ (int(n) & 0xFFFFFFFF)) * 0x01000193 + 0x7F4A7C15) & 0xFFFFFFFF
        h ^= h >> 15
    return ((h * 0x2C1B3C6D) & 0xFFFFFFFF) / 2**32


def spots(place, apart, wide, seed):
    """Whether the place is in one of the spots strewn through the body, one about every `apart`, `wide` across. They are balls:
    one that comes out at an edge shows on both sides of it."""
    cell = [math.floor(v / apart) for v in place]
    for i in (-1, 0, 1):
        for j in (-1, 0, 1):
            for k in (-1, 0, 1):
                at = (cell[0] + i, cell[1] + j, cell[2] + k)
                middle = [(c + 0.2 + 0.6 * _drawn(*at, seed + n)) * apart for n, c in enumerate(at)]
                if sum((a - b) ** 2 for a, b in zip(place, middle)) < (wide * (0.7 + 0.5 * _drawn(*at, seed + 3)) / 2) ** 2:
                    return True
    return False


def stripes(t, every, wide, reach=1.0, seed=0):
    """Whether the texel is in one of the dark bands that go down a flank: each broken, bent by the hair, thinner as it goes down."""
    at = t.z + 0.9 * math.sin(0.55 * t.y + seed) + 0.4 * (1 + waver(t.x, t.y, t.z, 3.5))
    band = math.floor(at / every)
    within = at / every - band
    down = (t.box.b[3] - t.y) / max(t.box.h, 1)
    return within * every < wide * (1.15 - 0.7 * down) and down < reach * (0.65 + 0.5 * _drawn(band, seed, 17))
