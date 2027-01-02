"""Generates the plant models: real species, 3D flower heads,
grey foliage tinted by the biome (`grass` / `foliage` channels), painted petals, at most 32
triangles (48 for showy plants), every quad trimmed to its sprite, 32 px per block."""
import os, sys, math, random, json
from PIL import Image
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
from soft import Noise, paint, hex2
import plantlib as P
import heads as figures
from plantlib import (Atlas, blade, leaf_sprite, frond_sprite, strap_leaf, ribbed_leaf, lobed_leaf, great_leaf, round_leaf, petal_sprite, panels, ring, ring_at, tilted_quad,
                      panel_point, GREY)

REPO = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(REPO, 'target', 'plants')   # generated models, git-ignored
os.makedirs(OUT, exist_ok=True)
G_LEAF = ('#4c4c4c', '#d2d2d2', '#dedede')     # grey foliage (tinted `foliage`)
G_STEM = ('#505050', '#a8a8a8')
PREVIEW_TINT = {'grass': (0x8c, 0xb9, 0x50), 'foliage': (0x7a, 0xae, 0x4c)}
# The green of the leaves for what is painted with flowers on the same image, which no biome tints.
STALK = [tuple(c * t // 255 for c, t in zip(hex2(one), PREVIEW_TINT['foliage'])) for one in P.LEAFY]

class Model:
    def __init__(self, name, w, budget=32, h=32):
        self.name, self.budget = name, budget
        self.a = Atlas(w, h); self.quads = []
    def add_box(self, lo, hi, side, top, tint=None):
        """An axis-aligned box (block units), one uv rectangle for its four sides, one for its
        top; the bottom face is never drawn."""
        self.boxes = getattr(self, 'boxes', [])
        self.boxes.append({'from': lo, 'to': hi, 'side': side, 'top': top, 'tint': tint})

    def add(self, quads, tint=None):
        for q in (quads if isinstance(quads, list) else [quads]):
            q['tint'] = tint; self.quads.append(q)

    def trimmed(self):
        """Every quad cut down to the opaque pixels of its uv rectangle (less overdraw)."""
        px = self.a.px; out = []
        for q in self.quads:
            u0, v0, u1, v1 = q['uv']
            xs = [x for x in range(u0, u1) for y in range(v0, v1) if px[x, y][3]]
            ys = [y for y in range(v0, v1) for x in range(u0, u1) if px[x, y][3]]
            if not xs: continue
            bx0, bx1, by0, by1 = min(xs), max(xs) + 1, min(ys), max(ys) + 1
            p0, p1, p2, p3 = q['p']
            def at(fx, fy):   # fx from u0, fy from the bottom edge (v1) up
                return [p0[k] + (p1[k] - p0[k]) * fx + (p3[k] - p0[k]) * fy for k in range(3)]
            fx0, fx1 = (bx0 - u0) / (u1 - u0), (bx1 - u0) / (u1 - u0)
            fy0, fy1 = (v1 - by1) / (v1 - v0), (v1 - by0) / (v1 - v0)
            out.append({'p': [at(fx0, fy0), at(fx1, fy0), at(fx1, fy1), at(fx0, fy1)],
                        'uv': [bx0, by0, bx1, by1], 'tint': q['tint']})
        return out

    def save(self):
        quads = self.trimmed()
        area_before = sum((q['uv'][2] - q['uv'][0]) * (q['uv'][3] - q['uv'][1]) for q in self.quads)
        area_after = sum((q['uv'][2] - q['uv'][0]) * (q['uv'][3] - q['uv'][1]) for q in quads)
        boxes = getattr(self, 'boxes', [])
        tris = 2 * len(quads) + 10 * len(boxes)
        self.a.im.save(os.path.join(OUT, f'{self.name}.png'))
        prev = self.a.im.copy(); pp = prev.load()
        for q in quads:
            if not q['tint']: continue
            t = PREVIEW_TINT[q['tint']]; u0, v0, u1, v1 = q['uv']
            for y in range(v0, v1):
                for x in range(u0, u1):
                    r, g, b, al = self.a.px[x, y]
                    if al: pp[x, y] = (r * t[0] // 255, g * t[1] // 255, b * t[2] // 255, al)
        prev.save(os.path.join(OUT, f'{self.name}_preview.png'))
        json.dump({'w': self.a.w, 'h': self.a.h, 'quads': quads, 'boxes': boxes}, open(os.path.join(OUT, f'{self.name}.json'), 'w'))
        flag = 'OK' if tris <= self.budget else 'OVER BUDGET'
        print(f'{self.name:12} {tris:3} triangles (budget {self.budget}) {flag}; texels drawn {area_after} instead of {area_before} ({100 - 100 * area_after // max(1, area_before)} % less)')

# ---- shared helpers ------------------------------------------------------------------------------
STEM_TINT = 'foliage'   # the strips' tint channel; a painted plant sets None around its stems() call

def stem_strip_uv(m):
    """A 2 x 32 shaded stem strip at the right of the atlas (lit left column, shaded right),
    added once per model."""
    if getattr(m, 'strip_uv', None): return m.strip_uv
    w0 = m.a.w
    a2 = Atlas(w0 + 2, m.a.h); a2.im.paste(m.a.im, (0, 0)); a2.px = a2.im.load(); m.a = a2
    ramp = P.tones(G_STEM)
    for y in range(32):
        t = (31 - y) / 31
        joint = (31 - y) % 11 == 8  # a knot now and then
        a2.put(w0, y, P.tone(ramp, 3.0 + 1.6 * t + joint))
        a2.put(w0 + 1, y, P.tone(ramp, 1.2 + 1.4 * t - joint))
    m.strip_uv = [w0, 0, w0 + 2]
    return m.strip_uv

def stem_quads(m, base, top, width=2 / 32):
    """Two narrow strips crossed along the stem axis from base to top: a stem with volume."""
    u0, v0, u1 = stem_strip_uv(m)
    ax = [top[k] - base[k] for k in range(3)]; ln = math.sqrt(sum(v * v for v in ax)) or 1
    a = [v / ln for v in ax]
    h = [-a[2], 0.0, a[0]]; hl = math.sqrt(h[0] ** 2 + h[2] ** 2) or 1; h = [h[0] / hl, 0.0, h[2] / hl]
    v = [a[1] * h[2] - a[2] * h[1], a[2] * h[0] - a[0] * h[2], a[0] * h[1] - a[1] * h[0]]
    px = max(2, min(32, int(round(ln * 32))))
    uv = [u0, 32 - px, u1, 32]
    qs = []
    for side in (h, v):
        d = [c * width / 2 for c in side]
        qs.append({'p': [[base[k] - d[k] for k in range(3)], [base[k] + d[k] for k in range(3)],
                         [top[k] + d[k] for k in range(3)], [top[k] - d[k] for k in range(3)]], 'uv': uv})
    return qs

def stems(m, p, r, offsets, heights, nz, leaves=0):
    """Stems leaving the centre on panel p, one per (offset from the panel centre in px, height
    in px). Each stem is two crossed shaded strips (volume from every side); its small leaves, if
    any, stay painted on the panel along the same straight line. Returns the tops."""
    a = m.a; box = (p * 32, 0, p * 32 + 32, 32); tops = []
    for i, (off, h) in enumerate(zip(offsets, heights)):
        x0 = 16 + off * 0.35
        bend = off * 0.65 + r.uniform(-1, 1)
        for k in range(h + 1):
            t = k / h; x = x0 + bend * t
            for li in range(leaves):
                if k == int(h * (li + 1) / (leaves + 2)):
                    side = 1 if (i + li) % 2 else -1
                    figures.put(a, p * 32 + int(round(x)) + (1 if side > 0 else -5), 31 - k - 3, figures.TWIG_LEAF, P.tones(G_LEAF), box=box, mirror=side < 0)
        base = panel_point(p, x0, 31.5); top = panel_point(p, x0 + bend, 31 - h)
        m.add(stem_quads(m, base, top), STEM_TINT)
        tops.append((x0 + bend, 31 - h))
    return tops

def head_points(per_panel, h_range, spread, m, seed, nz, leaves=0):
    """Heads spread around the plant: each stem leaves the centre in its own direction (the
    panels are 60 degrees apart, stems go left or right on them, alternating), at least `spread`
    px out, and the heights are spaced apart so no two heads sit at the same level."""
    total = sum(per_panel)
    r0 = random.Random(seed)
    lo, hi = h_range
    heights = [int(round(lo + (hi - lo) * (i + 0.5) / total)) for i in range(total)]
    r0.shuffle(heights)
    heads, k, side = [], 0, 1
    for p in range(3):
        r = random.Random(seed + p)
        offs, hs = [], []
        for i in range(per_panel[p]):
            offs.append(side * (spread + r.uniform(0, 3))); side = -side
            hs.append(heights[k]); k += 1
        for (x, y) in stems(m, p, r, offs, hs, nz, leaves):
            heads.append((panel_point(p, x, y), r))
    return heads

def yaw_of(c, r):
    return math.atan2(c[2], c[0]) if abs(c[0]) + abs(c[2]) > 0.02 else r.uniform(0, 6.28)

def radial_sprite(a, x0, y0, n, colour_at):
    """Fills an n x n sprite from colour_at(dx, dy, r, angle) (None = transparent)."""
    c = (n - 1) / 2
    for y in range(n):
        for x in range(n):
            dx, dy = x - c, y - c
            col = colour_at(dx, dy, math.hypot(dx, dy), math.atan2(dy, dx))
            if col: a.put(x0 + x, y0 + y, col)

# ---- species ---------------------------------------------------------------------------------------
def daisy():
    m = Model('daisy', 96 + 16 + 20); nz = Noise(9, 2.5)
    heads = head_points([1, 1, 1], (12, 22), 6, m, 77, nz)
    leaf_sprite(m.a, 96, 0, 16, 32, G_LEAF, Noise(10, 2.6), serrate=True)
    figures.put(m.a, 112, 0, figures.DAISY, figures.WHITE, figures.GOLD); figures.put(m.a, 122, 0, figures.turned(figures.DAISY), figures.WHITE, figures.GOLD)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 112, 32], 5, 0.52, 0.26, 35, start=10), 'foliage')
    for k, (c, r) in enumerate(heads):
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 10 / 32, r.uniform(20, 40), yaw_of(c, r), [112 + 10 * (k % 2), 0, 122 + 10 * (k % 2), 10]))
    return m

ROSE = P.ROSE
def rose():
    m = Model('rose', 96 + 16 + 6 + 5 + 3, budget=48); nz = Noise(7, 2.5)
    heads = head_points([1, 0, 1], (16, 24), 6, m, 300, nz, leaves=2)
    leaf_sprite(m.a, 96, 0, 16, 32, G_LEAF, Noise(8, 2.6), serrate=True, round_=True)
    P.rose_petal_sprite(m.a, 112, 0, nz=Noise(11, 1.5))
    for y in range(5):                       # inner petal, darker, tighter
        for x in range(5):
            if (x in (0, 4) and y == 0): continue
            f = 0.9 + 2.0 * (4 - y) / 4 - abs(x - 2) * 0.3
            m.a.put(118 + x, y, hex2(ROSE[max(0, min(5, int(round(f))))]) + (255,))
    spiral = ["231", "302", "123"]           # the bud seen from above
    for y in range(3):
        for x in range(3):
            m.a.put(123 + x, y, hex2(ROSE[int(spiral[y][x])]) + (255,))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 112, 32], 3, 0.42, 0.26, 30, start=20), 'foliage')
    for (c, r) in heads:
        s = r.uniform(0, 90)
        m.add(ring_at([c[0], c[1] - 0.01, c[2]], [112, 0, 118, 6], 4, 6 / 32, 6 / 32, 52, start=s, out=1 / 32))
        m.add(ring_at([c[0], c[1] + 0.01, c[2]], [118, 0, 123, 5], 2, 5 / 32, 5 / 32, 76, start=s + 45, out=0.3 / 32))
        m.add(tilted_quad([c[0], c[1] + 3.5 / 32, c[2]], 3 / 32, 0, 0, [123, 0, 126, 3]))
    return m

def dandelion():
    m = Model('dandelion', 96 + 12 + 8 + 5 + 9); nz = Noise(12, 2.5)
    heads = head_points([1, 1, 1], (10, 19), 6, m, 410, nz)
    lobed_leaf(m.a, 96, 0, 12, 32, G_LEAF, every=6, back=True)     # "dent-de-lion": its teeth point to its foot
    figures.put(m.a, 108, 0, figures.DANDELION, figures.GOLD)
    figures.put(m.a, 116, 0, figures.DANDELION_HEART, figures.GOLD)
    figures.put(m.a, 121, 0, figures.SEED_CLOCK, figures.DOWN)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 32], 4, 0.5, 0.38, 12, start=5), 'foliage')
    for k, (c, r) in enumerate(heads):
        yaw = yaw_of(c, r)
        if k == 2:   # a seed clock: two crossed upright discs and a flat one
            m.add(tilted_quad(c[:1] + [c[1] + 0.06] + c[2:], 9 / 32, 90, yaw, [121, 0, 130, 9]))
            m.add(tilted_quad(c[:1] + [c[1] + 0.06] + c[2:], 9 / 32, 90, yaw + 1.57, [121, 0, 130, 9]))
            continue
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 8 / 32, 25, yaw, [108, 0, 116, 8]))
        m.add(tilted_quad([c[0], c[1] + 0.03, c[2]], 5 / 32, 25, yaw, [116, 0, 121, 5]))
    return m

def poppy():
    m = Model('poppy', 96 + 16 + 7 + 3); nz = Noise(13, 2.5)
    heads = head_points([1, 0, 1], (15, 25), 7, m, 520, nz)
    leaf_sprite(m.a, 96, 0, 16, 32, G_LEAF, Noise(14, 2.6), serrate=True)
    figures.put(m.a, 112, 0, figures.POPPY_PETAL, figures.POPPY)
    for y in range(3):
        for x in range(3):
            m.a.put(119 + x, y, hex2('#3c4a2a' if (x, y) == (1, 1) else '#22281a') + (255,))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 112, 32], 2, 0.42, 0.28, 40, start=30), 'foliage')
    for (c, r) in heads:
        m.add(ring_at([c[0], c[1] - 0.02, c[2]], [112, 0, 119, 7], 4, 7 / 32, 7 / 32, 48, start=r.uniform(0, 90), out=0.5 / 32))
        m.add(tilted_quad([c[0], c[1] + 2 / 32, c[2]], 3 / 32, 0, 0, [119, 0, 122, 3]))
    return m

def cornflower():
    m = Model('cornflower', 96 + 8 + 8 + 8); nz = Noise(15, 2.5)
    heads = head_points([1, 1, 1], (14, 25), 6, m, 610, nz)
    leaf_sprite(m.a, 96, 0, 8, 32, G_LEAF, Noise(16, 2.6), serrate=False)
    figures.put(m.a, 104, 0, figures.CORNFLOWER_OVER, figures.CORNFLOWER, figures.VIOLET)
    figures.put(m.a, 112, 0, figures.CORNFLOWER_UNDER, figures.CORNFLOWER, figures.VIOLET)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 104, 32], 2, 0.55, 0.13, 62, start=15), 'foliage')
    for k, (c, r) in enumerate(heads):
        yaw = yaw_of(c, r)
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 8 / 32, 30, yaw, [104, 0, 112, 8]))
        m.add(tilted_quad([c[0], c[1] + 0.02, c[2]], 8 / 32, 70, yaw + 1.9, [112, 0, 120, 8]))
    return m

