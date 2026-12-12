"""Soft dirt (32 x 32, full colour, seamless) and grass side (dirt + hanging grass fringe, seamless
left-right). Hytale-leaning: warm brown, low contrast, soft mottling, a few discreet pebbles."""
import os, sys, math, random
from PIL import Image
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from build_grass import PNoise, N, build as build_grass_top

def lerp(a, b, t): return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))
def hx(c): c = c.lstrip('#'); return tuple(int(c[i:i + 2], 16) for i in (0, 2, 4))
DARK, MID, LIGHT = hx('#5c4224'), hx('#7f5d33'), hx('#9e7744')   # cool-ish dark -> warm light

def dirt_field(seed=31, detail_seed=None, pebbles=11, spots=7):
    a, b = PNoise(seed, 8), PNoise(seed + 1, 16)
    c = PNoise(seed + 5, 32)
    f = [[0.5 + a(x, y) * 0.10 + b(x, y) * 0.12 + c(x, y) * 0.09 for x in range(N)] for y in range(N)]
    r = random.Random(seed + 2 if detail_seed is None else detail_seed)
    for _ in range(pebbles):   # pebbles: 2x1 or 2x2 lighter, a darker pixel below-right
        x, y = r.randrange(N), r.randrange(N); w, h = r.choice(((2, 1), (2, 2), (1, 1)))
        for j in range(h):
            for i in range(w):
                f[(y + j) % N][(x + i) % N] += 0.26 - 0.06 * j
        f[(y + h) % N][(x + w - 1) % N] -= 0.14
    for _ in range(spots):   # small darker spots (roots, holes)
        x, y = r.randrange(N), r.randrange(N)
        f[y][x] -= 0.18; f[y][(x + 1) % N] -= 0.08
    return f

def colour(v, steps=15):
    v = max(0.0, min(1.0, v)); v = round(v * (steps - 1)) / (steps - 1)
    return lerp(DARK, MID, v / 0.5) if v < 0.5 else lerp(MID, LIGHT, (v - 0.5) / 0.5)

def dirt(seed=31):
    f = dirt_field(seed); im = Image.new('RGBA', (N, N))
    for y in range(N):
        for x in range(N):
            im.putpixel((x, y), colour(f[y][x]) + (255,))
    return im, f

def fringe(seed=41):
    """Per pixel: None (dirt) or a grey value (grass), plus a shadow mask under the fringe."""
    top = build_grass_top()                # the approved top, to match its values at the edge
    tp = top.load()
    edge = PNoise(seed, 8)
    r = random.Random(seed)
    depth = [5.5 + edge(x, 0) * 1.6 for x in range(N)]
    for _ in range(8):                     # pointed blades hanging down, wrapped left-right
        cx, ln, w = r.uniform(0, N), r.uniform(5, 10.5), r.uniform(2.6, 4.0)
        for x in range(N):
            dx = min(abs(x + 0.5 - cx), N - abs(x + 0.5 - cx))
            if dx < w:
                depth[x] = max(depth[x], 4.5 + ln * (1 - dx / w) ** 1.15)
    grass, shadow = {}, {}
    for x in range(N):
        d = depth[x]
        for y in range(int(math.ceil(d)) + 2):
            if y < d - 0.15:
                t = y / max(d, 1)
                g = tp[x, (y * 3) % N][0]      # reuse the top's grain, compressed downwards
                v = g - 22 * t - (8 if y >= d - 1.2 else 0)    # darker towards the tips
                grass[(x, y)] = int(max(110, min(212, v)))
            elif y < d + 1.6:
                shadow[(x, y)] = 0.12 if y < d + 0.8 else 0.06
    return grass, shadow
