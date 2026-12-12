"""Soft painting helpers: continuous colour between two anchors, low-frequency value noise,
quantised to a few close steps so the result stays clean pixel art."""
import math, random

def hex2(c):
    c = c.lstrip('#'); return tuple(int(c[i:i + 2], 16) for i in (0, 2, 4))

def lerp(a, b, t):
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))

class Noise:
    """Value noise on a coarse grid (cell px), bilinear, seeded: soft 2-4 px mottling."""
    def __init__(self, seed, cell=3.0):
        self.r = random.Random(seed); self.cell = cell; self.g = {}
    def _v(self, i, j):
        if (i, j) not in self.g:
            self.g[(i, j)] = self.r.random() * 2 - 1
        return self.g[(i, j)]
    def __call__(self, x, y, sx=1.0, sy=1.0):
        x, y = x / (self.cell * sx), y / (self.cell * sy)
        i, j = math.floor(x), math.floor(y); fx, fy = x - i, y - y // 1 if False else y - j
        fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
        a = self._v(i, j) + (self._v(i + 1, j) - self._v(i, j)) * fx
        b = self._v(i, j + 1) + (self._v(i + 1, j + 1) - self._v(i, j + 1)) * fx
        return a + (b - a) * fy

def paint(dark, light, f, steps=10, warm=None, w=0.0):
    """Colour at f in [0, 1] between dark and light, quantised to `steps` close values;
    optional `warm` colour mixed in by w (subtle hue shift)."""
    f = max(0.0, min(1.0, f)); f = round(f * steps) / steps
    c = lerp(hex2(dark), hex2(light), f)
    if warm:
        c = lerp(c, hex2(warm), max(0.0, min(1.0, w)) * 0.35)
    return c + (255,)