def buttercup():
    m = Model('buttercup', 96 + 16 + 7); nz = Noise(17, 2.5)
    heads = head_points([1, 2, 1], (11, 22), 6, m, 710, nz)
    leaf_sprite(m.a, 96, 0, 16, 32, G_LEAF, Noise(18, 2.6), serrate=True, round_=True)
    figures.put(m.a, 112, 0, figures.BUTTERCUP, figures.GOLD, figures.BUD)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 112, 32], 4, 0.34, 0.3, 22, start=40), 'foliage')
    for (c, r) in heads:
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 7 / 32, r.uniform(15, 35), yaw_of(c, r), [112, 0, 119, 7]))
    return m

def short_grass():
    m = Model('short_grass', 96); a0, quads, _ = P.short_grass(); m.a = a0; m.add(quads, 'grass'); return m
def tall_grass():
    m = Model('tall_grass', 96); a0, quads, _ = P.tall_grass(); m.a = a0; m.add(quads, 'grass'); return m
def fern():
    m = Model('fern', 32); a0, quads, _ = P.fern(); m.a = a0; m.add(quads, 'grass'); return m


def crossed(c, w, h, yaw, uv):
    """Two upright quads crossed at 90 degrees, base centred on c: a small 3D tuft or ball."""
    qs = []
    for k in range(2):
        a = yaw + k * math.pi / 2; dx, dz = math.cos(a) * w / 2, math.sin(a) * w / 2
        qs.append({'p': [[c[0] - dx, c[1], c[2] - dz], [c[0] + dx, c[1], c[2] + dz],
                         [c[0] + dx, c[1] + h, c[2] + dz], [c[0] - dx, c[1] + h, c[2] - dz]], 'uv': uv})
    return qs

def clover(name, petals, head_h, stem_h, n_heads, seed):
    m = Model(name, 96 + 9 + 7); nz = Noise(seed, 2.5)
    heads = head_points([1, 1, 1][:3] if n_heads == 3 else [1, 0, 1], stem_h, 5, m, seed, nz)
    figures.put(m.a, 96, 0, figures.CLOVER_LEAF, P.tones(G_LEAF))
    figures.put(m.a, 105, 0, figures.CLOVER_HEAD, petals, figures.BUD)
    m.add(panels(3, 1.0), 'foliage')
    r = random.Random(seed)
    leaves = []
    for i in range(6 if n_heads == 2 else 4):     # leaves on short petioles, spread at several radii
        ang = i * 1.05 + r.uniform(-0.3, 0.3); rad = r.uniform(0.08, 0.3); h = r.uniform(0.06, 0.2)
        leaves.append(tilted_quad([math.cos(ang) * rad, h, math.sin(ang) * rad], 9 / 32, r.uniform(5, 25), ang, [96, 0, 105, 9]))
    m.add(leaves, 'foliage')
    for (c, rr) in heads:
        m.add(crossed([c[0], c[1] - 1 / 32, c[2]], 7 / 32, 7 / 32 * head_h, rr.uniform(0, 3.14), [105, 0, 112, 7]))
    return m

def white_clover():
    return clover('white_clover', figures.CREAM, 1.0, (5, 9), 2, 801)
def red_clover():
    return clover('red_clover', figures.ROSY, 1.15, (8, 15), 3, 811)

def yarrow():
    m = Model('yarrow', 96 + 12 + 9 + 9); nz = Noise(821, 2.5)
    heads = head_points([1, 1, 1], (17, 25), 6, m, 821, nz)
    P.frond_sprite(m.a, 96, 0, 12, 32, Noise(822, 2.0), seed=3)      # feathery "millefeuille" leaf
    figures.put(m.a, 108, 0, figures.YARROW, figures.CREAM, figures.DISC); figures.put(m.a, 117, 0, figures.turned(figures.YARROW), figures.CREAM, figures.DISC)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 32], 5, 0.5, 0.36, 50, start=12), 'foliage')
    for k, (c, r) in enumerate(heads):
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 9 / 32, r.uniform(5, 15), yaw_of(c, r), [108 + 9 * (k % 2), 0, 117 + 9 * (k % 2), 9]))
    return m

def plantain():
    m = Model('plantain', 96 + 10 + 4); nz = Noise(841, 2.5)
    heads = head_points([1, 1, 1], (15, 24), 4, m, 841, nz)
    ribbed_leaf(m.a, 96, 0, 10, 32, G_LEAF)
    figures.put(m.a, 106, 0, figures.PLANTAIN_SPIKE, figures.RUST)     # a pale ring of anthers around a brown spike
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 106, 32], 4, 0.5, 0.3, 22, start=0), 'foliage')
    for (c, r) in heads:
        m.add(crossed([c[0], c[1] - 1 / 32, c[2]], 3 / 32, 7 / 32, r.uniform(0, 3.14), [106, 0, 109, 7]))
    return m

def bellflower():
    m = Model('bellflower', 96 + 8 + 6); nz = Noise(851, 2.5)
    heads = head_points([1, 1, 1], (18, 26), 5, m, 851, nz, leaves=1)
    leaf_sprite(m.a, 96, 0, 8, 32, G_LEAF, Noise(852, 2.6), serrate=False)
    bell = ["..33..", ".3443.", "334442", "234431", "234431", "12..21"]   # side view, mouth down
    ramp = ['#2e2470', '#4b3ea8', '#6f62d6', '#9a8ef0', '#c2b9ff']
    for y, row in enumerate(bell):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(104 + x, y, hex2(ramp[int(ch)]) + (255,))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 104, 32], 3, 0.5, 0.14, 55, start=20), 'foliage')
    for (c, r) in heads:    # each stem ends in a nodding bell, plus a second bell lower down
        m.add(crossed([c[0], c[1] - 6 / 32, c[2]], 6 / 32, 6 / 32, r.uniform(0, 3.14), [104, 0, 110, 6]))
    for (c, r) in heads[:2]:
        m.add(crossed([c[0] * 0.8, c[1] - 12 / 32, c[2] * 0.8], 5 / 32, 5 / 32, r.uniform(0, 3.14), [104, 0, 110, 6]))
    return m

def thistle():
    m = Model('thistle', 96 + 16 + 8); nz = Noise(861, 2.5)
    heads = head_points([1, 0, 1], (20, 28), 5, m, 861, nz, leaves=1)
    lobed_leaf(m.a, 96, 0, 16, 32, G_LEAF, every=5, deep=0.6, spines=True)
    figures.put(m.a, 112, 0, figures.THISTLE_HEAD, figures.THISTLE, figures.BUD)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 112, 32], 5, 0.55, 0.42, 38, start=5), 'foliage')
    for (c, r) in heads:
        m.add(crossed([c[0], c[1] - 2 / 32, c[2]], 7 / 32, 8 / 32, r.uniform(0, 3.14), [112, 0, 120, 8]))
    return m

def nettle():
    m = Model('nettle', 96 + 12); nz = Noise(871, 2.5)
    for p in range(3):           # upright stems with opposite pairs of toothed leaves
        r = random.Random(871 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for s in range(2):
            x0 = 16 + (s - 0.5) * 8 + r.uniform(-1, 1); h = r.randint(22, 30)
            for k in range(h + 1):
                t = k / h
                m.a.put(p * 32 + x0, 31 - k, paint(*G_STEM, 0.25 + 0.5 * t, 9), box)
                if k > 5 and (k - 5) % 6 == 0 and k < h - 2:
                    ln = 6 - 3 * t
                    for side in (-1, 1):
                        for j in range(1, int(ln) + 1):
                            u = j / ln; wdt = 1.6 * math.sin(math.pi * min(1, u * 1.1))
                            for dy in range(-int(wdt), int(wdt) + 1):
                                f = 0.3 + 0.3 * t + 0.15 * u - dy * 0.08 + (0.1 if (j + dy) % 2 == 0 and abs(dy) == int(wdt) else 0)
                                m.a.put(p * 32 + x0 + side * j, 31 - k + dy - int(u * 2), paint(G_LEAF[0], G_LEAF[1], f, 12), box)
    leaf_sprite(m.a, 96, 0, 12, 24, G_LEAF, Noise(872, 2.4), serrate=True, round_=True)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 24], 4, 0.4, 0.3, 45, start=30), 'foliage')
    return m


# ---- forest ----------------------------------------------------------------------------------------
def raceme(a, x0, y0, w, h, n, bell, ramp, low=0.35):
    """A flower stem that arches to the right with `n` bells hanging from it, in turn close to it and farther: on one image, so its green is painted (`STALK`)."""
    places = []
    for y in range(h - 1, 2, -1):
        t = (h - 1 - y) / (h - 1)
        x = 2 + int(round((w - 5) * t ** 2.2))
        a.put(x0 + x, y0 + y, STALK[2 + (t > 0.3) + (t > 0.7)] + (255,))
        places.append((x, y))
    for i in range(n):
        x, y = places[int((low + (0.95 - low) * i / max(1, n - 1)) * (len(places) - 1))]
        aside = 1 + 2 * (i % 2)
        for k in range(1, aside):
            a.put(x0 + x + k, y0 + y, STALK[2] + (255,))
        figures.put(a, x0 + x + aside - len(bell[0]) // 2, y0 + y + 1, bell, ramp)

def lily_of_the_valley():
    m = Model('lily_of_the_valley', 12 + 14, budget=32); nz = Noise(901, 2.5)
    # two broad upright leaves sheathing each other
    ribbed_leaf(m.a, 0, 0, 12, 32, G_LEAF)
    raceme(m.a, 12, 0, 14, 24, 6, figures.LILY_BELL, figures.CREAM)
    r = random.Random(901)
    leaves = []
    for i in range(3):
        a0 = i * 2.1 + r.uniform(-0.3, 0.3)
        leaves += ring([0, 0, 12, 32], 1, 0.75, 0.36, 72 - 6 * i, start=math.degrees(a0))
    m.add(leaves, 'foliage')
    for k in range(2):           # two flowering stems
        a0 = 0.8 + k * 2.6
        c = [math.cos(a0) * 0.08, 0.0, math.sin(a0) * 0.08]
        m.add(crossed(c, 14 / 32, 24 / 32, a0, [12, 0, 26, 24]))
    return m

def bluebell():
    m = Model('bluebell', 6 + 14, budget=32); nz = Noise(911, 2.5)
    strap_leaf(m.a, 0, 0, 6, 32, G_LEAF, curl=1.2)
    raceme(m.a, 6, 0, 14, 28, 6, figures.BLUEBELL, figures.BLUES)
    m.add(ring([0, 0, 6, 32], 6, 0.75, 0.19, 58, start=10), 'foliage')
    for k in range(3):
        a0 = k * 2.1 + 0.3
        c = [math.cos(a0) * 0.06, 0.0, math.sin(a0) * 0.06]
        m.add(crossed(c, 14 / 32, 28 / 32, a0, [6, 0, 20, 28]))
    return m

def wood_anemone():
    m = Model('wood_anemone', 96 + 12 + 18); nz = Noise(921, 2.5)
    heads = head_points([1, 1, 1], (7, 13), 6, m, 921, nz)
    P.frond_sprite(m.a, 96, 0, 12, 24, Noise(922, 2.0), seed=5)     # deeply divided leaf
    figures.put(m.a, 108, 0, figures.ANEMONE, figures.WHITE, figures.GOLD); figures.put(m.a, 117, 0, figures.turned(figures.ANEMONE), figures.WHITE, figures.GOLD)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 24], 5, 0.36, 0.3, 30, start=15), 'foliage')
    for k, (c, r) in enumerate(heads):
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 9 / 32, r.uniform(20, 40), yaw_of(c, r), [108 + 9 * (k % 2), 0, 117 + 9 * (k % 2), 9]))
    return m

def violet():
    m = Model('violet', 96 + 10 + 7); nz = Noise(931, 2.5)
    heads = head_points([1, 0, 1], (8, 12), 5, m, 931, nz)
    round_leaf(m.a, 96, 0, 10, G_LEAF)
    figures.put(m.a, 106, 0, figures.VIOLET_FLOWER, figures.VIOLET, figures.GOLD)
    r = random.Random(931)
    leaves = []
    for i in range(6):
        a0 = i * 1.05 + r.uniform(-0.25, 0.25)
        leaves.append(tilted_quad([math.cos(a0) * 0.12, r.uniform(0.07, 0.17), math.sin(a0) * 0.12], 10 / 32, r.uniform(25, 50), a0, [96, 0, 106, 12]))
    m.add(panels(3, 1.0), 'foliage'); m.add(leaves, 'foliage')
    for (c, r) in heads:     # flowers face sideways, nodding a little
        m.add(tilted_quad([c[0], c[1], c[2]], 5 / 32, 75, yaw_of(c, r), [106, 0, 111, 5]))
    return m

def wild_strawberry():
    m = Model('wild_strawberry', 96 + 11 + 7 + 3); nz = Noise(941, 2.5)
    heads = head_points([1, 1, 1], (6, 11), 5, m, 941, nz)
    figures.put(m.a, 96, 0, figures.STRAWBERRY_LEAF, P.tones(G_LEAF))
    figures.put(m.a, 107, 0, figures.STRAWBERRY_FLOWER, figures.WHITE, figures.GOLD)
    figures.put(m.a, 114, 0, figures.STRAWBERRY, figures.CRIMSON, figures.BUD)
    r = random.Random(941)
    leaves = []
    for i in range(5):
        a0 = i * 1.26 + r.uniform(-0.3, 0.3)
        leaves.append(tilted_quad([math.cos(a0) * 0.16, r.uniform(0.1, 0.22), math.sin(a0) * 0.16], 11 / 32, r.uniform(15, 35), a0, [96, 0, 107, 11]))
    m.add(panels(3, 1.0), 'foliage'); m.add(leaves, 'foliage')
    for k, (c, rr) in enumerate(heads):
        if k == 1:   # a ripe berry hanging below the flowers
            m.add(crossed([c[0], c[1] - 5 / 32, c[2]], 3 / 32, 4 / 32, rr.uniform(0, 3.14), [114, 0, 117, 4]))
        else:
            m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 7 / 32, rr.uniform(20, 45), yaw_of(c, rr), [107, 0, 114, 7]))
    return m

def wood_sorrel():
    m = Model('wood_sorrel', 96 + 9 + 6); nz = Noise(951, 2.5)
    heads = head_points([1, 0, 1], (6, 10), 5, m, 951, nz)
    figures.put(m.a, 96, 0, figures.SORREL_LEAF, P.tones(G_LEAF))
    figures.put(m.a, 105, 0, figures.SORREL_FLOWER, figures.WHITE, figures.GOLD)
    r = random.Random(951)
    leaves = []
    for i in range(6):
        a0 = i * 1.05 + r.uniform(-0.3, 0.3)
        leaves.append(tilted_quad([math.cos(a0) * r.uniform(0.05, 0.2), r.uniform(0.08, 0.2), math.sin(a0) * 0.15], 9 / 32, r.uniform(5, 20), a0, [96, 0, 105, 9]))
    m.add(panels(3, 1.0), 'foliage'); m.add(leaves, 'foliage')
    for (c, rr) in heads:
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 6 / 32, rr.uniform(30, 55), yaw_of(c, rr), [105, 0, 111, 6]))
    return m

