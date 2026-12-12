"""Shape and painting helpers for tools/plants/flora.py (crossed panels, leaf rings, tilted
quads, blades, leaf, frond and flower-head sprites) and the first plant studies. Plant library, Hytale-leaning (soft painting, multi-plane models). Each plant gives an atlas
(upright panels of 32 x 32, then extra sprites) and a list of quads (block units, origin at the
bottom centre of the cell; uv rectangles in atlas pixels). Grasses and ferns are grey (biome
tinted); flowers are painted in colour."""
import os, sys, math, random, json
from PIL import Image
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from soft import Noise, paint, hex2, lerp

TINT = (0x8c, 0xb9, 0x50)

class Atlas:
    def __init__(self, w, h):
        self.im = Image.new('RGBA', (w, h), (0, 0, 0, 0)); self.px = self.im.load(); self.w, self.h = w, h
    def put(self, x, y, c, box=None):
        x, y = int(round(x)), int(round(y))
        x0, y0, x1, y1 = box or (0, 0, self.w, self.h)
        if x0 <= x < x1 and y0 <= y < y1:
            self.px[x, y] = c

# ---- shapes ------------------------------------------------------------------------------------
GREY = ('#5e5e5e', '#e4e4e4')

def blade(a, box, x0, base, h, bend, w0, nz, lo=0.18, hi=0.95, dark=GREY[0], light=GREY[1]):
    """A pointed blade: w0 px wide at the foot, 1 px near the tip, bent by `bend` px at the
    tip; darker at the foot, lighter to the tip, the left edge a little lighter."""
    for k in range(h + 1):
        t = k / max(1, h)
        cx = x0 + bend * t ** 1.7
        w = max(0.6, w0 * (1 - t) ** 0.8)
        for i in range(int(math.floor(cx - w / 2)), int(math.ceil(cx + w / 2))):
            side = (i + 0.5 - cx) / max(w / 2, 0.5)
            f = lo + (hi - lo) * t ** 0.9 - side * 0.07 + nz(i, base - k) * 0.05
            a.put(i, base - k, paint(dark, light, f, 11), box)

def leaf_sprite(a, x0, y0, w, h, ramp, nz, serrate=True, round_=False, rib=0.06):
    """Broad leaf, base at the bottom: soft gradient base -> tip, lit left half."""
    for y in range(h):
        t = (h - 1 - y) / (h - 1)
        if round_:
            half = (w / 2 - 0.7) * math.sin(math.pi * min(1, t * 0.95 + 0.05)) ** 0.6
        else:
            half = (w / 2 - 0.9) * math.sin(math.pi * min(1, t ** 0.75)) ** 0.9
        if t > 0.97: half = 0.6
        serr = 0.7 if (serrate and y % 3 == 0 and 0.15 < t < 0.92) else 0.0
        for x in range(w):
            dx = x - (w - 1) / 2
            if abs(dx) > half + serr - 0.2: continue
            side = dx / max(half, 0.5)
            f = 0.22 + t * 0.42 - side * 0.12 + nz(x * 1.0, y * 0.45) * 0.16
            if abs(dx) < 0.8: f -= rib
            a.put(x0 + x, y0 + y, paint(ramp[0], ramp[1], f, 12, ramp[2] if len(ramp) > 2 else None, t))

def frond_sprite(a, x0, y0, w, h, nz, seed=0):
    """Fern frond (grey): a slightly curved rachis; leaflets alternate left and right, rise at
    about 35 degrees, taper to a point, longest a third of the way up, lighter at their tips."""
    r = random.Random(seed)
    cx = (w - 1) / 2
    rach = []
    for y in range(h):
        t = (h - 1 - y) / (h - 1)
        x = cx + 1.2 * math.sin(t * 2.4) * (1 if seed % 2 else -1)
        rach.append((x, y, t))
    side = 1
    y = h - 3
    while y > 1:
        x, _, t = rach[y]
        ln = (w / 2 - 0.5) * math.sin(math.pi * (0.1 + 0.9 * t)) ** 0.8 * (1 - 0.45 * t) + r.uniform(-0.4, 0.4)
        ang = math.radians(32 + 10 * t)
        dx, dy = side * math.cos(ang), -math.sin(ang)
        steps = int(ln * 2)
        for k in range(steps + 1):
            u = k / max(1, steps)
            lx, ly = x + dx * k * 0.5, y + dy * k * 0.5
            f = 0.32 + 0.4 * t + 0.2 * u + (0.05 if side < 0 else -0.03) + nz(lx, ly) * 0.05
            a.put(x0 + lx, y0 + ly, paint(*GREY, f, 11))
            if u < 0.55:   # leaflets are 2 px thick near the rachis
                a.put(x0 + lx, y0 + ly + 1, paint(*GREY, f - 0.1, 11))
        side = -side
        y -= 2 if t < 0.7 else 1
    for (x, y, t) in rach:
        a.put(x0 + x, y0 + y, paint(*GREY, 0.16 + 0.45 * t, 11))

