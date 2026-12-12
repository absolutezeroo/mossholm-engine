"""Soft, seamless grass_top (32 x 32, greyscale, biome tinted). Hytale-leaning: narrow value
range, close shades, low-frequency patches, small grass tufts (light blade over a soft shadow),
no per-pixel noise. Periodic noise so the tile wraps; reads the same under any rotation."""
import os, sys, math, random
from PIL import Image
N = 32
HERE = os.path.dirname(os.path.abspath(__file__))

class PNoise:
    def __init__(self, seed, cells):
        r = random.Random(seed); self.c = cells
        self.g = [[r.random() * 2 - 1 for _ in range(cells)] for _ in range(cells)]
    def __call__(self, x, y):
        x, y = x / N * self.c, y / N * self.c
        i, j = int(math.floor(x)), int(math.floor(y)); fx, fy = x - i, y - j
        fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
        g = lambda a, b: self.g[b % self.c][a % self.c]
        a = g(i, j) + (g(i + 1, j) - g(i, j)) * fx
        b = g(i, j + 1) + (g(i + 1, j + 1) - g(i, j + 1)) * fx
        return a + (b - a) * fy

def build(seed=11, lo=140, hi=212, steps=8, detail_seed=None, tufts=58):
    mid, fine = PNoise(seed + 1, 8), PNoise(seed + 3, 16)
    base = [[0.5 + mid(x, y) * 0.09 + fine(x, y) * 0.06 for x in range(N)] for y in range(N)]
    f = [row[:] for row in base]
    r = random.Random(seed + 2 if detail_seed is None else detail_seed)
    # crisp tufts drawn on top of the soft base: a 2-3 px light blade, its tip leaning,
    # a darker pixel at its foot (the shadow of the tuft), all wrapped
    for _ in range(tufts):
        x, y = r.randrange(N), r.randrange(N)
        ln = r.choice((2, 2, 3)); lean = r.choice((-1, 0, 1))
        for k in range(ln):
            xx = (x + (lean if k == ln - 1 else 0)) % N; yy = (y - k) % N
            f[yy][xx] = max(f[yy][xx], base[yy][xx] + 0.055 + 0.02 * k)
        f[(y + 1) % N][x] = min(f[(y + 1) % N][x], base[(y + 1) % N][x] - 0.05)
    g = f
    vals = sorted(v for row in base for v in row)
    a, b = vals[int(len(vals) * 0.02)], vals[int(len(vals) * 0.98)]
    im = Image.new('RGBA', (N, N))
    for y in range(N):
        for x in range(N):
            t = (g[y][x] - a) / (b - a)                 # base spread -> 0..1, tufts a bit above
            t = round(t * (steps - 1)) / (steps - 1)
            v = int(round(max(lo - 6, min(hi, lo + (hi - 10 - lo) * t))))
            im.putpixel((x, y), (v, v, v, 255))
    return im