def foxglove():
    H = 48     # 1.5 blocks tall, still 32 px per block
    m = Model('foxglove', 16 + 16, budget=48, h=H); nz = Noise(961, 2.5)
    leaf_sprite(m.a, 0, 16, 16, 32, G_LEAF, Noise(962, 2.6), serrate=False, round_=True)
    # the spike: tubular bells hanging to one side, spaced, smaller towards the top, then buds
    ramp = ['#3a0e2a', '#7a2060', '#b2408c', '#d86cb0', '#f0a4d4', '#fbe0f0']
    cx = 4
    stem = {}
    for y in range(H - 1, 1, -1):
        x = cx + 0.8 * math.sin(y * 0.12)
        stem[y] = x
        m.a.put(16 + x, y, hex2('#4f7a3a') + (255,))
        if y > 20: m.a.put(16 + x - 1, y, hex2('#3f6630') + (255,))     # thicker lower stem
    bells = [(42, 7), (38, 7), (34, 6), (30, 6), (26, 5), (23, 5), (20, 4)]   # (stalk y, size)
    for (y, size) in bells:
        x0 = stem[y] + 1
        for by in range(size + 1):
            t = by / size                                              # 0 at the stalk, 1 at the mouth
            w = 2 + int(round(t * (size - 2)))
            for bx in range(w):
                f = 3 + (1 if bx == 0 else 0) - (1 if bx == w - 1 else 0) + (1 if by == 0 else 0)
                if by == size and 0 < bx < w - 1: f = 0                # dark spotted throat
                m.a.put(16 + x0 + bx + by // 2, y + by, hex2(ramp[max(0, min(5, f))]) + (255,))
    for i, y in enumerate(range(17, 4, -3)):                            # buds, alternating, tapering
        x0 = stem[y] + (1 if i % 2 == 0 else -2)
        k = max(1, 2 - i // 2)
        for by in range(k):
            for bx in range(k):
                m.a.put(16 + x0 + bx, y + by, hex2('#c06a9c' if by == 0 else '#7a9a4c') + (255,))
    m.add(ring([0, 16, 16, 48], 6, 0.55, 0.42, 25, start=0), 'foliage')
    for k in range(2):           # the spike seen from two sides
        a0 = 0.4 + k * math.pi / 2
        m.add(crossed([0, 0, 0], 14 / 32, H / 32, a0, [16, 0, 30, H])[:1] if False else {'p': [[-math.cos(a0) * 8 / 32, 0, -math.sin(a0) * 8 / 32], [math.cos(a0) * 8 / 32, 0, math.sin(a0) * 8 / 32], [math.cos(a0) * 8 / 32, H / 32, math.sin(a0) * 8 / 32], [-math.cos(a0) * 8 / 32, H / 32, -math.sin(a0) * 8 / 32]], 'uv': [16, 0, 32, H]})
    return m


# ---- waterside, heath, mountain, garden -------------------------------------------------------------
def tall_blades(m, H, n, seed, h_range, w_range, lo=0.12, hi=0.9, bend=6, ramp=GREY):
    """Grey (or given ramp) blades on the three panels of an H px tall model."""
    nz = Noise(seed, 2.5)
    for p in range(3):
        r = random.Random(seed + p); box = (p * 32, 0, p * 32 + 32, H)
        bl = [(r.uniform(6, 26), r.randint(*h_range), r.uniform(-bend, bend), r.uniform(*w_range)) for _ in range(n)]
        for i, (x, h, b, w) in enumerate(sorted(bl, key=lambda q: -q[1])):
            blade(m.a, box, p * 32 + x, H - 1, h, b, w, nz, lo=lo, hi=hi, dark=ramp[0], light=ramp[1])

def reed():
    H = 64; m = Model('reed', 96 + 10, budget=32, h=H)
    tall_blades(m, H, 7, 1001, (40, 60), (1.6, 2.4), bend=4)
    for y in range(22):          # the feathery purple-brown panicle, drooping to one side
        t = y / 21
        for x in range(10):
            dx = x - 2 - t * 4
            if abs(dx) > 1.5 + 2.2 * math.sin(math.pi * t): continue
            if (x * 7 + y * 3) % 5 == 0: continue
            f = 0.75 - t * 0.35 + dx * 0.04
            m.a.put(96 + x, y, paint('#4a3a3e', '#c8b8a8', f, 10))
    m.add(panels(3, 2.0), 'grass')
    for k in range(3):
        a0 = k * 2.1 + 0.4; c = [math.cos(a0) * 0.15, 1.45 + 0.1 * k, math.sin(a0) * 0.15]
        m.add(crossed(c, 10 / 32, 22 / 32, a0, [96, 0, 106, 22]))
    return m

def cattail():
    H = 64; m = Model('cattail', 96 + 4, budget=32, h=H)
    tall_blades(m, H, 6, 1011, (38, 62), (2.0, 3.0), bend=5)
    spike = ["..", "11", "23", "23", "34", "34", "34", "34", "23", "23", "12", "01", ".0", ".0"]
    ramp = ['#6a5a3a', '#3e2a18', '#5a3c20', '#6e4a28', '#86603a']
    for y, row in enumerate(spike):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(96 + x + 1, y + 1, hex2(ramp[int(ch)]) + (255,))
    m.add(panels(3, 2.0), 'grass')
    for k in range(2):
        a0 = k * 2.6 + 0.8; c = [math.cos(a0) * 0.12, 1.32 + 0.12 * k, math.sin(a0) * 0.12]
        m.add(crossed(c, 4 / 32, 15 / 32, a0, [96, 0, 100, 16]))
    return m

def yellow_iris():
    H = 48; m = Model('yellow_iris', 96 + 14, budget=32, h=H)
    tall_blades(m, H, 6, 1021, (30, 46), (2.6, 3.6), bend=3)     # sword-shaped leaves
    flower = ["...44...", "..4554..", ".345543.", "34522543", "2341.432", ".23..32.", "..2..2..", "........"]
    ramp = ['#6a4a10', '#8a6a1a', '#c8a01e', '#e8c42a', '#f8dc4a', '#fff08a']
    for y, row in enumerate(flower):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(96 + x + 3, y, hex2(ramp[int(ch)]) + (255,))
    m.add(panels(3, 1.5), 'foliage')
    for k in range(2):
        a0 = k * 2.5 + 0.5; c = [math.cos(a0) * 0.12, 1.05 + 0.12 * k, math.sin(a0) * 0.12]
        m.add(crossed(c, 8 / 32, 8 / 32, a0, [99, 0, 107, 8]))
    return m

def water_lily():
    m = Model('water_lily', 16 + 10, budget=32); nz = Noise(1031, 2.0)
    for y in range(16):          # round floating pad with its slit (painted, never tinted: it sits on water)
        for x in range(16):
            dx, dy = x - 7.5, y - 7.5; r = math.hypot(dx, dy)
            if r > 7.6 or (dy > 0 and abs(dx) < 0.9 + dy * 0.25): continue
            f = 0.35 + 0.25 * (1 - r / 7.6) - dx * 0.02 + nz(x, y) * 0.08 + (0.08 if abs(math.atan2(dy, dx) * 6 % 1 - 0.5) < 0.06 else 0)
            m.a.put(x, y, paint('#1f4a26', '#6aa44a', f, 10))
    def lily(dx, dy, r, ang):
        if r > 4.8: return None
        if r < 1.2: return hex2('#e8c040') + (255,)
        k = (ang / (2 * math.pi) * 10) % 1
        if r > 3.2 and (k < 0.18 or k > 0.82): return None
        return paint('#c2b2bc', '#fffbfc', 0.7 - dy * 0.05 - (0.18 if r < 2.2 else 0), 10, '#f8dce8', 0.3)
    radial_sprite(m.a, 16, 0, 10, lily)
    r = random.Random(1031)
    pads = []
    for i in range(3):
        a0 = i * 2.1 + r.uniform(-0.3, 0.3); rad = r.uniform(0.12, 0.25)
        pads.append(tilted_quad([math.cos(a0) * rad, 0.02 + i * 0.002, math.sin(a0) * rad], r.uniform(12, 16) / 32, 0, a0, [0, 0, 16, 16]))
    m.add(pads)
    m.add(tilted_quad([0.02, 0.06, -0.03], 10 / 32, 10, 1.0, [16, 0, 26, 10]))
    m.add(crossed([0.02, 0.03, -0.03], 8 / 32, 4 / 32, 0.3, [17, 3, 25, 7]))
    return m

def heather():
    m = Model('heather', 96 + 12); nz = Noise(1041, 2.5)
    for p in range(3):           # a low rounded shrublet: twigs splaying from the base, bell clusters
        r = random.Random(1041 + p); box = (p * 32, 0, p * 32 + 32, 32)
        twigs = []
        for t_ in range(13):
            lean = r.uniform(-1, 1)
            twigs.append((16 + lean * 3, int(9 + 6 * (1 - abs(lean)) + r.uniform(-1.5, 1.5)), lean * 9))
        for (x0, h, b) in twigs:
            for k in range(h + 1):
                t = k / h; x = x0 + b * t ** 1.4
                m.a.put(p * 32 + x, 31 - k, paint('#3a2e26', '#6a5a46', 0.35 + 0.3 * t, 6), box)
                if t > 0.4 and (k + int(x0)) % 3 != 0:      # clusters of tiny bells on the upper twigs
                    for dx_ in ((-1, 0) if (k % 2) else (0, 1)):
                        col = paint('#6a2a62', '#e48ad2', 0.3 + 0.55 * t + nz(x + dx_, k) * 0.15, 10)
                        m.a.put(p * 32 + x + dx_, 31 - k, col, box)
                elif t <= 0.4 and k % 2 == 0:
                    m.a.put(p * 32 + x + (1 if b > 0 else -1), 31 - k, paint('#2e4a2a', '#7a9a5a', 0.4, 8), box)
    m.add(panels(3, 1.0))      # bells and woody twigs: painted, not tinted
    return m

def thyme():
    m = Model('thyme', 12); nz = Noise(1051, 2.0)
    for y in range(12):          # a low mat of tiny leaves with pink flower dots, seen from above
        for x in range(12):
            dx, dy = x - 5.5, y - 5.5
            if dx * dx + dy * dy > 31: continue
            if nz(x * 3, y * 3) > 0.35: m.a.put(x, y, paint('#8a4a7a', '#f0b8e0', 0.6 - dy * 0.03, 8))
            elif (x + 2 * y) % 3: m.a.put(x, y, paint('#2e4a2a', '#8aa86a', 0.45 + nz(x, y) * 0.3, 8))
    r = random.Random(1051)
    qs = []
    for i in range(5):
        a0 = i * 1.26 + r.uniform(-0.3, 0.3)
        qs.append(tilted_quad([math.cos(a0) * 0.18, 0.03 + r.uniform(0, 0.05), math.sin(a0) * 0.18], 12 / 32, r.uniform(5, 30), a0, [0, 0, 12, 12]))
    m.add(qs)      # thyme keeps its own grey-green: painted
    return m

def lavender():
    m = Model('lavender', 96 + 4); nz = Noise(1061, 2.5)
    LAV_LEAF = ('#46564c', '#a9bca8')                              # silvery: painted, not tinted
    for p in range(3):
        r = random.Random(1061 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(14):
            x0 = 16 + r.uniform(-6, 6); h = r.randint(4, 10)
            blade(m.a, box, p * 32 + x0, 31, h, (x0 - 16) * 0.9, 1.7, nz, lo=0.1, hi=0.8, dark=LAV_LEAF[0], light=LAV_LEAF[1])
        for i in range(3):
            x0 = 16 + (i - 1) * 4 + r.uniform(-1, 1); h = r.randint(18, 26)
            for k in range(h - 7):
                m.a.put(p * 32 + x0 + (x0 - 16) * 0.25 * k / h, 31 - k, paint('#4a5a42', '#8aa07a', 0.4 + 0.3 * k / h, 6), box)
    figures.put(m.a, 96, 0, figures.LAVENDER_SPIKE, figures.VIOLET)
    m.add(panels(3, 1.0))
    r = random.Random(1062)
    for i in range(6):
        a0 = i * 1.05 + r.uniform(-0.2, 0.2); rad = r.uniform(0.08, 0.2)
        m.add(crossed([math.cos(a0) * rad, r.uniform(0.5, 0.62), math.sin(a0) * rad], 3 / 32, 10 / 32, a0, [96, 0, 99, 10])[:1])
    return m

def gentian():
    m = Model('gentian', 96 + 12 + 7); nz = Noise(1071, 2.5)
    heads = head_points([1, 1, 0], (5, 9), 4, m, 1071, nz)
    leaf_sprite(m.a, 96, 0, 12, 20, G_LEAF, Noise(1072, 2.4), serrate=False)
    trumpet = [".3.3.", "34443", "34543", "23432", ".232.", ".121.", "..1.."]     # deep blue trumpet
    ramp = ['#0c1240', '#14206e', '#1e34a8', '#2e52d6', '#4a74f0', '#8aa8ff']
    for y, row in enumerate(trumpet):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(108 + x, y, hex2(ramp[int(ch)]) + (255,))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 20], 5, 0.3, 0.26, 28, start=10), 'foliage')
    for (c, r) in heads:
        m.add(crossed([c[0], c[1] - 1 / 32, c[2]], 5 / 32, 7 / 32, r.uniform(0, 3.14), [108, 0, 113, 7]))
    return m

def edelweiss():
    m = Model('edelweiss', 96 + 10 + 11); nz = Noise(1081, 2.5)
    EDL = ('#566860', '#c4cec2', '#eef2e6')                                   # woolly silver: painted
    for p in range(3):
        r = random.Random(1081 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(2):
            x0 = 16 + (i - 0.5) * 7; h = r.randint(8, 13)
            for k in range(h + 1):
                m.a.put(p * 32 + x0, 31 - k, P.tone(P.tones(EDL), 2 + 2 * k / h), box)
    leaf_sprite(m.a, 96, 0, 10, 20, EDL, nz, serrate=False)
    figures.put(m.a, 106, 0, figures.EDELWEISS, figures.WHITE, figures.DISC)
    m.add(panels(3, 1.0)); m.add(ring([96, 0, 106, 20], 6, 0.3, 0.2, 15, start=0))
    for k in range(2):
        a0 = 0.5 + k * 3.0; c = [math.cos(a0) * 0.1, 0.3 + 0.05 * k, math.sin(a0) * 0.1]
        m.add(tilted_quad(c, 11 / 32, 25, a0, [106, 0, 117, 11]))
    return m

def sunflower():
    H = 64; m = Model('sunflower', 32 + 16 + 20, budget=48, h=H); nz = Noise(1091, 2.5)
    box = (0, 0, 32, H)
    for k in range(52):          # one thick stem, big leaves along it
        t = k / 51
        for dx in (0, 1):
            m.a.put(15 + dx + 1.5 * math.sin(t * 2), H - 1 - k, paint(*G_STEM, 0.25 + 0.5 * t - dx * 0.1, 9), box)
    leaf_sprite(m.a, 32, 0, 16, 32, G_LEAF, Noise(1092, 2.6), serrate=True, round_=True)
    def head(dx, dy, r, ang):
        if r > 9.8: return None
        if r < 5.6:     # dark seed disc with a spiral texture
            spiral = (math.atan2(dy, dx) * 3 + r * 1.3) % 1.0
            return paint('#1e140c', '#6a4a24', 0.35 + 0.3 * spiral - r * 0.03, 8)
        k = (ang / (2 * math.pi) * 18) % 1
        if r > 7.6 and (k < 0.25 or k > 0.75): return None
        return paint('#b07408', '#ffd02a', 0.5 + (r - 5.6) * 0.08 - dy * 0.03, 10, '#ffe88a', 0.3)
    radial_sprite(m.a, 48, 0, 20, head)
    panel = {'p': [[-0.5, 0, 0], [0.5, 0, 0], [0.5, H / 32, 0], [-0.5, H / 32, 0]], 'uv': [0, 0, 32, H]}
    panel2 = {'p': [[0, 0, -0.5], [0, 0, 0.5], [0, H / 32, 0.5], [0, H / 32, -0.5]], 'uv': [0, 0, 32, H]}
    m.add([panel, panel2], 'foliage')
    leaves = []
    for i, (h, a0) in enumerate([(0.35, 0.3), (0.6, 2.4), (0.85, 4.3), (1.1, 1.2)]):
        leaves += ring_at([0, h, 0], [32, 0, 48, 32], 1, 0.4, 0.28, 30, start=math.degrees(a0))
    m.add(leaves, 'foliage')
    m.add(tilted_quad([0.04, 1.72, 0.0], 20 / 32, 70, 0.0, [48, 0, 68, 20]))     # the big head faces outwards
    return m

def tulip():
    m = Model('tulip', 96 + 12 + 5); nz = Noise(1101, 2.5)
    heads = head_points([1, 0, 1], (14, 20), 3, m, 1101, nz)
    strap_leaf(m.a, 96, 0, 12, 26, G_LEAF)
    petal = [".12.", "1232", "2343", "2343", "2343", "1232"]
    ramp = ['#5a0a14', '#9a1428', '#d0283a', '#ea4a50', '#f87e76']
    for y, row in enumerate(petal):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(108 + x, y, hex2(ramp[int(ch)]) + (255,))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 26], 3, 0.55, 0.36, 62, start=20), 'foliage')
    for (c, r) in heads:     # a closed cup of three petals standing almost upright
        m.add(ring_at([c[0], c[1] - 0.02, c[2]], [108, 0, 112, 6], 3, 6 / 32, 4 / 32, 80, start=r.uniform(0, 120), out=1 / 32))
    return m