# ---- meshes --------------------------------------------------------------------------------------
def panels(n_panels=3, height=1.0, width=1.0, start=15):
    qs = []
    for i in range(n_panels):
        a = math.radians(i * 180 / n_panels + start); dx, dz = math.cos(a) * width / 2, math.sin(a) * width / 2
        qs.append({'p': [[-dx, 0, -dz], [dx, 0, dz], [dx, height, dz], [-dx, height, -dz]], 'uv': [i * 32, 0, i * 32 + 32, 32]})
    return qs

def ring(uv, n, length, width, elev, start=10, lift=0.01, out=0.03):
    qs = []
    for i in range(n):
        a = math.radians(i * 360 / n + start); ox, oz = math.cos(a), math.sin(a)
        sx, sz = -oz * width / 2, ox * width / 2; e = math.radians(elev)
        tip = (ox * (out + length * math.cos(e)), lift + length * math.sin(e), oz * (out + length * math.cos(e)))
        b = (ox * out, lift, oz * out)
        qs.append({'p': [[b[0] - sx, b[1], b[2] - sz], [b[0] + sx, b[1], b[2] + sz], [tip[0] + sx, tip[1], tip[2] + sz], [tip[0] - sx, tip[1], tip[2] - sz]], 'uv': uv})
    return qs

# ---- plants ----------------------------------------------------------------------------------------
def short_grass():
    a = Atlas(96, 32); nz = Noise(3, 2.5)
    for p in range(3):
        r = random.Random(100 + p); box = (p * 32, 0, p * 32 + 32, 32)
        blades = [(r.uniform(3, 29), r.randint(7, 16), r.uniform(-6, 6), r.uniform(1.5, 2.4)) for _ in range(21)]
        for i, (x, h, bend, w) in enumerate(sorted(blades, key=lambda b: -b[1])):
            back = i < 6
            blade(a, box, p * 32 + x, 31, h, bend, w, nz, lo=0.1 if back else 0.2, hi=0.8 if back else 0.95)
    return a, panels(3, 1.0), True

def tall_grass():
    a = Atlas(96, 32); nz = Noise(4, 2.5)
    for p in range(3):
        r = random.Random(200 + p); box = (p * 32, 0, p * 32 + 32, 32)
        blades = [(r.uniform(4, 28), r.randint(15, 30), r.uniform(-8, 8), r.uniform(2.0, 3.0)) for _ in range(14)]
        for i, (x, h, bend, w) in enumerate(sorted(blades, key=lambda b: -b[1])):
            if r.random() < 0.15: bend *= 1.3   # a folded blade now and then
            back = i < 5
            blade(a, box, p * 32 + x, 31, h, bend, w, nz, lo=0.08 if back else 0.18, hi=0.8 if back else 0.95)
    return a, panels(3, 1.0), True

def fern():
    a = Atlas(32, 32); nz = Noise(5, 2.5)
    frond_sprite(a, 0, 0, 16, 32, nz, seed=1)
    frond_sprite(a, 16, 0, 16, 32, Noise(6, 2.5), seed=2)
    qs = ring([0, 0, 16, 32], 5, 0.85, 0.42, 72, start=8) + ring([16, 0, 32, 32], 5, 0.72, 0.4, 50, start=44)
    return a, qs, True

ROSE_LEAF = ('#173a22', '#5c9a3e', '#7fae45')
ROSE = ['#4a0a16', '#7c1426', '#a81f33', '#cf3542', '#ec6a68', '#f7a09a']
STEM = ('#1e3f22', '#4f7a34')

# A rose head, 9 x 9, seen slightly from above: the inner petals wound into a dark spiral on
# top, cupped outer petals below, lit from the upper left. Digits index ROSE, `g` a sepal.
ROSE_HEAD = [
    "...454...",
    "..45343..",
    ".4532124.",
    "4531012435"[:9],
    "453210234",
    ".4432343.",
    ".3443332.",
    "..23322..",
    "...g.g...",
]

