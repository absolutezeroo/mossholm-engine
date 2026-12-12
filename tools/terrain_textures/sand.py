"""Soft sand (32 x 32, full colour, seamless with itself), Hytale-leaning.

Sand: warm golden, very low contrast (Hytale's measured adjacent difference is 0 to 4), soft
diagonal wind ripples whose period divides the tile, so the tile wraps.
The ripples have a direction, so its appearance file does not rotate it."""
import math, random
from PIL import Image
from build_grass import PNoise, N


def lerp(a, b, t):
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))


def hx(c):
    c = c.lstrip('#'); return tuple(int(c[i:i + 2], 16) for i in (0, 2, 4))


def ramp3(dark, mid, light, v, steps=14):
    v = max(0.0, min(1.0, v)); v = round(v * (steps - 1)) / (steps - 1)
    return lerp(hx(dark), hx(mid), v / 0.5) if v < 0.5 else lerp(hx(mid), hx(light), (v - 0.5) / 0.5)


def sand(seed=71):
    a, b = PNoise(seed, 8), PNoise(seed + 1, 16)
    im = Image.new('RGBA', (N, N)); px = im.load()
    for y in range(N):
        for x in range(N):
            # ripples along a (1, 2) direction: 2 crests per tile, gently warped by the noise
            ph = (x + 2 * y) / N * 2 * 2 * math.pi + a(x, y) * 1.6
            ripple = 0.5 + 0.5 * math.sin(ph)
            v = 0.5 + (ripple - 0.5) * 0.18 + a(x, y) * 0.10 + b(x, y) * 0.05
            px[x, y] = ramp3('#b8904e', '#d4b068', '#e6ca86', v) + (255,)
    return im