def blue_fescue():
    m = Model('blue_fescue', 96)
    tall_blades(m, 32, 24, 1111, (8, 18), (1.0, 1.6), bend=9, ramp=('#3e5a6a', '#b8d4dc'))   # painted blue-grey
    m.add(panels(3, 1.0))
    return m


# ---- 3D heads for the flowers whose shape is their identity -----------------------------------------
def iris3d():
    H = 48; m = Model('yellow_iris', 96 + 6 + 4, budget=48, h=H)
    tall_blades(m, H, 6, 1021, (30, 46), (2.6, 3.6), bend=3)
    yel = ['#6a4a10', '#a07a14', '#c8a01e', '#e8c42a', '#f8dc4a', '#fff08a']
    petal_sprite(m.a, 96, 0, 6, 8, yel, veins='#7a4a14', flare=0.7)     # fall: broad, veined
    petal_sprite(m.a, 102, 0, 4, 7, yel, base_dark=False, flare=0.5)    # standard: narrow
    m.add(panels(3, 1.5), 'foliage')
    for k in range(2):
        a0 = k * 2.5 + 0.5; c = [math.cos(a0) * 0.12, 1.02 + 0.12 * k, math.sin(a0) * 0.12]
        s = k * 40
        m.add(ring_at(c, [96, 0, 102, 8], 3, 8 / 32, 6 / 32, -35, start=s, out=1 / 32))        # falls droop
        m.add(ring_at(c, [102, 0, 106, 7], 3, 7 / 32, 4 / 32, 72, start=s + 60, out=0))        # standards rise
    return m

def tulip3d():
    m = Model('tulip', 96 + 12 + 5 + 4); nz = Noise(1101, 2.5)
    heads = head_points([1, 0, 1], (14, 20), 3, m, 1101, nz)
    strap_leaf(m.a, 96, 0, 12, 26, G_LEAF)
    red = ['#5a0a14', '#9a1428', '#d0283a', '#ea4a50', '#f87e76']
    petal_sprite(m.a, 108, 0, 5, 7, red, flare=0.75)
    petal_sprite(m.a, 113, 0, 4, 6, red[:4], flare=0.7)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 26], 2, 0.55, 0.36, 62, start=20), 'foliage')
    for (c, r) in heads:
        s = r.uniform(0, 120)
        m.add(ring_at([c[0], c[1] - 0.03, c[2]], [108, 0, 113, 7], 3, 7 / 32, 5 / 32, 78, start=s, out=1.2 / 32))
        m.add(ring_at([c[0], c[1] - 0.02, c[2]], [113, 0, 117, 6], 2, 6 / 32, 4 / 32, 84, start=s + 60, out=0.4 / 32))
    return m

def bellflower3d():
    m = Model('bellflower', 96 + 8 + 4); nz = Noise(851, 2.5)
    heads = head_points([1, 0, 1], (18, 26), 5, m, 851, nz, leaves=1)
    leaf_sprite(m.a, 96, 0, 8, 32, G_LEAF, Noise(852, 2.6), serrate=False)
    blue = ['#2e2470', '#4b3ea8', '#6f62d6', '#9a8ef0', '#c2b9ff']
    petal_sprite(m.a, 104, 0, 4, 6, blue, flare=0.8)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 104, 32], 3, 0.5, 0.14, 55, start=20), 'foliage')
    for (c, r) in heads:     # nodding bells: three petals pointing down and slightly out
        m.add(ring_at([c[0], c[1] - 0.5 / 32, c[2]], [104, 0, 108, 6], 3, 6 / 32, 4 / 32, -62, start=r.uniform(0, 120), out=0.6 / 32))
    return m

def gentian3d():
    m = Model('gentian', 96 + 12 + 4); nz = Noise(1071, 2.5)
    heads = head_points([1, 1, 0], (5, 9), 4, m, 1071, nz)
    leaf_sprite(m.a, 96, 0, 12, 20, G_LEAF, Noise(1072, 2.4), serrate=False)
    blue = ['#0c1240', '#14206e', '#1e34a8', '#2e52d6', '#4a74f0', '#8aa8ff']
    petal_sprite(m.a, 108, 0, 4, 8, blue, flare=0.85, spots=[(1, 5), (2, 6)])
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 20], 3, 0.3, 0.26, 28, start=10), 'foliage')
    for (c, r) in heads:     # an upright trumpet opening to the sky
        m.add(ring_at([c[0], c[1] - 1 / 32, c[2]], [108, 0, 112, 8], 4, 8 / 32, 4 / 32, 74, start=r.uniform(0, 90), out=0.6 / 32))
    return m

def foxglove3d():
    H = 48; m = Model('foxglove', 16 + 12 + 5, budget=48, h=H); nz = Noise(961, 2.5)
    leaf_sprite(m.a, 0, 16, 16, 32, G_LEAF, Noise(962, 2.6), serrate=False, round_=True)
    cx = 6
    for y in range(H - 1, 1, -1):          # the stem, two pixels thick where it bears the bells, one among the buds
        t = (H - 1 - y) / (H - 1)
        m.a.put(16 + cx, y, STALK[3 + (t > 0.5)] + (255,))
        if y > 16: m.a.put(16 + cx + 1, y, STALK[1 + (t > 0.5)] + (255,))
    for i, y in enumerate(range(18, 2, -3)):     # the buds, still green at the tip, rosy below
        side, rosy = (1 if i % 2 == 0 else -1), i < 3
        rows = (("43 ", "332", " 2 ") if i < 2 else ("43", "32") if i < 4 else ("3",))
        x0 = cx + 1 if side > 0 else cx - len(rows[0])
        figures.put(m.a, 16 + x0, y, rows, figures.ROSY if rosy else STALK, mirror=side < 0)
    pink = ['#4a1038', '#7e2262', '#b2408c', '#d86cb0', '#f0a4d4', '#fbe0f0']
    petal_sprite(m.a, 28, 0, 5, 7, pink, flare=0.85, spots=[(2, 5), (1, 3), (3, 4)])
    m.add(ring([0, 16, 16, 48], 4, 0.55, 0.42, 25, start=0), 'foliage')
    for k in range(2):
        a0 = 0.4 + k * math.pi / 2
        m.add({'p': [[-math.cos(a0) * 6 / 32, 0, -math.sin(a0) * 6 / 32], [math.cos(a0) * 6 / 32, 0, math.sin(a0) * 6 / 32],
                     [math.cos(a0) * 6 / 32, H / 32, math.sin(a0) * 6 / 32], [-math.cos(a0) * 6 / 32, H / 32, -math.sin(a0) * 6 / 32]],
               'uv': [16, 0, 28, H]})      # painted: a tint would brown its buds
    for i in range(5):       # tubular bells hanging out and down around the spike, smaller higher up
        h = (30 - i * 4.5) / 32; a0 = i * 2.2; size = 1 - i * 0.1
        c = [math.cos(a0) * 1.5 / 32, h, math.sin(a0) * 1.5 / 32]
        m.add(ring_at(c, [28, 0, 33, 7], 3, 7 / 32 * size, 4 / 32 * size, -30, start=math.degrees(a0) - 60, out=1 / 32))
    return m

def sunflower3d():
    m = sunflower()
    # a green back to the big head, a hair behind it: the head reads as a disc with a thickness
    a = m.a
    for y in range(20):
        for x in range(20):
            dx, dy = x - 9.5, y - 9.5
            if dx * dx + dy * dy <= 7.4 * 7.4 and a.px[48 + x, y][3] == 0 or (dx * dx + dy * dy <= 7.4 * 7.4):
                pass
    back = [(x, y) for y in range(14) for x in range(14) if (x - 6.5) ** 2 + (y - 6.5) ** 2 <= 42]
    w0 = a.w
    a2 = Atlas(w0 + 14, a.h); a2.im.paste(a.im, (0, 0)); a2.px = a2.im.load()
    for (x, y) in back:
        a2.put(w0 + x, y, paint('#2e4a22', '#6a8a3a', 0.4 + 0.3 * (1 - y / 13) + ((x + y) % 3 == 0) * 0.08, 8))
    m.a = a2
    m.add(tilted_quad([0.04 - 0.02, 1.71, 0.0], 14 / 32, 70, 0.0, [w0, 0, w0 + 14, 14]))
    return m


# ---- desert ------------------------------------------------------------------------------------------
CACTUS = ('#1e4630', '#6aa064', '#9cc48a')      # blue-green, painted (succulents are never tinted)
SPINE = '#f0e6c8'

