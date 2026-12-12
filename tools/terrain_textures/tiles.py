"""Variant tiles that meet without a seam under any variant mix and any 90-degree rotation.

Every variant shares one edge profile E on its 4 sides (read clockwise), and E is a palindrome:
then any edge of any rotated variant meets any other with the same values. Each variant blends
into E over BAND px; details stay inside the band."""
import os, sys, math, random
from PIL import Image
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from build_grass import PNoise, N
from build_soil import colour, hx

BAND = 6.0

def edge_profile(seed, amp):
    """Palindromic 1D profile of length N around 0.5."""
    r = random.Random(seed)
    raw = [0.0] * N
    for cells, a in ((4, amp * 0.6), (8, amp * 0.5), (16, amp * 0.35)):
        g = [r.random() * 2 - 1 for _ in range(cells)]
        for i in range(N):
            x = i / N * cells; k = int(x); t = x - k; t = t * t * (3 - 2 * t)
            raw[i] += (g[k % cells] + (g[(k + 1) % cells] - g[k % cells]) * t) * a
    return [0.5 + (raw[i] + raw[N - 1 - i]) / 2 for i in range(N)]

def edge_value(E, x, y):
    """Value of the shared edge nearest to pixel (x, y), its profile read clockwise."""
    d = {'top': y, 'right': N - 1 - x, 'bottom': N - 1 - y, 'left': x}
    side = min(d, key=d.get)
    i = {'top': x, 'right': y, 'bottom': N - 1 - x, 'left': N - 1 - y}[side]
    return E[i], d[side]

def blend_edges(f, E):
    """Fade towards the shared edge; near corners the two edges are weighted, so the fade has no
    crease along the diagonals."""
    for y in range(N):
        for x in range(N):
            sides = ((y, E[x]), (N - 1 - x, E[y]), (N - 1 - y, E[N - 1 - x]), (x, E[N - 1 - y]))
            ws = [(max(0.0, 1.0 - d / BAND) ** 1.4, e) for d, e in sides]
            tot = sum(w for w, _ in ws)
            if tot > 0:
                e = sum(w * e for w, e in ws) / tot
                w = min(1.0, max(w for w, _ in ws))
                f[y][x] = f[y][x] * (1 - w) + e * w
    return f

def quantise_grey(f, a, b, lo=140, hi=212, steps=8):
    im = Image.new('RGBA', (N, N))
    for y in range(N):
        for x in range(N):
            t = (f[y][x] - a) / (b - a); t = round(t * (steps - 1)) / (steps - 1)
            v = int(round(max(lo - 6, min(hi, lo + (hi - 10 - lo) * t)))); im.putpixel((x, y), (v, v, v, 255))
    return im

# ---- grass top -------------------------------------------------------------------------------
E_GRASS = edge_profile(101, 0.08)

def grass_field(seed, tufts):
    mid, fine = PNoise(seed + 1, 8), PNoise(seed + 3, 16)
    low = blend_edges([[0.5 + mid(x, y) * 0.09 for x in range(N)] for y in range(N)], E_GRASS)
    base = [[low[y][x] + fine(x, y) * 0.06 for x in range(N)] for y in range(N)]   # grain everywhere
    f = [row[:] for row in base]
    r = random.Random(seed + 2)
    for _ in range(tufts):
        x, y = r.randrange(1, N - 1), r.randrange(2, N - 1)
        ln = r.choice((2, 2, 3)); lean = r.choice((-1, 0, 1))
        for k in range(ln):
            xx = x + (lean if k == ln - 1 else 0); yy = y - k
            f[yy][xx] = max(f[yy][xx], base[yy][xx] + 0.055 + 0.02 * k)
        f[y + 1][x] = min(f[y + 1][x], base[y + 1][x] - 0.05)
    return base, f

_A, _B = None, None
def grass_tile(seed=11, tufts=58):
    global _A, _B
    if _A is None:   # one value mapping for every variant: the approved texture's spread
        b0, _ = grass_field(11, 58); vals = sorted(v for row in b0 for v in row)
        _A, _B = vals[int(len(vals) * 0.02)], vals[int(len(vals) * 0.98)]
    _, f = grass_field(seed, tufts)
    return quantise_grey(f, _A, _B)