def rose_head(a, box, cx, cy, r, rng, nz):
    rows = ROSE_HEAD if rng.random() < 0.5 else [row[::-1] for row in ROSE_HEAD]
    x0, y0 = int(round(cx)) - 4, int(round(cy)) - 4
    for j, row in enumerate(rows):
        for i, ch in enumerate(row):
            if ch == '.': continue
            if ch == 'g':
                a.put(x0 + i, y0 + j, hex2('#2d5a2c') + (255,), box); continue
            k = int(ch) + (1 if nz(x0 + i, y0 + j) > 0.55 else 0)
            a.put(x0 + i, y0 + j, hex2(ROSE[max(0, min(len(ROSE) - 1, k))]) + (255,), box)

def rose():
    a = Atlas(96 + 16, 32); nz = Noise(7, 2.5)
    for p in range(3):
        r = random.Random(300 + p); box = (p * 32, 0, p * 32 + 32, 32)
        heads = []
        for i in range([2, 1, 2][p]):
            x0 = p * 32 + 16 + (i - 0.5) * 9 * (1 if p != 1 else 0) + r.uniform(-1, 1)
            h = r.randint(16, 24); bend = r.uniform(-3, 3)
            for k in range(h + 1):
                t = k / h; x = x0 + bend * t * t
                a.put(x, 31 - k, paint(*STEM, 0.2 + 0.6 * t + nz(x, k) * 0.06, 9), box)
                if k in (h // 3, (2 * h) // 3):     # small oval leaves on the stem
                    side = 1 if (k // 3) % 2 else -1
                    for j in range(1, 6):
                        for dy in (-1, 0, 1) if 1 < j < 5 else (0,):
                            f = 0.35 + 0.1 * j / 5 - dy * 0.15 + nz(x + side * j, k) * 0.1
                            a.put(x + side * j, 31 - k - j // 2 + dy, paint(ROSE_LEAF[0], ROSE_LEAF[1], f, 10), box)
            heads.append((x0 + bend, 31 - h))
        for (hx, hy) in heads:
            rose_head(a, box, hx, hy - 2, r.uniform(4.2, 5.0), r, nz)
    leaf_sprite(a, 96, 0, 16, 32, ROSE_LEAF, Noise(8, 2.6), serrate=True, round_=True)
    qs = panels(3, 1.0) + ring([96, 0, 112, 32], 5, 0.42, 0.26, 30, start=20)
    return a, qs, False

PLANTS = {'short_grass': short_grass, 'tall_grass': tall_grass, 'fern': fern, 'rose': rose}

def tinted(im):
    im = im.copy(); p = im.load()
    for y in range(im.height):
        for x in range(im.width):
            r, g, b, al = p[x, y]
            if al: p[x, y] = (r * TINT[0] // 255, g * TINT[1] // 255, b * TINT[2] // 255, al)
    return im

# ---- 3D flower heads -------------------------------------------------------------------------------
PETAL = ('#87847d', '#f5f3ec', '#f8edd5')
DISC = ('#84420f', '#ffdc6e')
DAISY_LEAF = ('#1d4a27', '#6aa646', '#8db648')
DAISY_STEM = ('#24502c', '#4f8c3b')

def panel_point(i, x_local, y_pix, n_panels=3, start=15):
    """3D point (block units) of pixel (x_local, y_pix) of upright panel i (see `panels`)."""
    a = math.radians(i * 180 / n_panels + start); dx, dz = math.cos(a) / 2, math.sin(a) / 2
    u = x_local / 32
    return [-dx + 2 * dx * u, (32 - y_pix) / 32, -dz + 2 * dz * u]

def tilted_quad(c, size, tilt, yaw, uv):
    """A square of `size` centred on c, its normal tilted `tilt` degrees from up towards yaw."""
    ox, oz = math.cos(yaw), math.sin(yaw); t = math.radians(tilt)
    n = (math.sin(t) * ox, math.cos(t), math.sin(t) * oz)
    u = (-oz, 0.0, ox)                                   # horizontal, across
    v = (n[1] * u[2] - n[2] * u[1], n[2] * u[0] - n[0] * u[2], n[0] * u[1] - n[1] * u[0])
    h = size / 2
    corner = lambda su, sv: [c[k] + su * h * u[k] + sv * h * v[k] for k in range(3)]
    return {'p': [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)], 'uv': uv}

def daisy_disc_sprite(a, x0, y0, n=13, petals=8, seed=0):
    """Top view of a daisy head: broad rounded petals around a domed yellow disc."""
    nz = Noise(20 + seed, 2.0); c = (n - 1) / 2; rot = random.Random(seed).uniform(0, 6.28)
    for y in range(n):
        for x in range(n):
            dx, dy = x - c, y - c; r = math.hypot(dx, dy)
            rad = n / 2 - 0.3
            if r < 1.9:
                f = 0.62 - dx * 0.1 - dy * 0.12 - 0.12 * (r / 1.9) + nz(x, y) * 0.05
                a.put(x0 + x, y0 + y, paint(*DISC, f, 10)); continue
            th = (math.atan2(dy, dx) - rot) % (2 * math.pi); k = th / (2 * math.pi) * petals
            idx, off = int(round(k)) % petals, abs(k - round(k))
            if r > rad - (off / 0.5) ** 2 * rad * 0.4: continue
            ang = rot + idx * 2 * math.pi / petals; lit = -math.cos(ang + 2.3)
            f = 0.66 + lit * 0.18 + (0.07 if idx % 2 else -0.05) + nz(x, y) * 0.08
            f -= 0.12 if off > 0.4 else 0.0
            f -= 0.25 * max(0.0, 1 - (r - 1.9) / 2.2)       # soft shadow around the disc
            a.put(x0 + x, y0 + y, paint(PETAL[0], PETAL[1], f, 12, PETAL[2], lit))

def box_faces(a, x0, y0, w, h, d, side_fn, top_fn):
    """Paints a box's side texture (w x h, used on all four sides) and top (w x d) side by side
    at (x0, y0); returns the uv rectangles."""
    for y in range(h):
        for x in range(w):
            a.put(x0 + x, y0 + y, side_fn(x, y))
    for y in range(d):
        for x in range(w):
            a.put(x0 + w + x, y0 + y, top_fn(x, y))
    side = [x0, y0, x0 + w, y0 + h]; top = [x0 + w, y0, x0 + w + w, y0 + d]
    return side, top

def stems(a, p, r, n_heads, nz, leaf_ramp, stem_ramp, h_range=(14, 22), spread=7, leaves=True):
    """Stems on panel p; returns their tops as (x_local, y_pix)."""
    box = (p * 32, 0, p * 32 + 32, 32); tops = []
    for i in range(n_heads):
        x0 = 16 + (i - (n_heads - 1) / 2) * spread + r.uniform(-1, 1)
        h = r.randint(*h_range); bend = r.uniform(-2.5, 2.5)
        for k in range(h + 1):
            t = k / h; x = x0 + bend * t * t
            a.put(p * 32 + x, 31 - k, paint(*stem_ramp, 0.2 + 0.6 * t + nz(x, k) * 0.06, 9), box)
            if leaves and k == h // 3:
                side = 1 if i % 2 else -1
                for j in range(1, 6):
                    for dy in (-1, 0, 1) if 1 < j < 5 else (0,):
                        f = 0.35 + 0.1 * j / 5 - dy * 0.15 + nz(x + side * j, k) * 0.1
                        a.put(p * 32 + x + side * j, 31 - k - j // 2 + dy, paint(leaf_ramp[0], leaf_ramp[1], f, 10), box)
        tops.append((x0 + bend, 31 - h))
    return tops

def daisy3d():
    W = 96 + 16 + 13 * 2 + 4
    a = Atlas(W, 32); nz = Noise(9, 2.5)
    heads = []
    for p in range(3):
        r = random.Random(77 + p)
        for (x, y) in stems(a, p, r, [2, 1, 2][p], nz, DAISY_LEAF, DAISY_STEM, (13, 21), leaves=False):
            heads.append((p, x, y, r))
    leaf_sprite(a, 96, 0, 16, 32, DAISY_LEAF, Noise(10, 2.6), serrate=True)
    daisy_disc_sprite(a, 112, 0, seed=1); daisy_disc_sprite(a, 125, 0, seed=2)
    for y in range(2):     # the disc's raised heart: a 2x2 top, 1 px sides
        for x in range(2):
            a.put(138 + x, y, paint(*DISC, 0.75 - 0.2 * x - 0.2 * y, 10))
    for x in range(2):
        a.put(140 + x, 0, paint(*DISC, 0.3, 10))
    qs = panels(3, 1.0) + ring([96, 0, 112, 32], 5, 0.52, 0.26, 35, start=10)
    boxes = []
    for k, (p, x, y, r) in enumerate(heads):
        c = panel_point(p, x, y)
        yaw = math.atan2(c[2], c[0]) if abs(c[0]) + abs(c[2]) > 0.02 else r.uniform(0, 6.28)
        uv = [112, 0, 125, 13] if k % 2 == 0 else [125, 0, 138, 13]
        qs.append(tilted_quad([c[0], c[1] + 0.01, c[2]], 13 / 32, r.uniform(20, 40), yaw, uv))
        boxes.append({'from': [c[0] - 1 / 32, c[1] + 0.01, c[2] - 1 / 32], 'to': [c[0] + 1 / 32, c[1] + 0.01 + 1 / 32, c[2] + 1 / 32],
                      'side': [140, 0, 142, 1], 'top': [138, 0, 140, 2]})
    return a, qs, False, boxes

def rose_side(x, y):
    """Cup of petals seen from the side (6 x 4): lighter rim, darker base, a petal edge."""
    f = 3.6 - y * 0.75 + (0.5 if x in (1, 4) and y == 0 else 0) - (0.6 if x in (0, 5) else 0) - (0.4 if (x + y) % 3 == 0 and y > 0 else 0)
    return hex2(ROSE[max(0, min(5, int(round(f))))]) + (255,)

def rose_top(x, y):
    """Cup seen from above (6 x 6): rim of petals around the bud."""
    edge = x in (0, 5) or y in (0, 5)
    f = 3.8 - (y * 0.15) - (x * 0.1) if edge else 1.2
    return hex2(ROSE[max(0, min(5, int(round(f))))]) + (255,)

def bud_side(x, y):
    return hex2(ROSE[[3, 2][y] + (1 if x == 0 else 0)]) + (255,)

def bud_top(x, y):
    spiral = {(1, 1): 0, (2, 1): 1, (2, 2): 0, (1, 2): 2}
    return hex2(ROSE[spiral.get((x, y), 4 if (x + y) < 3 else 3)]) + (255,)

def rose3d():
    a = Atlas(96 + 16 + 12 + 8, 32); nz = Noise(7, 2.5)
    heads = []
    for p in range(3):
        r = random.Random(300 + p)
        for (x, y) in stems(a, p, r, [2, 1, 2][p], nz, ROSE_LEAF, STEM, (16, 23), spread=9):
            heads.append((p, x, y, r))
    leaf_sprite(a, 96, 0, 16, 32, ROSE_LEAF, Noise(8, 2.6), serrate=True, round_=True)
    cup_side, cup_top = box_faces(a, 112, 0, 6, 4, 6, rose_side, rose_top)
    bud_s, bud_t = box_faces(a, 124, 0, 4, 2, 4, bud_side, bud_top)
    qs = panels(3, 1.0) + ring([96, 0, 112, 32], 5, 0.42, 0.26, 30, start=20)
    boxes = []
    for (p, x, y, r) in heads:
        c = panel_point(p, x, y); s = 3 / 32; b = 2 / 32
        boxes.append({'from': [c[0] - s, c[1], c[2] - s], 'to': [c[0] + s, c[1] + 4 / 32, c[2] + s], 'side': cup_side, 'top': cup_top})
        boxes.append({'from': [c[0] - b, c[1] + 4 / 32, c[2] - b], 'to': [c[0] + b, c[1] + 6 / 32, c[2] + b], 'side': bud_s, 'top': bud_t})
    return a, qs, False, boxes

PLANTS.update({'daisy3d': daisy3d, 'rose3d': rose3d})
# ---- 3D heads, v2 ------------------------------------------------------------------------------------
def ring_at(c, uv, n, length, width, elev, start=0.0, out=0.0):
    """`ring` centred on point c (block units)."""
    qs = ring(uv, n, length, width, elev, start=start, lift=0.0, out=out)
    for q in qs:
        q['p'] = [[p[0] + c[0], p[1] + c[1], p[2] + c[2]] for p in q['p']]
    return qs

def rose_petal_sprite(a, x0, y0, w=6, h=6, nz=None):
    """One rose petal seen from outside: rounded rim, dark at its base, lit rim."""
    for y in range(h):
        t = (h - 1 - y) / (h - 1)                      # 0 at the base, 1 at the rim
        half = (w / 2) * (0.55 + 0.45 * math.sin(math.pi * min(1, 0.3 + 0.7 * t)))
        if y == 0: half -= 0.8                          # rounded top corners
        for x in range(w):
            dx = x - (w - 1) / 2
            if abs(dx) > half - 0.1: continue
            f = 1.4 + 2.6 * t - abs(dx) * 0.25 - dx * 0.15 + (nz(x, y) * 0.3 if nz else 0)
            a.put(x0 + x, y0 + y, hex2(ROSE[max(0, min(5, int(round(f))))]) + (255,))

def rose3d_v2():
    a = Atlas(96 + 16 + 6 + 6, 32); nz = Noise(7, 2.5)
    heads = []
    for p in range(3):
        r = random.Random(300 + p)
        for (x, y) in stems(a, p, r, [2, 1, 2][p], nz, ROSE_LEAF, STEM, (16, 23), spread=9):
            heads.append((p, x, y, r))
    leaf_sprite(a, 96, 0, 16, 32, ROSE_LEAF, Noise(8, 2.6), serrate=True, round_=True)
    rose_petal_sprite(a, 112, 0, nz=Noise(11, 1.5))
    bud_s, bud_t = box_faces(a, 118, 6, 3, 3, 3, lambda x, y: hex2(ROSE[[2, 2, 1][y] + (1 if x == 0 else 0)]) + (255,),
                             lambda x, y: hex2(ROSE[{(1, 1): 0, (0, 0): 3, (2, 0): 2}.get((x, y), 2)]) + (255,))
    qs = panels(3, 1.0) + ring([96, 0, 112, 32], 5, 0.42, 0.26, 30, start=20)
    boxes = []
    for k, (p, x, y, r) in enumerate(heads):
        c = panel_point(p, x, y)
        qs += ring_at([c[0], c[1] - 0.01, c[2]], [112, 0, 118, 6], 5, 6 / 32, 6 / 32, 62, start=r.uniform(0, 72), out=1 / 32)
        b = 1.5 / 32
        boxes.append({'from': [c[0] - b, c[1], c[2] - b], 'to': [c[0] + b, c[1] + 3 / 32, c[2] + b], 'side': bud_s, 'top': bud_t})
    return a, qs, False, boxes

def daisy3d_v2():
    a = Atlas(96 + 16 + 10 * 2 + 4, 32); nz = Noise(9, 2.5)
    heads = []
    for p in range(3):
        r = random.Random(77 + p)
        for (x, y) in stems(a, p, r, [2, 1, 2][p], nz, DAISY_LEAF, DAISY_STEM, (13, 21), leaves=False):
            heads.append((p, x, y, r))
    leaf_sprite(a, 96, 0, 16, 32, DAISY_LEAF, Noise(10, 2.6), serrate=True)
    daisy_disc_sprite(a, 112, 0, n=10, petals=7, seed=1); daisy_disc_sprite(a, 122, 0, n=10, petals=7, seed=2)
    for y in range(2):
        for x in range(2):
            a.put(132 + x, y, paint(*DISC, 0.75 - 0.2 * x - 0.2 * y, 10))
    for x in range(2):
        a.put(134 + x, 0, paint(*DISC, 0.3, 10))
    qs = panels(3, 1.0) + ring([96, 0, 112, 32], 5, 0.52, 0.26, 35, start=10)
    boxes = []
    for k, (p, x, y, r) in enumerate(heads):
        c = panel_point(p, x, y)
        yaw = math.atan2(c[2], c[0]) if abs(c[0]) + abs(c[2]) > 0.02 else r.uniform(0, 6.28)
        uv = [112, 0, 122, 10] if k % 2 == 0 else [122, 0, 132, 10]
        qs.append(tilted_quad([c[0], c[1] + 0.01, c[2]], 10 / 32, r.uniform(20, 40), yaw, uv))
        boxes.append({'from': [c[0] - 1 / 32, c[1] + 0.01, c[2] - 1 / 32], 'to': [c[0] + 1 / 32, c[1] + 0.01 + 1 / 32, c[2] + 1 / 32],
                      'side': [134, 0, 136, 1], 'top': [132, 0, 134, 2]})
    return a, qs, False, boxes

PLANTS.update({'daisy3d': daisy3d_v2, 'rose3d': rose3d_v2})