def ribbed(a, x0, y0, w, h, nz, ribs=3, spines=True, ramp=CACTUS):
    """Cactus skin seen from the side: soft vertical ribs (lit crest, shaded groove) and sparse,
    staggered spine tufts only slightly lighter than the skin (no grid of bright dots)."""
    skin = P.tones(ramp)
    for x in range(w):
        rib = x * ribs // w
        first, last = -(-rib * w // ribs), -(-(rib + 1) * w // ribs) - 1      # the columns of this rib
        for y in range(h):
            k = 3.6 - 1.4 * x / w - 0.9 * y / h
            if x == first: k += 0.9                                         # lit where it rises
            if x == last: k -= 1.9                                          # and the groove after it
            a.put(x0 + x, y0 + y, P.tone(skin, k))
            if spines and x == (first + last) // 2 and (y + rib * 3) % 6 == 1:
                a.put(x0 + x, y0 + y, hex2(SPINE) + (255,))
                if y + 1 < h: a.put(x0 + x, y0 + y + 1, P.tone(skin, k - 1.6))

def prickly_pear():
    m = Model('prickly_pear', 12 + 7 + 3, budget=32); nz = Noise(2001, 2.0)
    skin = P.tones(CACTUS)
    for y in range(14):           # an oval pad, its edge lit on one side: areoles in a lattice, each with a spine and its shade
        for x in range(12):
            dx, dy = (x - 5.5) / 5.7, (y - 6.5) / 6.9
            d = dx * dx + dy * dy
            if d > 1: continue
            k = 3.0 - 1.2 * dx - 0.8 * dy
            if d > 0.74: k += 0.9 if dx + dy < 0 else -1.0
            m.a.put(x, y, P.tone(skin, k))
    for (x, y) in ((5, 1), (2, 4), (8, 4), (5, 6), (2, 9), (8, 9), (5, 11)):
        m.a.put(x, y, hex2(SPINE) + (255,)); m.a.put(x + 1, y + 1, P.tone(skin, 0.6)); m.a.put(x + 1, y, hex2('#c8b47c') + (255,))
    figures.put(m.a, 12, 0, figures.CACTUS_FLOWER, figures.GOLD, figures.BUD)
    figures.put(m.a, 19, 0, figures.PRICKLY_FRUIT, figures.ROSY)
    def pad(c, h, w, yaw, tilt):
        ox, oz = math.cos(yaw), math.sin(yaw); t = math.radians(tilt)
        up = (math.sin(t) * -oz * 0 + 0, math.cos(t), 0)
        dx, dz = -oz * w / 2, ox * w / 2
        top = [c[0] + math.sin(t) * ox * h, c[1] + math.cos(t) * h, c[2] + math.sin(t) * oz * h]
        return {'p': [[c[0] - dx, c[1], c[2] - dz], [c[0] + dx, c[1], c[2] + dz], [top[0] + dx, top[1], top[2] + dz], [top[0] - dx, top[1], top[2] - dz]], 'uv': [0, 0, 12, 14]}
    pads = [pad([0, 0, 0], 0.44, 0.38, 0.3, 5), pad([0.02, 0, 0.0], 0.4, 0.35, 1.9, -8),
            pad([0.1, 0.38, 0.02], 0.36, 0.32, 0.5, 30), pad([-0.08, 0.36, 0.0], 0.34, 0.3, 2.2, -28),
            pad([0.02, 0.62, 0.06], 0.3, 0.27, 1.2, 12)]
    m.add(pads)
    m.add(tilted_quad([0.2, 0.74, 0.04], 7 / 32, 35, 0.5, [12, 0, 19, 7]))
    m.add(crossed([0.014, 0.645, -0.128], 3 / 32, 3 / 32, 0.4, [19, 0, 22, 3]))
    return m

def barrel_cactus():
    m = Model('barrel_cactus', 10 + 10 + 6, budget=32); nz = Noise(2011, 2.0)
    ribbed(m.a, 0, 0, 10, 10, nz, ribs=4)
    skin = P.tones(CACTUS)
    for y in range(10):           # its top: ribs that meet in the middle, a spine on each
        for x in range(10):
            dx, dy = x - 4.5, y - 4.5; r = math.hypot(dx, dy)
            way = (math.atan2(dy, dx) / (2 * math.pi) * 8) % 1
            k = 4.0 - 0.15 * (dx + dy) - (1.7 if way > 0.72 else 0) + (0.6 if way < 0.25 else 0)
            m.a.put(10 + x, y, hex2(SPINE) + (255,) if 0.3 < way < 0.55 and 3.2 < r < 4.9 else P.tone(skin, k))
    figures.put(m.a, 20, 0, figures.CROWN, figures.FLAME, figures.GOLD)
    m.add_box([-5 / 32, 0, -5 / 32], [5 / 32, 10 / 32, 5 / 32], [0, 0, 10, 10], [10, 0, 20, 10])
    m.add(tilted_quad([0, 10.3 / 32, 0], 6 / 32, 0, 0, [20, 0, 26, 6]))
    m.add(crossed([0, 10 / 32, 0], 6 / 32, 2 / 32, 0.4, [20, 2, 26, 4]))
    return m

def saguaro():
    m = Model('saguaro', 8 + 8 + 5 + 5 + 6, budget=48, h=48); nz = Noise(2021, 2.0)
    ribbed(m.a, 0, 0, 8, 48, nz, ribs=4)                       # trunk side, 1.5 blocks tall
    for y in range(8):
        for x in range(8):
            m.a.put(8 + x, y, paint(*CACTUS[:2], 0.6 - math.hypot(x - 3.5, y - 3.5) * 0.06, 10))
    ribbed(m.a, 16, 0, 5, 16, Noise(2022, 2.0), ribs=2)        # arm sides
    for y in range(5):
        for x in range(5):
            m.a.put(21 + x, y, paint(*CACTUS[:2], 0.6 - math.hypot(x - 2, y - 2) * 0.08, 10))
    def bloom(dx, dy, r, ang):
        if r > 2.6: return None
        return hex2('#e8c040') + (255,) if r < 0.9 else paint('#c8c0b0', '#fffcf4', 0.75 - dy * 0.06, 8)
    radial_sprite(m.a, 26, 0, 6, bloom)
    m.add_box([-4 / 32, 0, -4 / 32], [4 / 32, 48 / 32, 4 / 32], [0, 0, 8, 48], [8, 0, 16, 8])
    # one arm: a short horizontal stub, then rising
    m.add_box([4 / 32, 20 / 32, -2.5 / 32], [9 / 32, 25 / 32, 2.5 / 32], [16, 0, 21, 5], [21, 0, 26, 5])
    m.add_box([9 / 32, 20 / 32, -2.5 / 32], [14 / 32, 36 / 32, 2.5 / 32], [16, 0, 21, 16], [21, 0, 26, 5])
    m.add(tilted_quad([0, 48.2 / 32, 0], 6 / 32, 0, 0, [26, 0, 32, 6]))
    return m

AGAVE = ('#274a4e', '#93b8ac', '#d4e4c8')
def agave():
    m = Model('agave', 8 + 8, budget=32); nz = Noise(2031, 2.0)
    flesh = P.tones(AGAVE)
    for s_ in range(2):
        for up in range(28):          # thick pointed leaf, hollow in its middle, teeth along its pale edges, a dark spine at its end
            t = up / 27
            wide = max(1, int(round(6.4 * min(1, 0.8 + t) * (1 - max(0, t - 0.2) ** 1.6 * 1.25))))
            left = (8 - wide) // 2
            tooth = up % 4 == 2 * s_ and 0.08 < t < 0.82
            for x in range(left - tooth, left + wide + tooth):
                dx = x - 3.5
                k = 2.3 + 1.7 * t - 0.26 * dx - (0.9 if wide > 3 and abs(dx) < 1 else 0)
                if x == left: k = 4.5 + t
                elif x == left + wide - 1: k = 1.6 + t
                color = P.tone(flesh, k)
                if t > 0.9 or x < left or x >= left + wide: color = hex2('#4a2c1c' if x >= left + wide - 1 or t > 0.9 else '#7c5236') + (255,)
                m.a.put(8 * s_ + x, 27 - up, color)
    m.add(ring([0, 0, 8, 28], 6, 0.62, 0.26, 38, start=0))
    m.add(ring([8, 0, 16, 28], 5, 0.55, 0.24, 64, start=36))
    return m

def aloe_vera():
    m = Model('aloe_vera', 6 + 12, budget=32); nz = Noise(2041, 2.0)
    flesh = P.tones(('#24503a', '#86b070', '#c4d89a'))
    for up in range(24):             # fleshy leaf, hollow in its middle: pale toothed edges, and pale specks in rows
        t = up / 23
        wide = max(1, int(round(6 * (1 - t ** 1.9) + 0.4)))
        left = (6 - wide) // 2
        for x in range(left, left + wide):
            k = 1.7 + 1.9 * t + (0.4 if x < 3 else -0.3)
            if wide > 2 and x in (left, left + wide - 1):
                k = (4.4 if x == left else 3.0) + (1.2 if up % 3 == 1 else 0)
            elif wide > 3 and up % 5 == 2 + 2 * (x % 2) and t > 0.1:
                k += 2.2
            m.a.put(x, 23 - up, P.tone(flesh, k))
    raceme(m.a, 6, 0, 12, 26, 7, figures.ALOE_BELL, figures.FLAME, low=0.4)
    m.add(ring([0, 0, 6, 24], 7, 0.48, 0.19, 52, start=10))
    m.add(crossed([0.02, 0.2, 0.0], 12 / 32, 26 / 32, 0.6, [6, 0, 18, 26]))
    return m

def yucca():
    m = Model('yucca', 32 + 14, budget=32); nz = Noise(2051, 2.0)
    box = (0, 0, 32, 32)
    stiff = ('#2c5040', '#a4c094', '#e0e6b4')
    order = sorted(range(15), key=lambda i: (i % 2 == 0, abs(i - 7) < 4))      # those behind first, darker
    for i in order:                  # stiff leaves that spread like a fan from one point, each with its light and its dark edge
        ang = math.radians(16 + i * 148 / 14); ln = (18 if i % 2 else 15) - abs(i - 7) * 0.3
        near, ramp_ = i % 2 == 0, P.tones(stiff)
        for k in range(int(ln * 2)):
            t = k / (ln * 2 - 1); x, y = 15.5 + math.cos(ang) * k / 2, 31 - math.sin(ang) * k / 2
            own = 1.2 + 2.8 * t + (0.9 if near else -0.3)
            if t < 0.72:
                sx, sy = (0, 1) if abs(math.cos(ang)) > 0.7 else (1, 0)
                m.a.put(x + sx, y + sy, P.tone(ramp_, own - 1.5), box)
            m.a.put(x, y, P.tone(ramp_, own + 0.4), box)
    raceme(m.a, 32, 0, 14, 30, 6, figures.YUCCA_BELL, figures.CREAM, low=0.3)
    leaves = panels(3, 1.0)
    for q in leaves: q['uv'] = [0, 0, 32, 32]      # one leaf fan, shown from three angles
    m.add(leaves)
    m.add({'p': [[-7 / 32, 0.45, 0], [7 / 32, 0.45, 0], [7 / 32, 0.45 + 30 / 32, 0], [-7 / 32, 0.45 + 30 / 32, 0]], 'uv': [32, 0, 46, 30]})
    m.add({'p': [[0, 0.45, -7 / 32], [0, 0.45, 7 / 32], [0, 0.45 + 30 / 32, 7 / 32], [0, 0.45 + 30 / 32, -7 / 32]], 'uv': [32, 0, 46, 30]})
    return m

def ocotillo():
    H = 64; m = Model('ocotillo', 96, budget=32, h=H); nz = Noise(2061, 2.0)
    for p in range(3):               # long spiny canes fanning out, scarlet flower tips
        r = random.Random(2061 + p); box = (p * 32, 0, p * 32 + 32, H)
        for i in range(5):
            x0 = 16 + r.uniform(-2, 2); h = r.randint(44, 62); b = (i - 2) * 4.5 + r.uniform(-1.5, 1.5)
            for k in range(h + 1):
                t = k / h; x = x0 + b * t
                col = paint('#4a4436', '#8a8270', 0.35 + 0.3 * t, 8)
                if t > 0.93: col = paint('#b02414', '#ff6a30', 0.4 + (t - 0.93) * 8, 8)
                elif k % 5 == 0: col = hex2('#5a7a3a') + (255,)     # tiny leaves after rain
                m.a.put(p * 32 + x, H - 1 - k, col, box)
    m.add(panels(3, 2.0))
    return m

def tumbleweed():
    m = Model('tumbleweed', 32, budget=32); nz = Noise(2071, 2.0)
    r = random.Random(2071)
    dry, count = P.tones(('#4a3520', '#c8a468', '#f0d8a0')), 64
    for i in range(count):           # a tangled ball of dry twigs: dark ones behind, pale ones before, those of its edge bent around it, the others every way
        depth, a0, turn = i / count, r.uniform(0, 6.28), r.choice((-1, 1)) * r.uniform(0.9, 2.0)
        rim = i % 3 == 0
        rad = r.uniform(9.5, 13) if rim else r.uniform(4.5, 10)
        off = 2.5 if rim else 7
        cx, cy = r.uniform(-off, off), r.uniform(-off, off)
        for k in range(36):
            ang = a0 + turn * k / 35
            x, y = cx + math.cos(ang) * rad, cy + math.sin(ang) * rad * 0.95
            if math.hypot(x, y) > 13.6: continue
            m.a.put(16 + x, 16.5 + y, P.tone(dry, 0.4 + 3.4 * depth + 1.6 * (0.5 - y / 32) + (i % 4) * 0.45))
    for k in range(3):
        a0 = k * math.pi / 3
        dx, dz = math.cos(a0) * 0.42, math.sin(a0) * 0.42
        m.add({'p': [[-dx, 0, -dz], [dx, 0, dz], [dx, 0.84, dz], [-dx, 0.84, -dz]], 'uv': [0, 0, 32, 32]})
    return m

def desert_marigold():
    m = Model('desert_marigold', 96 + 12 + 18); nz = Noise(2081, 2.5)
    SILVER = ('#4c5a48', '#b6c2a6')
    for p in range(3):               # silvery woolly mound, a few bare stems
        r = random.Random(2081 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(16):
            x0 = 16 + r.uniform(-7, 7); h = r.randint(3, 8)
            blade(m.a, box, p * 32 + x0, 31, h, (x0 - 16) * 0.6, 2.0, nz, lo=0.25, hi=0.85, dark=SILVER[0], light=SILVER[1])
    heads = []
    global G_STEM, STEM_TINT
    grey_stem, G_STEM = G_STEM, SILVER          # its stems are silvery too: the whole plant is painted
    STEM_TINT = None
    for p in range(3):
        r = random.Random(2090 + p)
        for (x, y) in stems(m, p, r, [(-1) ** p * 6], [r.randint(12, 17)], nz):
            heads.append((panel_point(p, x, y), r))
    G_STEM = grey_stem; STEM_TINT = 'foliage'
    P.frond_sprite(m.a, 96, 0, 12, 20, Noise(2082, 2.0), seed=7)
    figures.put(m.a, 108, 0, figures.MARIGOLD, figures.GOLD, figures.RUST[1:]); figures.put(m.a, 117, 0, figures.turned(figures.MARIGOLD), figures.GOLD, figures.RUST[1:])
    m.add(panels(3, 1.0))
    for k, (c, r) in enumerate(heads):
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 9 / 32, r.uniform(20, 40), yaw_of(c, r), [108 + 9 * (k % 2), 0, 117 + 9 * (k % 2), 9]))
    return m


# ---- taiga and tundra --------------------------------------------------------------------------------
def berry_sprite(a, x0, y0, colours):
    """A round berry, 3 x 3, with a highlight and a darker bottom."""
    pat = [".1.", "120", ".0."]
    for y, row in enumerate(pat):
        for x, ch in enumerate(row):
            if ch != '.': a.put(x0 + x, y0 + y, hex2(colours[int(ch)]) + (255,))