# ---- dirt ------------------------------------------------------------------------------------
E_DIRT = edge_profile(202, 0.09)
STONE = [hx('#584c3c'), hx('#6f6250'), hx('#857763'), hx('#998b74')]

def dirt_tile(k):
    r = random.Random(500 + k); seed = 31 + 10 * k
    a, b, c = PNoise(seed, 8), PNoise(seed + 1, 16), PNoise(seed + 5, 32)
    low = blend_edges([[0.5 + a(x, y) * 0.10 for x in range(N)] for y in range(N)], E_DIRT)
    f = [[low[y][x] + b(x, y) * 0.12 + c(x, y) * 0.09 for x in range(N)] for y in range(N)]
    for _ in range(r.randint(7, 12)):    # tiny lighter grains
        x, y = r.randrange(1, N - 3), r.randrange(1, N - 3); w, h = r.choice(((2, 1), (2, 2), (1, 1)))
        for j in range(h):
            for i in range(w):
                f[y + j][x + i] += 0.26 - 0.06 * j
        f[y + h][x + w - 1] -= 0.14
    for _ in range(r.randint(4, 8)):     # small darker spots
        x, y = r.randrange(1, N - 2), r.randrange(1, N - 2); f[y][x] -= 0.18; f[y][x + 1] -= 0.08
    for _ in range({2: 1, 4: 2}.get(k, 0)):   # thin roots
        x, y = r.uniform(8, 24), r.uniform(8, 24); ang = r.uniform(0, math.pi)
        for _ in range(r.randint(5, 8)):
            ang += r.uniform(-0.4, 0.4); x = min(N - 5, max(4, x + math.cos(ang))); y = min(N - 5, max(4, y + math.sin(ang)))
            f[int(y)][int(x)] -= 0.2
    im = Image.new('RGBA', (N, N)); px = im.load()
    for y in range(N):
        for x in range(N):
            px[x, y] = colour(f[y][x]) + (255,)
    for i in range({0: 0, 1: 3, 2: 1, 3: 2, 4: 1}[k]):   # small stones, inside the band
        w, h = (3, 2) if (k == 3 and i == 0) else r.choice(((2, 2), (2, 1), (3, 2)))
        x, y = r.randrange(5, N - 5 - w), r.randrange(5, N - 6 - h)
        for j in range(h):
            for ii in range(w):
                if w > 2 and h > 1 and (ii, j) in ((0, 0), (w - 1, h - 1)):
                    continue
                lit = (1 - ii / max(1, w - 1)) * 0.6 + (1 - j / max(1, h - 1)) * 0.6
                px[x + ii, y + j] = STONE[min(3, 1 + int(round(lit * 1.4)))] + (255,)
        for ii in range(w):
            c0 = px[x + ii, y + h]; px[x + ii, y + h] = tuple(int(v * 0.84) for v in c0[:3]) + (255,)
    return im

def tint(im, t):
    im = im.copy(); p = im.load()
    for y in range(N):
        for x in range(N):
            v = p[x, y]; p[x, y] = (v[0] * t[0] // 255, v[1] * t[1] // 255, v[2] * t[2] // 255, 255)
    return im

def seam(ts, rot=True, grey=True):
    r = random.Random(1); G = 8; big = Image.new('L', (N * G, N * G))
    for ty in range(G):
        for tx in range(G):
            t = ts[r.randrange(len(ts))]
            big.paste((t.rotate(90 * r.randrange(4)) if rot else t).convert('L'), (tx * N, ty * N))
    p = big.load(); W = N * G
    bd = [abs(p[x, y] - p[x + 1, y]) for y in range(W) for x in range(N - 1, W - 1, N)]
    ins = [abs(p[x, y] - p[x + 1, y]) for y in range(W) for x in range(W - 1) if x % N != N - 1]
    return round(sum(bd) / len(bd), 1), round(sum(ins) / len(ins), 1)