def shrublet(m, seed, n_twigs, h_range, leaf_every=2, twig=('#3e3224', '#6e5a40')):
    """Low woody twigs splaying from the base on the three panels, small oval grey leaves along
    them (tinted with the foliage). Returns twig tip points per panel (x_local, y)."""
    nz = Noise(seed, 2.5); tips = []
    for p in range(3):
        r = random.Random(seed + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(n_twigs):
            lean = r.uniform(-1, 1); x0 = 16 + lean * 2; h = r.randint(*h_range); b = lean * 8
            for k in range(h + 1):
                t = k / h; x = x0 + b * t ** 1.3
                m.a.put(p * 32 + x, 31 - k, paint(*twig, 0.35 + 0.3 * t, 6), box)
                if k > 2 and k % leaf_every == 0:
                    side = 1 if (k // leaf_every) % 2 else -1
                    for j in (1, 2):
                        f = 0.3 + 0.45 * t + (0.1 if j == 1 else 0) + nz(x + side * j, k) * 0.06
                        m.a.put(p * 32 + x + side * j, 31 - k, paint(G_LEAF[0], G_LEAF[1], f, 10), box)
                        m.a.put(p * 32 + x + side * j, 31 - k - 1 + (j - 1), paint(G_LEAF[0], G_LEAF[1], f + 0.08, 10), box)
            tips.append((p, x0 + b, 31 - h))
    return tips

def bilberry():
    m = Model('bilberry', 96 + 3); r = random.Random(3001)
    tips = shrublet(m, 3001, 6, (9, 17))
    berry_sprite(m.a, 96, 0, ['#1a1e48', '#4a5a9a', '#8a9ad0'])
    m.add(panels(3, 1.0), 'foliage')
    for (p, x, y) in r.sample(tips, 4):
        c = panel_point(p, x, y + 4)
        m.add(crossed(c, 3 / 32, 3 / 32, r.uniform(0, 3), [96, 0, 99, 3]))
    return m

def lingonberry():
    m = Model('lingonberry', 96 + 3); r = random.Random(3011)
    tips = shrublet(m, 3011, 5, (6, 12), leaf_every=2)
    berry_sprite(m.a, 96, 0, ['#5a0a10', '#c8202a', '#f2706a'])
    m.add(panels(3, 1.0), 'foliage')
    for (p, x, y) in r.sample(tips, 5):
        c = panel_point(p, x, y + 2)
        m.add(crossed(c, 3 / 32, 3 / 32, r.uniform(0, 3), [96, 0, 99, 3]))
    return m

def fireweed():
    H = 48; m = Model('fireweed', 8 + 8, budget=32, h=H); nz = Noise(3021, 2.0)
    strap_leaf(m.a, 0, 0, 6, 28, G_LEAF)
    # a tall stem, the lower part bare with narrow leaves, a magenta spike of open flowers,
    # buds at the tip: painted on one spike sprite shown from two sides
    for y in range(H - 1, 1, -1):
        t = (H - 1 - y) / (H - 1)
        m.a.put(8 + 3, y, STALK[2 + (t > 0.2) + (t > 0.35)] + (255,) if t < 0.45 else hex2('#7c2a4c' if y % 4 else '#a8406a') + (255,))   # painted: the spike is never tinted
    for i, y in enumerate(range(25, 9, -2)):     # the flowers, four petals each, on both sides in turn
        figures.put(m.a, 8 + (4 if i % 2 else 0), y - 1, figures.FIREWEED_FLOWER, figures.ROSY)
    for i, y in enumerate(range(9, 1, -2)):      # the buds, darker and smaller
        figures.put(m.a, 8 + (4 if i % 2 else 2 - (i < 2)), y, (("32",) if i < 2 else ("2",)), figures.ROSY, mirror=i % 2 == 0)
    m.add(ring([0, 0, 6, 28], 4, 0.55, 0.18, 62, start=10), 'foliage')
    for k in range(2):
        a0 = 0.3 + k * math.pi / 2; dx, dz = math.cos(a0) * 4 / 32, math.sin(a0) * 4 / 32
        m.add({'p': [[-dx, 0, -dz], [dx, 0, dz], [dx, H / 32, dz], [-dx, H / 32, -dz]], 'uv': [8, 0, 16, H]})
    return m

def horsetail():
    m = Model('horsetail', 96); nz = Noise(3031, 2.0)
    for p in range(3):           # jointed stems with whorls of thin branches, dark collars at the joints
        r = random.Random(3031 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for s_ in range(3):
            x0 = 16 + (s_ - 1) * 7 + r.uniform(-1, 1); h = r.randint(20, 29)
            for k in range(h + 1):
                t = k / h
                joint = k % 5 == 0 and k > 0
                m.a.put(p * 32 + x0, 31 - k, paint(*G_STEM, (0.15 if joint else 0.35) + 0.4 * t, 9), box)
                if joint and t < 0.92:
                    ln = int(5 * (1 - t) + 1)
                    for side in (-1, 1):
                        for j in range(1, ln + 1):
                            m.a.put(p * 32 + x0 + side * j, 31 - k + j // 2, paint(G_LEAF[0], G_LEAF[1], 0.4 + 0.3 * t, 9), box)
    m.add(panels(3, 1.0), 'foliage')
    return m

def cotton_grass():
    m = Model('cotton_grass', 96 + 6); nz = Noise(3041, 2.0)
    tall_blades(m, 32, 8, 3041, (8, 16), (1.4, 2.0), bend=5)
    def tuft(dx, dy, r, ang):
        if r > 2.9: return None
        k = (ang / (2 * math.pi) * 9) % 1
        if r > 2.1 and 0.35 < k < 0.65: return None
        return paint('#a8aca8', '#ffffff', 0.85 - dy * 0.08 - r * 0.05, 8)
    radial_sprite(m.a, 96, 0, 6, tuft)
    m.add(panels(3, 1.0), 'grass')
    r = random.Random(3042)
    for i in range(3):           # cottony heads on thin stalks
        a0 = i * 1.6 + r.uniform(-0.3, 0.3); rad = r.uniform(0.05, 0.2); h = r.uniform(0.6, 0.85)
        base = [math.cos(a0) * rad * 0.4, 0.0, math.sin(a0) * rad * 0.4]; top = [math.cos(a0) * rad, h, math.sin(a0) * rad]
        m.add(stem_quads(m, base, top, width=1 / 32), 'grass')
        m.add(crossed([top[0], top[1] - 1 / 32, top[2]], 6 / 32, 6 / 32, r.uniform(0, 3), [96, 0, 102, 6]))
    return m

def arctic_poppy():
    m = Model('arctic_poppy', 96 + 16 + 5 + 3); nz = Noise(3051, 2.5)
    heads = head_points([1, 0, 1], (8, 14), 4, m, 3051, nz)
    leaf_sprite(m.a, 96, 0, 16, 20, G_LEAF, Noise(3052, 2.4), serrate=True)
    yel = ['#9a6a10', '#cf9a18', '#f0c62c', '#fbe158', '#fff6b4']
    petal_sprite(m.a, 112, 0, 5, 6, yel, flare=0.7)
    figures.put(m.a, 117, 0, ("ded", "ebd", "dcd"), (), (figures.GOLD[1], figures.BUD[2], *figures.GOLD[2:]))
    m.add(ring([96, 0, 112, 20], 4, 0.32, 0.3, 25, start=10), 'foliage')
    for (c, r) in heads:
        m.add(ring_at([c[0], c[1] - 0.02, c[2]], [112, 0, 117, 6], 3, 6 / 32, 6 / 32, 45, start=r.uniform(0, 90), out=0.5 / 32))
        m.add(tilted_quad([c[0], c[1] + 1.5 / 32, c[2]], 3 / 32, 0, 0, [117, 0, 120, 3]))
    return m

def mountain_avens():
    m = Model('mountain_avens', 96 + 10 + 9); nz = Noise(3061, 2.5)
    heads = head_points([1, 1, 0], (6, 10), 4, m, 3061, nz)
    lobed_leaf(m.a, 96, 0, 10, 14, G_LEAF, every=3, deep=0.3)
    figures.put(m.a, 106, 0, figures.AVENS, figures.WHITE, figures.GOLD)
    r = random.Random(3062)
    leaves = []
    for i in range(5):
        a0 = i * 1.26 + r.uniform(-0.3, 0.3)
        leaves.append(tilted_quad([math.cos(a0) * 0.15, 0.05, math.sin(a0) * 0.15], 10 / 32, r.uniform(5, 20), a0, [96, 0, 106, 14]))
    m.add(leaves, 'foliage')
    for (c, rr) in heads:
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 9 / 32, rr.uniform(10, 30), yaw_of(c, rr), [106, 0, 115, 9]))
    return m

def purple_saxifrage():
    m = Model('purple_saxifrage', 14); nz = Noise(3071, 2.0)
    cushion = P.tones(('#22402e', '#7da86c', '#b4cc8a'))
    for y in range(14):           # a cushion seen from above: close rosettes, each with its light and its shade
        for x in range(14):
            dx, dy = x - 6.5, y - 6.5
            if dx * dx + dy * dy > 44: continue
            inside = (x + (y // 3) % 2) % 3 + y % 3        # 0 at the high left of a rosette, 4 at its low right
            m.a.put(x, y, P.tone(cushion, 3.9 - 0.75 * inside - dy * 0.07 - (0.9 if dx * dx + dy * dy > 32 else 0)))
    for (x, y) in ((4, 0), (8, 1), (1, 3), (5, 4), (10, 4), (7, 7), (2, 7), (11, 8), (4, 10), (8, 11)):      # the stars that cover it
        figures.put(m.a, x, y, figures.SAXIFRAGE, ('#4f1450', '#842a84', '#b548b2', '#d870d0', '#f2a6e6', '#ffdcf8'), figures.GOLD[2:])
    r = random.Random(3072)
    qs = []
    for i in range(4):
        a0 = i * 1.57 + r.uniform(-0.3, 0.3)
        qs.append(tilted_quad([math.cos(a0) * 0.14, 0.04 + r.uniform(0, 0.04), math.sin(a0) * 0.14], 14 / 32, r.uniform(8, 25), a0, [0, 0, 14, 14]))
    m.add(qs)
    return m


# ---- real bushes: a dense rounded mass of leaf clusters on a dome, plus a filled core ------------------
def leaf_cluster_sprite(a, x0, y0, n, seed, leaf_len=3.2, density=34, berry=None, berry_every=0, flower=None,
                        leaf_w=1.1, dark=0.0, ramp=None, spiky=False, gloss=False):
    """A clump of small overlapping leaves (grey, tinted), denser and darker towards the middle,
    a ragged round outline with a few gaps; optional berries or flowers painted on top."""
    r = random.Random(seed); nz = Noise(seed, 2.0); c = (n - 1) / 2
    leaves = []
    for i in range(density):
        ang = r.uniform(0, 6.28); rad = (n / 2 - 1.5) * math.sqrt(r.random())
        leaves.append((c + math.cos(ang) * rad, c + math.sin(ang) * rad, r.uniform(0, 6.28), rad))
    leaves.sort(key=lambda l: l[1])                    # upper leaves first, lower ones overlap them
    tones = P.tones(ramp or G_LEAF)
    for i, (lx, ly, la, rad) in enumerate(leaves):
        dx, dy = math.cos(la), math.sin(la)
        span = int(math.ceil(leaf_w + 0.5))
        own = 1.3 + 2.6 * (1 - ly / n) - 0.8 * rad / (n / 2) + (i % 3) * 0.75 - dark * 6     # each leaf its own, to be told from the next
        for k in range(int(leaf_len * 2) + 1):
            t = k / (leaf_len * 2)
            w = leaf_w * math.sin(math.pi * min(1, t * 1.1))
            if spiky and k % 2 == 0: w += 0.6
            for s_ in range(-span, span + 1):
                if abs(s_) > w + 0.3: continue
                px, py = lx + dx * t * leaf_len - dy * s_ * 0.6, ly + dy * t * leaf_len + dx * s_ * 0.6
                lit = -dx * s_ if abs(dx) > 0.3 else dy * s_      # the side of the leaf that looks up
                a.put(x0 + px, y0 + py, P.tone(tones, own + 0.8 * t + (0.7 if lit > 0 else -0.7 if lit < 0 else 0) + (1.2 if gloss and s_ == -1 and 0.3 < t < 0.6 else 0)))
    for i in range(berry_every):           # round berries, 3 x 3 with a highlight
        bx, by = r.uniform(2, n - 5), r.uniform(3, n - 4)
        for (ox, oy, ci) in ((1, 0, 1), (0, 1, 1), (1, 1, 2), (2, 1, 1), (1, 2, 0), (0, 2, 0), (2, 2, 0), (2, 0, 1)):
            a.put(x0 + bx + ox, y0 + by + oy, hex2(berry[ci]) + (255,))
    for i in range(len(flower or []) and 16):   # bell clusters along the twig tips
        fx, fy = r.uniform(2, n - 3), r.uniform(1, n * 0.7)
        for (ox, oy, ci) in ((0, 0, 1), (1, 0, 1), (0, 1, 0), (1, 1, 1), (0, 2, 0)):
            a.put(x0 + fx + ox, y0 + fy + oy, hex2(flower[ci]) + (255,))

def dome_bush(m, uv_outer, uv_inner, radius, height, n_outer, n_inner, size_outer, size_inner, seed, tint='foliage'):
    """Leaf clusters facing outwards over a dome (rings at two heights) and crossed clusters in
    the core: a closed, rounded volume from every angle."""
    r = random.Random(seed); qs = []
    rings = [(0.35, 0.55, n_outer // 2), (0.75, 0.28, n_outer - n_outer // 2)]
    for (hf, tilt, n) in rings:
        for i in range(n):
            yaw = i * 2 * math.pi / n + r.uniform(-0.25, 0.25) + hf * 1.7
            c = [math.cos(yaw) * radius * (1.05 - hf * 0.45), height * hf, math.sin(yaw) * radius * (1.05 - hf * 0.45)]
            qs.append(tilted_quad(c, size_outer, 90 - tilt * 90, yaw, uv_outer))
    qs.append(tilted_quad([0, height * 0.98, 0], size_outer * 0.95, 4, r.uniform(0, 6.28), uv_outer))   # the crown
    for i in range(n_inner):
        yaw = i * math.pi / n_inner + r.uniform(0, 0.3)
        dx, dz = math.cos(yaw) * size_inner / 2, math.sin(yaw) * size_inner / 2
        y0, y1 = 0.0, height * 0.95
        qs.append({'p': [[-dx, y0, -dz], [dx, y0, dz], [dx, y1, dz], [-dx, y1, -dz]], 'uv': uv_inner})
    m.add(qs, tint)

def accent_sprite(a, x0, y0, n, seed, kind, colours, count):
    """Berries or flower clusters alone on a transparent sprite (painted, never tinted): placed on
    the bush's surface as separate quads, so the foliage under them keeps its biome tint."""
    r = random.Random(seed)
    for i in range(count):
        bx, by = r.uniform(0, n - 3), r.uniform(0, n - 3)
        if kind == 'berry':
            pat = ((1, 0, 1), (0, 1, 1), (1, 1, 2), (2, 1, 1), (1, 2, 0), (0, 2, 0), (2, 2, 0), (2, 0, 1))
        elif kind == 'nut':     # a hazelnut in its frilly green husk
            pat = ((0, 0, 3), (1, 0, 3), (2, 0, 3), (0, 1, 1), (1, 1, 2), (2, 1, 1), (0, 2, 0), (1, 2, 1), (2, 2, 0))
        elif kind == 'umbel':   # a flat cluster of tiny fruits or flowers
            pat = tuple((x, y, (x + y) % 3) for x in range(4) for y in range(2) if not (y == 1 and x in (0, 3)))
        elif kind == 'flower5': # a five-petal flower seen from the front
            pat = ((1, 0, 1), (0, 1, 1), (1, 1, 2), (2, 1, 1), (0, 2, 0), (2, 2, 0), (1, 2, 1), (3, 1, 0))
        else:   # a little bell cluster
            pat = ((0, 0, 1), (1, 0, 2), (0, 1, 1), (1, 1, 1), (0, 2, 0), (1, 2, 0))
        for (ox, oy, ci) in pat:
            if ci >= len(colours): continue
            a.put(x0 + bx + ox, y0 + by + oy, hex2(colours[ci]) + (255,))

def place_accents(m, uv, radius, height, count, size, seed):
    """Accent quads just outside the dome, facing outwards, mostly on its upper half."""
    r = random.Random(seed); qs = []
    for i in range(count):
        yaw = i * 2 * math.pi / count + r.uniform(-0.3, 0.3); hf = r.uniform(0.45, 0.95)
        rad = radius * (1.12 - hf * 0.45)
        qs.append(tilted_quad([math.cos(yaw) * rad, height * hf, math.sin(yaw) * rad], size, 90 - (0.55 - hf * 0.35) * 90, yaw, uv))
    m.add(qs)

def bush_mass_sprite(a, x0, y0, w, h, seed, leaf=(4, 3), density=1.0, top_view=False):
    """A dense, almost opaque mass of leaves (grey, tinted) with a rounded ragged silhouette, the
    Hytale bush look: a few dark twigs behind, then overlapping oval leaves drawn back to front,
    each lit on top and shaded underneath; the mass is lighter at the top, darker at the base."""
    r = random.Random(seed); nz = Noise(seed, 2.5)
    cx, cy = (w - 1) / 2, (h - 1) / 2 if top_view else h * 0.55
    rx, ry = w / 2 - 1.2, (h / 2 - 1.2) if top_view else h * 0.45
    if not top_view:              # twigs from the foot, seen in the gaps
        for i in range(5):
            ang = math.radians(r.uniform(55, 125)); ln = r.uniform(h * 0.4, h * 0.8)
            for k in range(int(ln)):
                a.put(x0 + cx + math.cos(ang) * k * 0.8, y0 + h - 1 - math.sin(ang) * k, paint('#3a3a3a', '#6a6a6a', 0.4, 6))
    leaves = []
    n = int(w * h * 0.32 * density)
    for i in range(n):
        u, v = r.uniform(-1, 1), r.uniform(-1, 1)
        if u * u + v * v > 1.08: continue
        leaves.append((cx + u * rx, cy + v * ry, r.uniform(0, 3.14)))
    leaves.sort(key=lambda l: l[1])                    # top leaves first: lower ones overlap them
    lw, lh = leaf
    for (lx, ly, la) in leaves:
        ca, sa = math.cos(la), math.sin(la)
        hf = 1 - (ly - (cy - ry)) / (2 * ry)            # 1 at the top of the mass, 0 at the base
        for yy in range(-lh, lh + 1):
            for xx in range(-lw, lw + 1):
                u = (xx * ca + yy * sa) / lw; v = (-xx * sa + yy * ca) / (lh * 0.7)
                if u * u + v * v > 1: continue
                f = 0.3 + 0.42 * hf - yy * 0.06 - (0.1 if v > 0.3 else 0) + nz(lx + xx, ly + yy) * 0.06
                if abs(v) < 0.2 and abs(u) < 0.7: f -= 0.05   # midrib
                a.put(x0 + lx + xx, y0 + ly + yy, paint(G_LEAF[0], G_LEAF[1], f, 12))

def bush(m, side_uv, top_uv, width, height, accents=None, seed=0, base_grass=None):
    """Three crossed upright planes of leaf mass, a top plane, painted accents on the surface."""
    qs = []
    for i in range(3):
        a0 = math.radians(i * 60 + 15); dx, dz = math.cos(a0) * width / 2, math.sin(a0) * width / 2
        qs.append({'p': [[-dx, 0, -dz], [dx, 0, dz], [dx, height, dz], [-dx, height, -dz]], 'uv': side_uv})
    qs.append(tilted_quad([0, height * 0.82, 0], width * 0.82, 0, seed * 0.7, top_uv))
    m.add(qs, 'foliage')
    if base_grass:
        m.add(ring(base_grass, 3, 0.45, 0.22, 25, start=seed * 13), 'foliage')
    if accents:
        uv, count, size = accents; r = random.Random(seed); aq = []
        for i in range(count):
            yaw = i * 2 * math.pi / count + r.uniform(-0.3, 0.3); hf = r.uniform(0.35, 0.85)
            rad = width * 0.42 * math.sqrt(max(0.1, 1 - (2 * hf - 1) ** 2))
            aq.append(tilted_quad([math.cos(yaw) * rad, height * hf, math.sin(yaw) * rad], size, 80, yaw, uv))
        m.add(aq)

def bilberry_planes():
    m = Model('bilberry', 26 + 20 + 10, budget=32)
    bush_mass_sprite(m.a, 0, 0, 26, 20, 3001, leaf=(3, 2))
    bush_mass_sprite(m.a, 26, 0, 20, 20, 3002, leaf=(3, 2), top_view=True)
    accent_sprite(m.a, 46, 0, 10, 3003, 'berry', ['#1a1e48', '#4a5a9a', '#a8b8e8'], 4)
    bush(m, [0, 0, 26, 20], [26, 0, 46, 20], 26 / 32, 20 / 32, ([46, 0, 56, 10], 5, 9 / 32), seed=1)
    return m

def lingonberry_planes():
    m = Model('lingonberry', 22 + 16 + 9, budget=32)
    bush_mass_sprite(m.a, 0, 0, 22, 13, 3011, leaf=(2, 2), density=1.2)
    bush_mass_sprite(m.a, 22, 0, 16, 16, 3012, leaf=(2, 2), density=1.2, top_view=True)
    accent_sprite(m.a, 38, 0, 9, 3013, 'berry', ['#5a0a10', '#c8202a', '#f87a72'], 4)
    bush(m, [0, 0, 22, 13], [22, 0, 38, 16], 22 / 32, 13 / 32, ([38, 0, 47, 9], 5, 8 / 32), seed=2)
    return m

def heather_planes():
    m = Model('heather', 26 + 20 + 10, budget=32)
    bush_mass_sprite(m.a, 0, 0, 26, 16, 1041, leaf=(1, 2), density=1.6)
    bush_mass_sprite(m.a, 26, 0, 20, 20, 1042, leaf=(1, 2), density=1.6, top_view=True)
    accent_sprite(m.a, 46, 0, 10, 1043, 'bells', ['#8a3a82', '#d872c4', '#f6b2e6'], 6)
    bush(m, [0, 0, 26, 16], [26, 0, 46, 20], 26 / 32, 16 / 32, ([46, 0, 56, 10], 6, 9 / 32), seed=3)
    return m

def bilberry(berries=True):
    """Approved by the owner on 2026-12-12 ("tes buissons sont super"): a dome of leaf clusters.
    Berries are harvestable, so the bush has two states: with berries, and picked (the same
    bush without its berry quads: same foliage, same atlas)."""
    m = Model('bilberry' if berries else 'bilberry_picked', 24 + 24 + 10, budget=48)
    leaf_cluster_sprite(m.a, 0, 0, 24, 3001, density=48)
    leaf_cluster_sprite(m.a, 24, 0, 24, 3002, density=44)
    accent_sprite(m.a, 48, 0, 10, 3003, 'berry', ['#1a1e48', '#4a5a9a', '#a8b8e8'], 6)
    dome_bush(m, [0, 0, 24, 24], [24, 0, 48, 24], 0.3, 0.62, 10, 2, 20 / 32, 22 / 32, 3001)
    if berries:
        place_accents(m, [48, 0, 58, 10], 0.3, 0.62, 10, 9 / 32, 3004)
    return m

def lingonberry(berries=True):
    m = Model('lingonberry' if berries else 'lingonberry_picked', 20 + 20 + 9, budget=48)
    leaf_cluster_sprite(m.a, 0, 0, 20, 3011, leaf_len=2.6, density=44)
    leaf_cluster_sprite(m.a, 20, 0, 20, 3012, leaf_len=2.6, density=40)
    accent_sprite(m.a, 40, 0, 9, 3013, 'berry', ['#5a0a10', '#c8202a', '#f87a72'], 6)
    dome_bush(m, [0, 0, 20, 20], [20, 0, 40, 20], 0.26, 0.42, 8, 2, 16 / 32, 18 / 32, 3011)
    if berries:
        place_accents(m, [40, 0, 49, 9], 0.26, 0.42, 10, 8 / 32, 3014)
    return m

def bilberry_picked():
    return bilberry(berries=False)

def lingonberry_picked():
    return lingonberry(berries=False)

def heather():
    m = Model('heather', 22 + 22 + 10, budget=48)
    leaf_cluster_sprite(m.a, 0, 0, 22, 1041, leaf_len=1.8, density=80)
    leaf_cluster_sprite(m.a, 22, 0, 22, 1042, leaf_len=1.8, density=70)
    figures.put(m.a, 44, 0, figures.HEATHER, ('#4c1a50', '#7e3080', '#a94aa4', '#cf70c4', '#eca0de', '#ffd2f4'))
    dome_bush(m, [0, 0, 22, 22], [22, 0, 44, 22], 0.3, 0.46, 9, 2, 18 / 32, 20 / 32, 1041)
    place_accents(m, [44, 0, 54, 10], 0.3, 0.46, 8, 9 / 32, 1044)
    return m


# ---- swamp and coast ---------------------------------------------------------------------------------
class painted_stems:
    """`with painted_stems(ramp):` stems drawn inside get this colour and no tint (painted plants)."""
    def __init__(self, ramp): self.ramp = ramp
    def __enter__(self):
        global G_STEM, STEM_TINT
        self.saved = (G_STEM, STEM_TINT); G_STEM, STEM_TINT = self.ramp, None
    def __exit__(self, *exc):
        global G_STEM, STEM_TINT
        G_STEM, STEM_TINT = self.saved

def marsh_marigold():
    m = Model('marsh_marigold', 96 + 12 + 8); nz = Noise(4001, 2.5)
    heads = head_points([1, 1, 1], (9, 14), 5, m, 4001, nz)
    round_leaf(m.a, 96, 0, 12, G_LEAF)
    def cup(dx, dy, r, ang):
        if r > 3.8: return None
        if r < 1.1: return hex2('#9aa43a') + (255,)
        k = (ang / (2 * math.pi) * 5 + 0.1) % 1
        if r > 2.8 and (k < 0.14 or k > 0.86): return None
        f = 0.4 + 0.35 * (r / 3.8) - dx * 0.07 - dy * 0.09 + (0.3 if abs(dx + 1.2) < .6 and abs(dy + 1.2) < .6 else 0)
        return paint('#a07400', '#ffd21a', f, 10, '#fff1a0', r / 3.8)
    radial_sprite(m.a, 108, 0, 8, cup)
    r = random.Random(4002); leaves = []
    for i in range(5):
        a0 = i * 1.26 + r.uniform(-0.3, 0.3)
        leaves.append(tilted_quad([math.cos(a0) * 0.16, r.uniform(0.06, 0.16), math.sin(a0) * 0.16], 12 / 32, r.uniform(15, 35), a0, [96, 0, 108, 12]))
    m.add(leaves, 'foliage')
    for (c, rr) in heads:
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 8 / 32, rr.uniform(15, 35), yaw_of(c, rr), [108, 0, 116, 8]))
    return m

def purple_loosestrife():
    H = 48; m = Model('purple_loosestrife', 6 + 6, budget=32, h=H); nz = Noise(4011, 2.0)
    strap_leaf(m.a, 0, 0, 6, 24, G_LEAF)
    for y in range(22):           # spike of magenta whorls (painted), denser at the base, buds on top
        t = y / 21
        for x in range(6):
            dx = x - 2.5
            if abs(dx) > 2.6 * (0.45 + 0.55 * t): continue
            if (y % 3 == 2) and t > 0.3: continue
            col = paint('#5a1450', '#e85ac8', 0.35 + 0.45 * t - dx * 0.05 + nz(x * 3, y * 3) * 0.1, 10)
            if t < 0.15: col = hex2('#7a3a6a') + (255,)
            m.a.put(6 + x, y, col)
    m.add(ring([0, 0, 6, 24], 4, 0.5, 0.18, 60, start=10), 'foliage')
    r = random.Random(4012)
    for i in range(3):
        a0 = i * 2.1 + r.uniform(-0.3, 0.3); rad = r.uniform(0.04, 0.12); h = r.uniform(0.85, 1.05)
        top = [math.cos(a0) * rad, h, math.sin(a0) * rad]
        m.add(stem_quads(m, [top[0] * 0.3, 0, top[2] * 0.3], top), 'foliage')
        m.add(crossed([top[0], top[1] - 0.02, top[2]], 6 / 32, 22 / 32, r.uniform(0, 3), [6, 0, 12, 22]))
    return m

def sundew():
    m = Model('sundew', 8 + 5 + 4, budget=32); nz = Noise(4021, 2.0)
    for y in range(8):            # spoon leaf covered in red glandular hairs with dew glints
        t = (7 - y) / 7
        for x in range(8):
            dx = x - 3.5; dyc = y - 2.5
            inside = (dx * dx + dyc * dyc <= 9) if y < 6 else abs(dx) < 0.7
            if not inside: continue
            col = paint('#6a1410', '#e8503a', 0.45 + 0.3 * t + nz(x, y) * 0.1, 10)
            if y < 6 and (x * 3 + y * 5) % 9 == 0: col = paint('#e8503a', '#ffe8dc', 0.7, 6)   # sparse soft dew glints
            m.a.put(x, y, col)
    for y in range(5):
        m.a.put(8 + 2, y, hex2('#7a3a2a') + (255,))
    for (x, y) in ((1, 0), (2, 0), (3, 0), (2, 1)):
        m.a.put(13 + x - 1, y, hex2('#fbf8f2') + (255,))
    with painted_stems(('#5a2a20', '#a8584a')):
        r = random.Random(4022)
        top = [0.02, 0.32, 0.0]
        m.add(stem_quads(m, [0, 0, 0], top, width=1 / 32))
    leaves = []
    for i in range(7):
        a0 = i * 0.9
        leaves.append(tilted_quad([math.cos(a0) * 0.08, 0.02, math.sin(a0) * 0.08], 8 / 32, 70, a0, [0, 0, 8, 8]))
    m.add(leaves)
    m.add(crossed([0.02, 0.3, 0.0], 4 / 32, 2 / 32, 0.3, [12, 0, 16, 2]))
    return m

def pitcher_plant():
    m = Model('pitcher_plant', 8, budget=32); nz = Noise(4031, 2.0)
    for y in range(16):           # a pitcher: green tube with red veins, a flared lip and its hood
        t = (15 - y) / 15
        half = 1.6 + 1.8 * t ** 1.5 if y > 2 else 3.4
        for x in range(8):
            dx = x - 3.5
            if abs(dx) > half: continue
            vein = round(dx) in (-2, 0, 2) and t > 0.25        # vertical veins, reddening upwards
            col = paint('#2a4a1e', '#8ab25a', 0.3 + 0.4 * t - dx * 0.06 + nz(x, y) * 0.06, 10)
            if vein: col = paint('#4a2a1a', '#b84a3a', 0.3 + 0.5 * t, 8)
            elif t > 0.7: col = paint('#6a2420', '#c8604a', 0.4 + 0.4 * (t - 0.7) / 0.3 - dx * 0.04, 8)
            if y < 3: col = paint('#6a1418', '#d8584a', 0.55 - y * 0.12, 8)
            m.a.put(x, y, col)
    r = random.Random(4032); qs = []
    for i in range(5):
        a0 = i * 1.26 + r.uniform(-0.2, 0.2); c = [math.cos(a0) * 0.1, 0, math.sin(a0) * 0.1]
        h = r.uniform(0.38, 0.5)
        for q in crossed(c, 8 / 32, h, a0, [0, 0, 8, 16]):
            q['p'][2][0] += math.cos(a0) * 0.08; q['p'][3][0] += math.cos(a0) * 0.08   # lean outwards
            q['p'][2][2] += math.sin(a0) * 0.08; q['p'][3][2] += math.sin(a0) * 0.08
            qs.append(q)
    m.add(qs[:10])
    return m

def marram_grass():
    m = Model('marram_grass', 96)
    tall_blades(m, 32, 14, 4041, (14, 30), (1.6, 2.4), bend=10, ramp=('#3c5a44', '#b6c48c'))   # painted: the grey green of the dunes
    m.add(panels(3, 1.0))
    return m

def sea_thrift():
    m = Model('sea_thrift', 96 + 7); nz = Noise(4051, 2.0)
    tall_blades(m, 32, 26, 4051, (3, 7), (1.0, 1.4), bend=6)       # dense cushion of fine leaves
    figures.put(m.a, 96, 0, figures.POMPOM, figures.ROSY, figures.BUD)
    m.add(panels(3, 1.0), 'grass')
    r = random.Random(4052)
    for i in range(3):
        a0 = i * 1.57 + r.uniform(-0.3, 0.3); rad = r.uniform(0.06, 0.18); h = r.uniform(0.38, 0.55)
        top = [math.cos(a0) * rad, h, math.sin(a0) * rad]
        m.add(stem_quads(m, [top[0] * 0.3, 0, top[2] * 0.3], top, width=1 / 32), 'foliage')
        m.add(crossed([top[0], top[1] - 1 / 32, top[2]], 7 / 32, 7 / 32, r.uniform(0, 3), [96, 0, 103, 7]))
    return m

SEA_HOLLY = ('#34506a', '#a4bccc', '#e6f2f4')
def sea_holly():
    m = Model('sea_holly', 16 + 9, budget=32); nz = Noise(4061, 2.5)
    lobed_leaf(m.a, 0, 0, 16, 24, SEA_HOLLY, every=5, deep=0.5, spines=True)      # silver-blue, a spine at each lobe (painted)
    figures.put(m.a, 17, 0, figures.SEA_HOLLY_HEAD, figures.SEA)
    m.add(ring([0, 0, 16, 24], 4, 0.42, 0.36, 30, start=0))
    with painted_stems(SEA_HOLLY):
        r = random.Random(4062)
        for i in range(3):
            a0 = i * 2.1 + r.uniform(-0.3, 0.3); rad = r.uniform(0.08, 0.16); h = r.uniform(0.45, 0.6)
            top = [math.cos(a0) * rad, h, math.sin(a0) * rad]
            m.add(stem_quads(m, [top[0] * 0.3, 0, top[2] * 0.3], top))
            m.add(crossed([top[0], top[1] - 2 / 32, top[2]], 7 / 32, 9 / 32, r.uniform(0, 3), [17, 0, 24, 9]))
    return m


# ---- jungle --------------------------------------------------------------------------------------------
def leaf_on_stalk(m, uv, base, yaw, stalk_h, tilt, size_w, size_h, lift=0.0):
    """A petiole (stem strips) from the base up to the leaf, then the leaf blade on a plane
    tilted `tilt` degrees from vertical towards yaw (0 = upright, 90 = flat)."""
    ox, oz = math.cos(yaw), math.sin(yaw)
    joint = [base[0] + ox * stalk_h * 0.35, base[1] + stalk_h, base[2] + oz * stalk_h * 0.35]
    m.add(stem_quads(m, base, joint), 'foliage')
    t = math.radians(tilt)
    tip = [joint[0] + ox * math.sin(t) * size_h, joint[1] + math.cos(t) * size_h, joint[2] + oz * math.sin(t) * size_h]
    sx, sz = -oz * size_w / 2, ox * size_w / 2
    m.add({'p': [[joint[0] - sx, joint[1], joint[2] - sz], [joint[0] + sx, joint[1], joint[2] + sz],
                 [tip[0] + sx, tip[1], tip[2] + sz], [tip[0] - sx, tip[1], tip[2] - sz]], 'uv': uv}, 'foliage')

def monstera():
    m = Model('monstera', 22, budget=32); nz = Noise(5001, 2.5)
    great_leaf(m.a, 0, 0, 22, 24, G_LEAF, cut=True)
    r = random.Random(5002)
    for i in range(5):
        yaw = i * 1.26 + r.uniform(-0.3, 0.3)
        leaf_on_stalk(m, [0, 0, 22, 24], [0, 0, 0], yaw, r.uniform(0.25, 0.55), r.uniform(55, 75), 22 / 32, 24 / 32)
    return m

def elephant_ear():
    m = Model('elephant_ear', 20, budget=32); nz = Noise(5011, 2.5)
    great_leaf(m.a, 0, 0, 20, 24, G_LEAF)
    r = random.Random(5012)
    for i in range(4):
        yaw = i * 1.57 + r.uniform(-0.3, 0.3)
        # the blade hangs from its stalk, tip down and out: a tilt past horizontal
        leaf_on_stalk(m, [0, 0, 20, 24], [0, 0, 0], yaw, r.uniform(0.6, 0.85), r.uniform(105, 125), 20 / 32, 24 / 32)
    return m

def bird_of_paradise():
    m = Model('bird_of_paradise', 10 + 12, budget=32); nz = Noise(5021, 2.5)
    great_leaf(m.a, 0, 0, 10, 26, G_LEAF, shape='oval')
    figures.put(m.a, 11, 0, figures.PARADISE_CREST, figures.FLAME, (*figures.BUD[:3], '#2c46c0', '#6a8cff'))
    r = random.Random(5022)
    for i in range(4):
        yaw = i * 1.57 + r.uniform(-0.2, 0.2)
        leaf_on_stalk(m, [0, 0, 10, 26], [0, 0, 0], yaw, r.uniform(0.25, 0.4), r.uniform(10, 22), 10 / 32, 26 / 32)
    top = [0.04, 0.82, 0.02]
    m.add(stem_quads(m, [0, 0, 0], top), 'foliage')
    m.add(crossed([top[0], top[1] - 4 / 32, top[2]], 11 / 32, 10 / 32, 0.6, [11, 0, 22, 10]))
    return m

def heliconia():
    H = 48; m = Model('heliconia', 12 + 8, budget=32, h=H); nz = Noise(5031, 2.5)
    great_leaf(m.a, 0, 0, 12, 30, G_LEAF, shape='oval')
    for i, y in enumerate(range(0, 24, 4)):     # its bracts like beaks, on both sides in turn, gold at their lips
        figures.put(m.a, 12 + (4 if i % 2 else 0), y, figures.HELICONIA_BRACT, figures.CRIMSON, ('#2a4a1e', '#5f8a34', '#a8b840', '#f0b830', '#ffe26a'), mirror=i % 2 == 0)
    for y in range(28):
        m.a.put(12 + 3, y, hex2(figures.CRIMSON[2 if y % 4 < 2 else 1]) + (255,))
    m.add(ring([0, 0, 12, 30], 4, 0.9, 0.38, 72, start=20), 'foliage')
    top = [0.03, 1.35, 0.0]
    m.add(stem_quads(m, [0, 0, 0], [0.02, 0.5, 0.0]), 'foliage')
    m.add(crossed([0.02, 0.5, 0.0], 8 / 32, 28 / 32, 0.4, [12, 0, 20, 28]))
    return m

def bromeliad():
    m = Model('bromeliad', 6 + 4, budget=32); nz = Noise(5041, 2.0)
    strap_leaf(m.a, 0, 0, 6, 24, G_LEAF)
    figures.put(m.a, 6, 0, (" 5 ", "45 ", "454", "4543", "4433", "3432", "3322", "3221", "2211", " 11 "), figures.CRIMSON)      # a red bract, pointed
    m.add(ring([0, 0, 6, 24], 5, 0.5, 0.2, 32, start=0), 'foliage')
    m.add(ring([0, 0, 6, 24], 4, 0.42, 0.2, 62, start=36), 'foliage')
    m.add(ring([6, 0, 10, 10], 4, 10 / 32, 4 / 32, 78, start=20, lift=0.06))
    return m

def orchid():
    m = Model('orchid', 10 + 8, budget=32); nz = Noise(5051, 2.5)
    great_leaf(m.a, 0, 0, 10, 16, G_LEAF, shape='oval', every=4)
    figures.put(m.a, 10, 0, figures.ORCHID, figures.LIP)
    m.add(ring([0, 0, 10, 16], 3, 0.42, 0.3, 14, start=0), 'foliage')
    with painted_stems(('#3a4a2a', '#6a7a4a')):
        a1 = [0.0, 0.0, 0.0]; a2 = [0.05, 0.55, 0.0]; a3 = [0.22, 0.72, 0.03]
        m.add(stem_quads(m, a1, a2, width=1 / 32)); m.add(stem_quads(m, a2, a3, width=1 / 32))
    for k, (x, y) in enumerate([(0.1, 0.66), (0.17, 0.66), (0.24, 0.63), (0.3, 0.58)]):
        m.add(tilted_quad([x, y - 0.06, 0.03 + 0.02 * k], 8 / 32, 82, 0.2 + 0.3 * k, [10, 0, 18, 8]))
    return m


# ---- shrubs (dome bushes, the approved style), with a harvested state where they bear fruit ----------------
def shrub(name, seed, size, height, leaf_len, density, accent=None, budget=48, tint='foliage', **leaf):
    """A dome bush of `size` px leaf clusters; `accent` = (kind, colours, per_sprite, count) or None
    for the harvested state."""
    n = size
    m = Model(name, 2 * n + 10, budget=budget)
    leaf_cluster_sprite(m.a, 0, 0, n, seed, leaf_len=leaf_len, density=density, **leaf)
    leaf_cluster_sprite(m.a, n, 0, n, seed + 1, leaf_len=leaf_len, density=int(density * 0.9), **leaf)
    radius = height * 0.5
    dome_bush(m, [0, 0, n, n], [n, 0, 2 * n, n], radius, height, 10, 2, n * 0.85 / 32, n * 0.95 / 32, seed, tint=tint)
    if accent:
        kind, colours, per, count = accent
        accent_sprite(m.a, 2 * n, 0, 10, seed + 2, kind, colours, per)
        place_accents(m, [2 * n, 0, 2 * n + 10, 10], radius, height, count, 9 / 32, seed + 3)
    return m

def hazel(nuts=True):
    return shrub('hazel' if nuts else 'hazel_picked', 6001, 28, 1.0, 4.4, 58,
                 ('nut', ['#6a4a22', '#a8743a', '#d8a466', '#9aba5a'], 6, 10) if nuts else None, leaf_w=2.0)
def hazel_picked(): return hazel(False)

def juniper(berries=True):
    return shrub('juniper' if berries else 'juniper_picked', 6011, 24, 0.8, 1.6, 180,
                 ('berry', ['#141e3a', '#3a4a7a', '#8a9ac8'], 6, 8) if berries else None,
                 tint=None, leaf_w=0.4, ramp=('#1e3a34', '#9ab8a8'))      # blue-green needles: painted
def juniper_picked(): return juniper(False)

def elderberry(berries=True):
    return shrub('elderberry' if berries else 'elderberry_picked', 6021, 28, 1.1, 3.4, 96,
                 ('umbel', ['#1a0e1e', '#3a2040', '#6a4a78'], 4, 10) if berries else None, leaf_w=0.7)
def elderberry_picked(): return elderberry(False)

def dog_rose():
    return shrub('dog_rose', 6031, 26, 0.9, 2.0, 110, ('flower5', ['#d87aa0', '#f6b8cc', '#f2d24a'], 4, 10), leaf_w=0.9)

def holly(berries=True):
    return shrub('holly' if berries else 'holly_picked', 6041, 26, 1.0, 3.4, 74,
                 ('berry', ['#5a0a10', '#c8202a', '#f87a72'], 6, 9) if berries else None,
                 leaf_w=1.4, dark=0.18, spiky=True, gloss=True)
def holly_picked(): return holly(False)


# ---- ocean: algae and seagrass (painted: the water gives its own colour) -------------------------------
KELP = ('#3a2a10', '#a88a3a', '#c8a84a')

def kelp_blade(a, x0, y0, w, h, nz, bladder=True):
    """A long wavy kelp blade, olive-brown, a round gas bladder at its foot."""
    for y in range(h):
        t = (h - 1 - y) / (h - 1)
        cx = (w - 1) / 2 + math.sin(t * 7) * 0.9
        half = (w / 2 - 0.6) * (0.55 + 0.45 * math.sin(math.pi * min(1, 0.15 + t)))
        for x in range(w):
            dx = x - cx
            if abs(dx) > half: continue
            ruffle = 0.12 if abs(abs(dx) - half) < 0.8 and (y % 3 == 0) else 0
            m_ = paint(KELP[0], KELP[1], 0.35 + 0.35 * t - dx * 0.06 + nz(x, y * 0.5) * 0.08 + ruffle, 12)
            a.put(x0 + x, y0 + y, m_)
    if bladder:
        for (bx, by, ci) in ((-1, 0, 1), (0, 0, 2), (1, 0, 1), (-1, 1, 0), (0, 1, 1), (1, 1, 0), (0, -1, 1)):
            a.put(x0 + (w - 1) / 2 + bx, y0 + h - 2 + by, hex2(['#5a4a1a', '#8a7a2a', '#c8b04a'][ci]) + (255,))

def kelp(top=False):
    """Giant kelp, one block of a column: the middle piece repeats, the top one ends in a tip."""
    m = Model('kelp_top' if top else 'kelp', 8 * 3, budget=32); nz = Noise(7001 + top, 2.0)
    for k in range(3):
        kelp_blade(m.a, 8 * k, 0, 8, 32, Noise(7002 + k + 10 * top, 2.0))
    if top:
        for k in range(3):        # taper the tips
            for y in range(6):
                for x in range(8):
                    if abs(x - 3.5) > y * 0.7: m.a.px[8 * k + x, y] = (0, 0, 0, 0)
    for k in range(3):            # the stipe running up the middle
        for y in range(32): m.a.put(8 * k + 3.5, y, hex2('#5a4218') + (255,))
    qs = []
    for k in range(3):
        a0 = math.radians(k * 60 + 10); dx, dz = math.cos(a0) * 4 / 32, math.sin(a0) * 4 / 32
        qs.append({'p': [[-dx, 0, -dz], [dx, 0, dz], [dx, 1, dz], [-dx, 1, -dz]], 'uv': [8 * k, 0, 8 * k + 8, 32]})
    m.add(qs)
    return m
def kelp_top(): return kelp(top=True)

def eelgrass():
    m = Model('eelgrass', 96)
    nz = Noise(7011, 2.5)
    for p in range(3):            # long ribbon leaves, swaying
        r = random.Random(7011 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(9):
            x0 = r.uniform(6, 26); h = r.randint(20, 31); ph = r.uniform(0, 6); w = r.choice((1, 2))
            for k in range(h + 1):
                t = k / h; x = x0 + math.sin(ph + t * 4) * 2.2 * t
                for j in range(w):
                    m.a.put(p * 32 + x + j, 31 - k, paint('#1e4a26', '#7ab85a', 0.3 + 0.45 * t - j * 0.08 + nz(x, k) * 0.06, 10), box)
    m.add(panels(3, 1.0))
    return m

def sea_lettuce():
    m = Model('sea_lettuce', 16, budget=32); nz = Noise(7021, 2.0)
    for y in range(16):           # a frilly, bright, thin sheet
        for x in range(16):
            dx, dy = x - 7.5, y - 7.5; r = math.hypot(dx, dy)
            edge = 7.2 + math.sin(math.atan2(dy, dx) * 7) * 0.9
            if r > edge: continue
            f = 0.45 + 0.3 * (1 - r / 8) + (0.12 if abs(r - edge) < 1 else 0) + nz(x, y) * 0.1
            m.a.put(x, y, paint('#2e7a2a', '#b8f07a', f, 10))
    r = random.Random(7022); qs = []
    for i in range(6):
        yaw = i * 1.05 + r.uniform(-0.3, 0.3)
        qs.append(tilted_quad([math.cos(yaw) * r.uniform(0.12, 0.24), r.uniform(0.02, 0.1), math.sin(yaw) * r.uniform(0.12, 0.24)], r.uniform(12, 16) / 32, r.uniform(55, 80), yaw, [0, 0, 16, 16]))   # sheets spread low on the bottom
    m.add(qs)
    return m

def bladderwrack():
    m = Model('bladderwrack', 96)
    for p in range(3):            # olive fronds forking in twos, paired air bladders
        r = random.Random(7031 + p); box = (p * 32, 0, p * 32 + 32, 32)
        def frond(x, y, ang, ln, depth):
            for k in range(int(ln)):
                px, py = x + math.cos(ang) * k, y - math.sin(ang) * k
                for j in (-1, 0, 1):
                    m.a.put(p * 32 + px + j * 0.6, py, paint('#3a3a12', '#a8a24a', 0.35 + 0.3 * (1 - py / 32) - abs(j) * 0.1, 10), box)
                if k == int(ln * 0.6) and depth in (1, 2) and (int(x) + depth) % 2 == 0:   # a few paired bladders
                    for side in (-1.5, 1.5):
                        m.a.put(p * 32 + px + side, py, hex2('#a89a4a') + (255,)); m.a.put(p * 32 + px + side, py - 1, hex2('#7a6e2a') + (255,))
            if depth < 3:
                ex, ey = x + math.cos(ang) * ln, y - math.sin(ang) * ln
                frond(ex, ey, ang + 0.45, ln * 0.75, depth + 1); frond(ex, ey, ang - 0.45, ln * 0.75, depth + 1)
        for i in range(2):
            frond(16 + (i - 0.5) * 6, 31, math.radians(90 + (i - 0.5) * 30 + r.uniform(-10, 10)), 8, 0)
    m.add(panels(3, 1.0))
    return m

def irish_moss():
    m = Model('irish_moss', 96)
    nz = Noise(7041, 2.0)
    for p in range(3):            # small dark-red bushy tuft of flattened forking fronds
        r = random.Random(7041 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(10):
            x0 = 16 + r.uniform(-6, 6); h = r.randint(6, 13); b = (x0 - 16) * 0.8
            for k in range(h + 1):
                t = k / h; x = x0 + b * t
                w = 1 if t < 0.6 else 2
                for j in range(w):
                    m.a.put(p * 32 + x + j - (w - 1) * 0.5 * (1 if b > 0 else -1), 31 - k, paint('#3a0a1a', '#c84a6a', 0.3 + 0.5 * t - j * 0.1 + nz(x, k) * 0.08, 10), box)
    m.add(panels(3, 1.0))
    return m

_BASE_SPECIES = {f.__name__: f for f in (short_grass, tall_grass, fern, daisy, rose, dandelion, poppy, cornflower, buttercup,
                                   white_clover, red_clover, yarrow, plantain, bellflower, thistle, nettle,
                                   lily_of_the_valley, bluebell, wood_anemone, violet, wild_strawberry, wood_sorrel, foxglove,
                                   reed, cattail, yellow_iris, water_lily, heather, thyme, lavender, gentian, edelweiss,
                                   sunflower, tulip, blue_fescue)}
SPECIES = dict(_BASE_SPECIES)
SPECIES.update({'kelp': kelp, 'kelp_top': kelp_top, 'eelgrass': eelgrass, 'sea_lettuce': sea_lettuce,
                'bladderwrack': bladderwrack, 'irish_moss': irish_moss})
SPECIES.update({'hazel': hazel, 'hazel_picked': hazel_picked, 'juniper': juniper, 'juniper_picked': juniper_picked,
                'elderberry': elderberry, 'elderberry_picked': elderberry_picked, 'dog_rose': dog_rose,
                'holly': holly, 'holly_picked': holly_picked})
SPECIES.update({'monstera': monstera, 'elephant_ear': elephant_ear, 'bird_of_paradise': bird_of_paradise,
                'heliconia': heliconia, 'bromeliad': bromeliad, 'orchid': orchid})
SPECIES.update({'marsh_marigold': marsh_marigold, 'purple_loosestrife': purple_loosestrife, 'sundew': sundew,
                'pitcher_plant': pitcher_plant, 'marram_grass': marram_grass, 'sea_thrift': sea_thrift, 'sea_holly': sea_holly})
SPECIES.update({'heather': heather, 'bilberry': bilberry, 'lingonberry': lingonberry,
                'bilberry_picked': bilberry_picked, 'lingonberry_picked': lingonberry_picked, 'fireweed': fireweed, 'horsetail': horsetail,
                'cotton_grass': cotton_grass, 'arctic_poppy': arctic_poppy, 'mountain_avens': mountain_avens,
                'purple_saxifrage': purple_saxifrage})
SPECIES.update({'prickly_pear': prickly_pear, 'barrel_cactus': barrel_cactus, 'saguaro': saguaro, 'agave': agave,
                'aloe_vera': aloe_vera, 'yucca': yucca, 'ocotillo': ocotillo, 'tumbleweed': tumbleweed,
                'desert_marigold': desert_marigold})
SPECIES.update({'yellow_iris': iris3d, 'tulip': tulip3d, 'bellflower': bellflower3d, 'gentian': gentian3d,
                'foxglove': foxglove3d, 'sunflower': sunflower3d})


if __name__ == '__main__':
    # Usage: python tools/plants/flora.py [species ...]   (all of SPECIES when none is given)
    # Writes target/plants/<name>.png (atlas, grey parts untinted) and <name>.json (quads in block
    # units with their uv rectangle and tint channel, boxes), and prints each model's triangle
    # count against its budget. tools/plants/biomes.py then makes tinted previews.
    for name in (sys.argv[1:] or sorted(SPECIES)):
        SPECIES[name]().save()
