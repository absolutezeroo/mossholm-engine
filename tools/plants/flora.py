"""Generates the plant models: real species, 3D flower heads,
grey foliage tinted by the biome (`grass` / `foliage` channels), painted petals, at most 32
triangles (48 for showy plants), every quad trimmed to its sprite, 32 px per block."""
import os, sys, math, random, json
from PIL import Image
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
from soft import Noise, paint, hex2
import plantlib as P
from plantlib import Atlas, blade, leaf_sprite, frond_sprite, panels, ring, ring_at, tilted_quad, panel_point, GREY

REPO = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(REPO, 'target', 'plants')   # generated models, git-ignored
os.makedirs(OUT, exist_ok=True)
G_LEAF = ('#4c4c4c', '#d2d2d2', '#dedede')     # grey foliage (tinted `foliage`)
G_STEM = ('#505050', '#a8a8a8')
PREVIEW_TINT = {'grass': (0x8c, 0xb9, 0x50), 'foliage': (0x7a, 0xae, 0x4c)}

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
                    for j in range(1, 6):
                        for dy in ((-1, 0, 1) if 1 < j < 5 else (0,)):
                            f = 0.35 + 0.12 * j / 5 - dy * 0.15 + nz(x + side * j, k) * 0.08
                            m.a.put(p * 32 + x + side * j, 31 - k - j // 2 + dy, paint(G_LEAF[0], G_LEAF[1], f, 10), box)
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
    P.daisy_disc_sprite(m.a, 112, 0, n=10, petals=7, seed=1); P.daisy_disc_sprite(m.a, 122, 0, n=10, petals=7, seed=2)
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

DAND = ('#a86a08', '#ffd93a', '#fff3a8')
def dandelion():
    m = Model('dandelion', 96 + 12 + 8 + 5 + 9); nz = Noise(12, 2.5)
    heads = head_points([1, 1, 1], (10, 19), 6, m, 410, nz)
    # long leaf with backward teeth ("dent-de-lion"), lying almost flat
    for y in range(32):
        t = (31 - y) / 31
        half = 4.6 * math.sin(math.pi * min(1, t ** 0.7)) ** 0.8
        tooth = 1.6 * ((y % 5) / 4) if 0.12 < t < 0.9 else 0
        for x in range(12):
            dx = x - 5.5
            if abs(dx) > half - tooth * 0.8 - 0.2 + (0.6 if abs(dx) < 1.5 else 0): continue
            f = 0.22 + t * 0.42 - dx / max(half, 0.5) * 0.1 + nz(x, y * 0.5) * 0.12 - (0.06 if abs(dx) < 0.8 else 0)
            m.a.put(96 + x, y, paint(G_LEAF[0], G_LEAF[1], f, 12))
    def rays(dx, dy, r, ang, rad=3.6):
        if r > rad: return None
        k = (ang / (2 * math.pi) * 14) % 1
        if r > rad - 1.1 and 0.35 < k < 0.65: return None          # fringed rim
        f = 0.35 + 0.45 * (r / rad) - dy * 0.05 + nz(dx * 3, dy * 3) * 0.06
        return paint(*DAND[:2], f, 10)
    radial_sprite(m.a, 108, 0, 8, rays)
    radial_sprite(m.a, 116, 0, 5, lambda dx, dy, r, ang: paint(*DAND[:2], 0.75 - r * 0.12 - dy * 0.1, 10) if r <= 2.3 else None)
    def puff(dx, dy, r, ang):
        if r > 4.3: return None
        k = (ang / (2 * math.pi) * 16) % 1
        if r > 3.0 and 0.3 < k < 0.7: return None
        return paint('#9a9e9c', '#fbfaf3', 0.92 - r * 0.07 - dy * 0.03, 10)
    radial_sprite(m.a, 121, 0, 9, puff)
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

POPPY = ('#6e0b0e', '#f2402a', '#ff8a5c')
def drawn(a, x0, y0, rows, ramp):
    """A small thing drawn by hand, each figure a tone of `ramp`."""
    for y, row in enumerate(rows):
        for x, k in enumerate(row):
            if k != ' ':
                a.put(x0 + x, y0 + y, hex2(ramp[int(k)]) + (255,))

# Paper that was folded in the bud: pale at its rim, creased, black where it holds.
POPPY_RED = ('#26080e', '#5e0f18', '#971a1d', '#c62a20', '#e5432b', '#f76a48', '#ff9d78')
POPPY_PETAL = ("  545  ",
               " 54445 ",
               "5434345",
               "4343434",
               "3433233",
               " 21012 ",
               "  000  ")

def poppy():
    m = Model('poppy', 96 + 16 + 7 + 3); nz = Noise(13, 2.5)
    heads = head_points([1, 0, 1], (15, 25), 7, m, 520, nz)
    leaf_sprite(m.a, 96, 0, 16, 32, G_LEAF, Noise(14, 2.6), serrate=True)
    drawn(m.a, 112, 0, POPPY_PETAL, POPPY_RED)
    for y in range(3):
        for x in range(3):
            m.a.put(119 + x, y, hex2('#3c4a2a' if (x, y) == (1, 1) else '#22281a') + (255,))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 112, 32], 2, 0.42, 0.28, 40, start=30), 'foliage')
    for (c, r) in heads:
        m.add(ring_at([c[0], c[1] - 0.02, c[2]], [112, 0, 119, 7], 4, 7 / 32, 7 / 32, 48, start=r.uniform(0, 90), out=0.5 / 32))
        m.add(tilted_quad([c[0], c[1] + 2 / 32, c[2]], 3 / 32, 0, 0, [119, 0, 122, 3]))
    return m

CORN = ('#1c2f7a', '#5d8df2', '#9dbcff')
def cornflower():
    m = Model('cornflower', 96 + 8 + 8 + 8); nz = Noise(15, 2.5)
    heads = head_points([1, 1, 1], (14, 25), 6, m, 610, nz)
    leaf_sprite(m.a, 96, 0, 8, 32, G_LEAF, Noise(16, 2.6), serrate=False)
    for s in range(2):
        def floret(dx, dy, r, ang, s=s):
            if r > 3.7: return None
            k = (ang / (2 * math.pi) * 9 + s * 0.5) % 1
            if r > 2.2 and (k < 0.2 or k > 0.8): return None          # ragged funnels
            if r < 1.4: return hex2('#3b2366') + (255,)
            f = 0.3 + 0.5 * (r / 3.7) - dy * 0.06 + nz(dx * 4 + s * 9, dy * 4) * 0.07
            return paint(*CORN[:2], f, 10, CORN[2], r / 3.7)
        radial_sprite(m.a, 104 + 8 * s, 0, 8, floret)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 104, 32], 2, 0.55, 0.13, 62, start=15), 'foliage')
    for k, (c, r) in enumerate(heads):
        yaw = yaw_of(c, r)
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 8 / 32, 30, yaw, [104, 0, 112, 8]))
        m.add(tilted_quad([c[0], c[1] + 0.02, c[2]], 8 / 32, 70, yaw + 1.9, [112, 0, 120, 8]))
    return m

BUTTER = ('#a07400', '#ffd21a', '#fff1a0')
def buttercup():
    m = Model('buttercup', 96 + 16 + 7); nz = Noise(17, 2.5)
    heads = head_points([1, 2, 1], (11, 22), 6, m, 710, nz)
    leaf_sprite(m.a, 96, 0, 16, 32, G_LEAF, Noise(18, 2.6), serrate=True, round_=True)
    def cup(dx, dy, r, ang):
        if r > 3.4: return None
        k = (ang / (2 * math.pi) * 5 + 0.1) % 1
        if r > 2.4 and (k < 0.12 or k > 0.88): return None             # five rounded petals
        if r < 1.0: return hex2('#9aa43a') + (255,)
        f = 0.35 + 0.4 * (r / 3.4) - dx * 0.08 - dy * 0.1
        if abs(dx + 1.0) < 0.6 and abs(dy + 1.0) < 0.6: f += 0.35        # glossy highlight
        return paint(*BUTTER[:2], f, 10, BUTTER[2], r / 3.4)
    radial_sprite(m.a, 112, 0, 7, cup)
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

def trefoil_sprite(a, x0, y0, n=9, chevron=True):
    """Clover leaf from above (grey): three rounded heart-shaped leaflets, a pale V on each."""
    c = (n - 1) / 2; nz = Noise(31, 1.8)
    for k in range(3):
        ang = math.radians(-90 + k * 120); lx, ly = c + math.cos(ang) * 2.2, c + math.sin(ang) * 2.2
        for y in range(n):
            for x in range(n):
                dx, dy = x - lx, y - ly
                along = dx * math.cos(ang) + dy * math.sin(ang); across = -dx * math.sin(ang) + dy * math.cos(ang)
                if along * along / 6.5 + across * across / 4.2 > 1: continue
                if along > 1.4 and abs(across) < 0.6: continue          # heart notch at the tip
                f = 0.45 + along * 0.06 - across * 0.04 + nz(x, y) * 0.06
                if chevron and abs(abs(across) - (along + 0.4) * 0.5) < 0.45 and 0 < along < 1.6: f += 0.22
                a.put(x0 + x, y0 + y, paint(G_LEAF[0], G_LEAF[1], f, 12))

def clover(name, head_cols, head_h, stem_h, n_heads, seed):
    m = Model(name, 96 + 9 + 7); nz = Noise(seed, 2.5)
    heads = head_points([1, 1, 1][:3] if n_heads == 3 else [1, 0, 1], stem_h, 5, m, seed, nz)
    trefoil_sprite(m.a, 96, 0)
    def ball(dx, dy, r, ang):
        if r > 3.2: return None
        k = (ang / (2 * math.pi) * 10 + r * 0.7) % 1
        f = 0.75 - dy * 0.08 - r * 0.08 + (0.12 if k < 0.5 else -0.08)
        if dy > 2.2: f -= 0.3                                             # browner florets at the base
        return paint(*head_cols, f, 10)
    radial_sprite(m.a, 105, 0, 7, ball)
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
    return clover('white_clover', ('#b9a98f', '#fbf7ee'), 1.0, (5, 9), 2, 801)
def red_clover():
    return clover('red_clover', ('#7a2a55', '#e88cbb'), 1.15, (8, 15), 3, 811)

def yarrow():
    m = Model('yarrow', 96 + 12 + 9 + 9); nz = Noise(821, 2.5)
    heads = head_points([1, 1, 1], (17, 25), 6, m, 821, nz)
    P.frond_sprite(m.a, 96, 0, 12, 32, Noise(822, 2.0), seed=3)      # feathery "millefeuille" leaf
    for s in range(2):
        rr = random.Random(830 + s)
        dots = [(rr.uniform(-3.6, 3.6), rr.uniform(-3.6, 3.6)) for _ in range(16)]
        for y in range(9):
            for x in range(9):
                dx, dy = x - 4, y - 4
                if dx * dx + dy * dy > 17: continue
                near = min(math.hypot(dx - px_, dy - py_) for px_, py_ in dots)
                if near < 1.05:
                    f = 0.85 - dy * 0.03 - near * 0.15
                    m.a.put(108 + 9 * s + x, y, paint('#b8ae94', '#fbf8ec', f, 10))
                elif near < 1.6:
                    m.a.put(108 + 9 * s + x, y, paint('#8a8466', '#c8c2a4', 0.4, 6))
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 32], 5, 0.5, 0.36, 50, start=12), 'foliage')
    for k, (c, r) in enumerate(heads):
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 9 / 32, r.uniform(5, 15), yaw_of(c, r), [108 + 9 * (k % 2), 0, 117 + 9 * (k % 2), 9]))
    return m

def plantain():
    m = Model('plantain', 96 + 10 + 4); nz = Noise(841, 2.5)
    heads = head_points([1, 1, 1], (15, 24), 4, m, 841, nz)
    for y in range(32):          # ribwort leaf: long, narrow, parallel ribs
        t = (31 - y) / 31; half = 4.2 * math.sin(math.pi * min(1, t ** 0.8)) ** 0.7
        for x in range(10):
            dx = x - 4.5
            if abs(dx) > half: continue
            rib = 0.1 if abs(round(dx) % 3) == 0 else 0
            f = 0.25 + t * 0.4 - dx / max(half, .5) * 0.1 + rib + nz(x, y * 0.5) * 0.06
            m.a.put(96 + x, y, paint(G_LEAF[0], G_LEAF[1], f, 12))
    spike = [".1.", "121", "232", "424", "232", "121", ".1."]   # soft brown spike, pale anther ring
    ramp = ['#3e2c1a', '#5a4228', '#6c5032', '#7e6040', '#e6dcbc']
    for y, row in enumerate(spike):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(106 + x, y, hex2(ramp[int(ch)]) + (255,))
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
    for y in range(32):          # spiny lobed leaf
        t = (31 - y) / 31; half = 6.5 * math.sin(math.pi * min(1, t ** 0.75)) ** 0.8
        lobe = 2.2 * abs(math.sin(y * 0.9)) if 0.1 < t < 0.92 else 0
        for x in range(16):
            dx = x - 7.5
            w = half - lobe
            if abs(dx) > w + (0.9 if (y % 3 == 0 and abs(abs(dx) - w) < 1.3) else 0): continue
            f = 0.22 + t * 0.4 - dx / max(half, .5) * 0.12 + nz(x, y * 0.5) * 0.12 - (0.06 if abs(dx) < .8 else 0)
            if abs(abs(dx) - w) < 0.6 and y % 3 == 0: f += 0.3                  # pale spine tips
            m.a.put(96 + x, y, paint(G_LEAF[0], G_LEAF[1], f, 12))
    head = ["..4.4...", ".45454..", "4545454.", ".34343..", ".2g2g2..", "g2g2g2g.", ".g2g2g..", "..ggg..."]
    purp = ['#3e1a4c', '#6a2a7e', '#8e3fa8', '#b464cc', '#d796ea', '#ecc0f6']
    for y, row in enumerate(head):
        for x, ch in enumerate(row):
            if ch == '.': continue
            col = '#3f5a2e' if ch == 'g' else purp[int(ch)]
            m.a.put(112 + x, y, hex2(col) + (255,))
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
def strap_leaf(a, x0, y0, w, h, nz, curl=0.0):
    """Narrow strap leaf (bluebell, lily of the valley when wide): parallel sides, rounded tip."""
    for y in range(h):
        t = (h - 1 - y) / (h - 1)
        half = (w / 2 - 0.4) * (1 - 0.75 * t ** 3)
        cx = (w - 1) / 2 + curl * t * t
        for x in range(w):
            dx = x - cx
            if abs(dx) > half: continue
            f = 0.25 + t * 0.4 - dx / max(half, .5) * 0.1 + nz(x, y * 0.5) * 0.08
            a.put(x0 + x, y0 + y, paint(G_LEAF[0], G_LEAF[1], f, 12))

def raceme(a, x0, y0, w, h, n, bell, ramp, nz, side=1, foliage_box=None):
    """A one-sided arching flower stem with n hanging bells, painted on one sprite (w x h):
    the stem in grey (tinted with the foliage? no: drawn in the head layer, kept green-grey)."""
    cx = 2 if side > 0 else w - 3
    pts = []
    for y in range(h - 1, 2, -1):
        t = (h - 1 - y) / (h - 1)
        x = cx + side * (w - 5) * t ** 2.2
        a.put(x0 + x, y0 + y, hex2('#4f7a3a') + (255,))
        pts.append((x, y))
    for i in range(n):
        x, y = pts[int((0.35 + 0.6 * i / max(1, n - 1)) * (len(pts) - 1))]
        for by, row in enumerate(bell):
            for bx, ch in enumerate(row):
                if ch == '.': continue
                a.put(x0 + x + bx - len(row) // 2 + side, y0 + y + 1 + by, hex2(ramp[int(ch)]) + (255,))

def lily_of_the_valley():
    m = Model('lily_of_the_valley', 12 + 14, budget=32); nz = Noise(901, 2.5)
    # two broad upright leaves sheathing each other
    for y in range(32):
        t = (31 - y) / 31; half = 5.4 * math.sin(math.pi * min(1, 0.08 + 0.92 * t)) ** 0.7
        for x in range(12):
            dx = x - 5.5
            if abs(dx) > half: continue
            rib = 0.06 if abs(round(dx)) in (2, 4) else 0
            f = 0.22 + t * 0.42 - dx / max(half, .5) * 0.12 + rib + nz(x, y * .5) * .08
            m.a.put(x, y, paint(G_LEAF[0], G_LEAF[1], f, 12))
    bell = ["232", "343", "3.3"]
    raceme(m.a, 12, 0, 14, 24, 6, bell, ['#8c8a80', '#c9c7bc', '#e9e7dc', '#fbfaf3', '#ffffff'], nz)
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
    strap_leaf(m.a, 0, 0, 6, 32, nz, curl=1.2)
    bell = ["232", "343", "343", "4.4"]
    raceme(m.a, 6, 0, 14, 28, 6, bell, ['#1f2470', '#3a3fa8', '#5560d0', '#7a84ee', '#a6aefc'], nz)
    m.add(ring([0, 0, 6, 32], 6, 0.75, 0.19, 58, start=10), 'foliage')
    for k in range(3):
        a0 = k * 2.1 + 0.3
        c = [math.cos(a0) * 0.06, 0.0, math.sin(a0) * 0.06]
        m.add(crossed(c, 14 / 32, 28 / 32, a0, [6, 0, 20, 28]))
    return m

def anemone_sprite(a, x0, y0, n=9, seed=0):
    """Wood anemone from above: six broad white petals, a faint pink back, yellow anthers."""
    nz = Noise(920 + seed, 2.0); c = (n - 1) / 2; rot = random.Random(seed).uniform(0, 6.28)
    for y in range(n):
        for x in range(n):
            dx, dy = x - c, y - c; r = math.hypot(dx, dy)
            if r < 1.3:
                a.put(x0 + x, y0 + y, paint('#b08a1a', '#ffe070', 0.7 - dy * 0.1, 8)); continue
            th = (math.atan2(dy, dx) - rot) % (2 * math.pi); k = th / (2 * math.pi) * 6
            idx, off = int(round(k)) % 6, abs(k - round(k))
            if r > n / 2 - (off / 0.5) ** 2 * 1.6: continue
            f = 0.66 + (0.06 if idx % 2 else -0.04) - (0.14 if off > 0.42 else 0) - 0.2 * max(0, 1 - (r - 1.3) / 2) + nz(x, y) * 0.06
            a.put(x0 + x, y0 + y, paint('#b6a3ae', '#fbf6f6', f, 12, '#f3d9e4', 0.2 if r > 3.3 else 0))

def wood_anemone():
    m = Model('wood_anemone', 96 + 12 + 18); nz = Noise(921, 2.5)
    heads = head_points([1, 1, 1], (7, 13), 6, m, 921, nz)
    P.frond_sprite(m.a, 96, 0, 12, 24, Noise(922, 2.0), seed=5)     # deeply divided leaf
    anemone_sprite(m.a, 108, 0, seed=1); anemone_sprite(m.a, 117, 0, seed=2)
    m.add(panels(3, 1.0), 'foliage'); m.add(ring([96, 0, 108, 24], 5, 0.36, 0.3, 30, start=15), 'foliage')
    for k, (c, r) in enumerate(heads):
        m.add(tilted_quad([c[0], c[1] + 0.01, c[2]], 9 / 32, r.uniform(20, 40), yaw_of(c, r), [108 + 9 * (k % 2), 0, 117 + 9 * (k % 2), 9]))
    return m

def violet():
    m = Model('violet', 96 + 10 + 7); nz = Noise(931, 2.5)
    heads = head_points([1, 0, 1], (8, 12), 5, m, 931, nz)
    for y in range(12):       # heart-shaped leaf, notch at the base
        t = (11 - y) / 11
        for x in range(10):
            dx = x - 4.5
            r = math.hypot(dx * 0.95, (y - 6.5) * 1.05)
            if r > 4.9 or (t < 0.25 and abs(dx) < 1.0 - t * 3) or (y < 2 and abs(dx) > 2.6 - y): continue
            f = 0.3 + t * 0.35 - dx * 0.03 + nz(x, y) * 0.08 + (0.07 if abs(dx) < 0.6 else 0)
            m.a.put(96 + x, y, paint(G_LEAF[0], G_LEAF[1], f, 12))
    flower = ["11.11", "12.21", "23432", ".242.", "..3.."]   # two up, two side, the lip with its white throat
    ramp = ['#2e1a5c', '#4a2c8e', '#6e4cc0', '#f4f0f8', '#9a7ae0']
    for y, row in enumerate(flower):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(106 + x, y, hex2(ramp[int(ch)]) + (255,))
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
    # trifoliate leaf, toothed leaflets
    c = 5; nzl = Noise(942, 1.8)
    for k in range(3):
        ang = math.radians(-90 + (k - 1) * 70); lx, ly = c + math.cos(ang) * 2.6, 6 + math.sin(ang) * 2.6
        for y in range(11):
            for x in range(11):
                dx, dy = x - lx, y - ly
                al = dx * math.cos(ang) + dy * math.sin(ang); ac = -dx * math.sin(ang) + dy * math.cos(ang)
                if al * al / 7.5 + ac * ac / 3.6 > 1 + (0.35 if (x + y) % 2 == 0 else 0): continue
                f = 0.4 + al * 0.05 - ac * 0.03 + nzl(x, y) * 0.07 + (0.08 if abs(ac) < 0.5 else 0)
                m.a.put(96 + x, y, paint(G_LEAF[0], G_LEAF[1], f, 12))
    def flower(dx, dy, r, ang):
        if r > 3.2: return None
        if r < 1.1: return hex2('#d8c04a') + (255,)
        k = (ang / (2 * math.pi) * 5) % 1
        if r > 2.4 and (k < 0.14 or k > 0.86): return None
        return paint('#b9b5a8', '#fdfbf4', 0.72 - dy * 0.06 - (0.12 if r < 1.7 else 0), 10)
    radial_sprite(m.a, 107, 0, 7, flower)
    berry = ["232", "343", "242", ".2."]
    ramp = ['#5a0a12', '#8e1420', '#c82a2e', '#e84a3a', '#f6c84a']
    for y, row in enumerate(berry):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(114 + x, y, hex2(ramp[int(ch)]) + (255,))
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
    trefoil_sprite(m.a, 96, 0, chevron=False)
    def flower(dx, dy, r, ang):
        if r > 2.8: return None
        if r < 0.8: return hex2('#e0c860') + (255,)
        k = (ang / (2 * math.pi) * 5) % 1
        vein = 0.25 if (abs(k - 0.5) < 0.08 and r > 1.2) else 0
        return paint('#a89cb6', '#fbf8fc', 0.75 - vein - dy * 0.05, 10, '#e8d0ee', vein * 3)
    radial_sprite(m.a, 105, 0, 6, flower)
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
    LAV_LEAF = ('#4a5a52', '#b8c8bc')                              # silvery: painted, not tinted
    for p in range(3):
        r = random.Random(1061 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(14):
            x0 = 16 + r.uniform(-6, 6); h = r.randint(4, 10)
            blade(m.a, box, p * 32 + x0, 31, h, (x0 - 16) * 0.9, 1.0, nz, lo=0.2, hi=0.85, dark=LAV_LEAF[0], light=LAV_LEAF[1])
        for i in range(3):
            x0 = 16 + (i - 1) * 4 + r.uniform(-1, 1); h = r.randint(18, 26)
            for k in range(h - 7):
                m.a.put(p * 32 + x0 + (x0 - 16) * 0.25 * k / h, 31 - k, paint('#4a5a42', '#8aa07a', 0.4 + 0.3 * k / h, 6), box)
    spike = ["1", "2", "32", "23", "", "32", "43", "", "34", "43"]
    ramp = ['#2e1e5c', '#4a3290', '#6a4ec0', '#8c70de', '#b8a0f4']
    for y, row in enumerate(spike):
        for x, ch in enumerate(row):
            m.a.put(96 + x + 1, y, hex2(ramp[int(ch)]) + (255,))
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
    EDL = ('#6a7068', '#d8dcd4')                                   # woolly silver: painted
    for p in range(3):
        r = random.Random(1081 + p); box = (p * 32, 0, p * 32 + 32, 32)
        for i in range(2):
            x0 = 16 + (i - 0.5) * 7; h = r.randint(8, 13)
            for k in range(h + 1):
                m.a.put(p * 32 + x0, 31 - k, paint(*EDL, 0.35 + 0.3 * k / h, 8), box)
    for y in range(20):
        t = (19 - y) / 19; half = 3.6 * math.sin(math.pi * min(1, t ** 0.8)) ** 0.8
        for x in range(10):
            dx = x - 4.5
            if abs(dx) > half: continue
            m.a.put(96 + x, y, paint(*EDL, 0.35 + 0.4 * t - dx * 0.03 + nz(x, y) * 0.06, 10))
    def star(dx, dy, r, ang):
        if r > 5.2: return None
        k = (ang / (2 * math.pi) * 7) % 1
        bract = 1 - abs(k - 0.5) * 2
        if r > 1.8 and r > 1.8 + bract * 3.6: return None
        if r < 1.8: return paint('#9a9048', '#e8e0a0', 0.6 - (r * 0.1) + (0.15 if (int(dx * 3) + int(dy * 3)) % 2 else 0), 8)
        return paint('#a8aca4', '#fbfbf6', 0.72 - dy * 0.04 - (0.08 if r < 2.6 else 0), 10)
    radial_sprite(m.a, 106, 0, 11, star)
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
    strap_leaf(m.a, 96, 0, 12, 26, nz)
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
def petal_sprite(a, x0, y0, w, h, ramp, base_dark=True, spots=None, veins=None, flare=0.6):
    """A petal pointing up the sprite (tip at the top): narrow at its base, widest near the tip
    (`flare`), lit along the left edge, darker at the base; optional spots (list of (x, y)) and
    vein colour (a hex) drawn down the middle."""
    for y in range(h):
        t = (h - 1 - y) / (h - 1)                       # 0 at the base, 1 at the tip
        half = (w / 2) * (0.35 + 0.65 * math.sin(math.pi * min(1, t / (flare * 1.7) if t < flare else 0.5 + 0.5 * (1 - t) / (1 - flare))))
        if y == 0: half -= 0.6
        for x in range(w):
            dx = x - (w - 1) / 2
            if abs(dx) > half: continue
            f = (1.2 if base_dark else 2.4) + 2.6 * t - abs(dx) * 0.2 - dx * 0.25
            col = hex2(ramp[max(0, min(len(ramp) - 1, int(round(f))))])
            if veins and abs(dx) < 0.6 and t < 0.55: col = hex2(veins)
            a.put(x0 + x, y0 + y, col + (255,))
    for (sx, sy) in (spots or []):
        a.put(x0 + sx, y0 + sy, hex2('#4a1030') + (255,))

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
    strap_leaf(m.a, 96, 0, 12, 26, nz)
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
    for y in range(H - 1, 1, -1):          # stem with tapering buds at the tip, on a narrow panel
        x = cx + 0.6 * math.sin(y * 0.12)
        m.a.put(16 + x, y, hex2('#4f7a3a') + (255,))
        if y > 22: m.a.put(16 + x - 1, y, hex2('#3f6630') + (255,))
    for i, y in enumerate(range(17, 3, -3)):
        x0 = cx + (1 if i % 2 == 0 else -2); k = max(1, 2 - i // 2)
        for by in range(k):
            for bx in range(k):
                m.a.put(16 + x0 + bx, y + by, hex2('#c06a9c' if by == 0 else '#7a9a4c') + (255,))
    pink = ['#3a0e2a', '#7a2060', '#b2408c', '#d86cb0', '#f0a4d4', '#fbe0f0']
    petal_sprite(m.a, 28, 0, 5, 7, pink, flare=0.85, spots=[(2, 5), (1, 3), (3, 4)])
    m.add(ring([0, 16, 16, 48], 4, 0.55, 0.42, 25, start=0), 'foliage')
    for k in range(2):
        a0 = 0.4 + k * math.pi / 2
        m.add({'p': [[-math.cos(a0) * 6 / 32, 0, -math.sin(a0) * 6 / 32], [math.cos(a0) * 6 / 32, 0, math.sin(a0) * 6 / 32],
                     [math.cos(a0) * 6 / 32, H / 32, math.sin(a0) * 6 / 32], [-math.cos(a0) * 6 / 32, H / 32, -math.sin(a0) * 6 / 32]],
               'uv': [16, 0, 28, H]}, 'foliage')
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
    for y in range(h):
        for x in range(w):
            ph = (x / w * ribs) % 1
            crest = 1 - abs(ph - 0.5) * 2
            f = 0.22 + 0.5 * crest ** 1.5 - (x / w) * 0.12 + nz(x, y) * 0.05
            a.put(x0 + x, y0 + y, paint(ramp[0], ramp[1], f, 12))
            rib = int(x / w * ribs)
            if spines and abs(ph - 0.5) < 0.1 and (y + rib * 3) % 6 == 0:
                a.put(x0 + x, y0 + y, paint(ramp[1], SPINE, 0.45, 6))

def prickly_pear():
    m = Model('prickly_pear', 12 + 7 + 3, budget=32); nz = Noise(2001, 2.0)
    for y in range(14):           # an oval pad, areoles with spines in a lattice
        for x in range(12):
            dx, dy = (x - 5.5) / 5.6, (y - 6.5) / 6.8
            d = dx * dx + dy * dy
            if d > 1: continue
            f = 0.3 + 0.4 * (1 - d) - dx * 0.12 + nz(x, y) * 0.06
            col = paint(*CACTUS[:2], f, 10)
            if (x + 3 * y) % 7 == 0 and y % 2 == 0 and d < 0.75: col = paint(CACTUS[1], '#d8cc9a', 0.5, 6)   # sparse soft areoles
            m.a.put(x, y, col)
    def flower(dx, dy, r, ang):
        if r > 3.2: return None
        if r < 1.0: return hex2('#c8a020') + (255,)
        k = (ang / (2 * math.pi) * 6) % 1
        if r > 2.4 and (k < 0.15 or k > 0.85): return None
        return paint('#c08010', '#ffe060', 0.7 - dy * 0.08, 10)
    radial_sprite(m.a, 12, 0, 7, flower)
    fruit = ["232", "343", "242"]
    ramp = ['#4a0a2a', '#8a1a4a', '#b83068', '#d85a88', '#f088a8']
    for y, row in enumerate(fruit):
        for x, ch in enumerate(row):
            m.a.put(19 + x, y, hex2(ramp[int(ch)]) + (255,))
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
    m.add(crossed([-0.17, 0.66, 0.0], 3 / 32, 3 / 32, 0.4, [19, 0, 22, 3]))
    return m

def barrel_cactus():
    m = Model('barrel_cactus', 10 + 10 + 6, budget=32); nz = Noise(2011, 2.0)
    ribbed(m.a, 0, 0, 10, 10, nz, ribs=4)
    for y in range(10):           # top: spines radiating, a crown of yellow-red flowers
        for x in range(10):
            dx, dy = x - 4.5, y - 4.5; r = math.hypot(dx, dy)
            k = (math.atan2(dy, dx) / (2 * math.pi) * 8) % 1
            f = 0.3 + 0.3 * (1 - r / 7) + (0.2 if abs(k - 0.5) < 0.15 else 0)
            col = paint(*CACTUS[:2], f, 10)
            if abs(k - 0.5) < 0.12 and r > 2: col = hex2(SPINE) + (255,)
            m.a.put(10 + x, y, col)
    def crown(dx, dy, r, ang):
        if r > 2.9 or r < 1.0: return None if r > 2.9 else hex2('#8a6a10') + (255,)
        return paint('#b82a14', '#ffc23a', 0.4 + r * 0.15 - dy * 0.05, 10)
    radial_sprite(m.a, 20, 0, 6, crown)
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

AGAVE = ('#2a4a4a', '#9ab8b0', '#b8ccc0')
def agave():
    m = Model('agave', 8 + 8, budget=32); nz = Noise(2031, 2.0)
    for s_ in range(2):
        for y in range(28):           # thick pointed leaf, toothed margin, dark terminal spine
            t = (27 - y) / 27; half = 3.4 * (1 - t ** 1.3)
            for x in range(8):
                dx = x - 3.5
                if abs(dx) > half + (0.6 if (y % 4 == 0 and 0.1 < t < 0.85) else 0): continue
                f = 0.25 + 0.4 * t - dx / max(half, .5) * 0.14 + nz(x + s_ * 9, y) * 0.06
                col = paint(AGAVE[0], AGAVE[1], f, 10)
                if t > 0.9: col = hex2('#3a2a1a') + (255,)
                m.a.put(8 * s_ + x, y, col)
    m.add(ring([0, 0, 8, 28], 6, 0.62, 0.26, 38, start=0))
    m.add(ring([8, 0, 16, 28], 5, 0.55, 0.24, 64, start=36))
    return m

def aloe_vera():
    m = Model('aloe_vera', 6 + 12, budget=32); nz = Noise(2041, 2.0)
    for y in range(24):              # fleshy leaf with pale speckles
        t = (23 - y) / 23; half = 2.6 * (1 - t ** 1.5)
        for x in range(6):
            dx = x - 2.5
            if abs(dx) > half: continue
            col = paint('#2a4a2a', '#8ab070', 0.25 + 0.4 * t - dx * 0.06 + nz(x, y) * 0.05, 10)
            if (x * 3 + y * 5) % 7 == 0 and 0.15 < t < 0.8: col = hex2('#c8d8b0') + (255,)
            m.a.put(x, y, col)
    bell = ["2", "3", "3", "4"]
    raceme(m.a, 6, 0, 12, 26, 6, bell, ['#7a3a08', '#b85a10', '#e07e1a', '#f4a030', '#ffcc5a'], nz)
    m.add(ring([0, 0, 6, 24], 7, 0.48, 0.19, 52, start=10))
    m.add(crossed([0.02, 0.2, 0.0], 12 / 32, 26 / 32, 0.6, [6, 0, 18, 26]))
    return m

def yucca():
    m = Model('yucca', 32 + 14, budget=32); nz = Noise(2051, 2.0)
    box = (0, 0, 32, 32)
    for i in range(16):              # stiff radiating leaves on one panel sprite
        ang = math.radians(20 + i * 140 / 15); ln = 12 + 4 * math.sin(i * 1.7)
        for k in range(int(ln)):
            x = 16 + math.cos(ang) * k; y = 31 - math.sin(ang) * k
            f = 0.3 + 0.45 * k / ln + (0.08 if i % 2 else 0)
            m.a.put(x, y, paint('#2a4a3a', '#a8c0a0', f, 10), box)
            if k < ln * 0.5: m.a.put(x + 0.6, y, paint('#2a4a3a', '#a8c0a0', f - 0.1, 10), box)
    bell = ["232", "343", "3.3"]
    raceme(m.a, 32, 0, 14, 30, 7, bell, ['#8a8470', '#c4bea8', '#e8e2cc', '#fbf8ec', '#ffffff'], nz)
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
    for i in range(70):              # a tangled ball of dry twigs
        a0 = r.uniform(0, 6.28); a1 = a0 + r.uniform(0.6, 1.6); rad = r.uniform(5, 13)
        for k in range(14):
            t = k / 13; ang = a0 + (a1 - a0) * t; rr = rad + math.sin(t * 3) * 2
            x, y = 16 + math.cos(ang) * rr, 16 + math.sin(ang) * rr * 0.9
            m.a.put(x, y, paint('#6a5032', '#d8bc8a', 0.4 + 0.4 * (1 - y / 32) + nz(x, y) * 0.1, 8))
    for k in range(3):
        a0 = k * math.pi / 3
        dx, dz = math.cos(a0) * 0.42, math.sin(a0) * 0.42
        m.add({'p': [[-dx, 0, -dz], [dx, 0, dz], [dx, 0.84, dz], [-dx, 0.84, -dz]], 'uv': [0, 0, 32, 32]})
    return m

def desert_marigold():
    m = Model('desert_marigold', 96 + 12 + 18); nz = Noise(2081, 2.5)
    SILVER = ('#5a6458', '#c8d0c0')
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
    for s_ in range(2):
        def head(dx, dy, r, ang, s_=s_):
            if r > 4.3: return None
            if r < 1.6: return paint('#a87808', '#f0c020', 0.65 - dy * 0.1, 8)
            k = (ang / (2 * math.pi) * 16 + s_ * 0.5) % 1
            if r > 3.4 and (k < 0.25 or k > 0.75): return None
            return paint('#c89a10', '#ffe24a', 0.6 + (r - 1.6) * 0.08 - dy * 0.04, 10)
        radial_sprite(m.a, 108 + 9 * s_, 0, 9, head)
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
    strap_leaf(m.a, 0, 0, 6, 28, nz)
    # a tall stem, the lower part bare with narrow leaves, a magenta spike of open flowers,
    # buds at the tip: painted on one spike sprite shown from two sides
    for y in range(H - 1, 1, -1):
        t = (H - 1 - y) / (H - 1)
        m.a.put(8 + 3, y, paint('#2e4a26', '#5e8a44', 0.3 + 0.5 * t, 8) if t < 0.45 else hex2('#7a2a4a') + (255,))   # painted: the spike is never tinted
    for i, y in enumerate(range(26, 2, -2)):
        t = (26 - y) / 24
        if t < 0.75:
            for dx in ((-2, -1) if i % 2 else (1, 2)):
                col = ['#7a1a5a', '#b8307e', '#e05aa8', '#f28ac6'][min(3, int((1 - t) * 3.4))]
                m.a.put(8 + 3 + dx, y, hex2(col) + (255,)); m.a.put(8 + 3 + dx, y - 1, hex2('#f4a8d6') + (255,))
        else:
            m.a.put(8 + 3 + (1 if i % 2 else -1), y, hex2('#8a3a5a') + (255,))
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
    yel = ['#7a5a08', '#b88a10', '#e8c020', '#f8dc4a', '#fff090']
    petal_sprite(m.a, 112, 0, 5, 6, yel, flare=0.7)
    for y in range(3):
        for x in range(3):
            m.a.put(117 + x, y, hex2('#6a7a2a' if (x, y) == (1, 1) else '#c8a820') + (255,))
    m.add(ring([96, 0, 112, 20], 4, 0.32, 0.3, 25, start=10), 'foliage')
    for (c, r) in heads:
        m.add(ring_at([c[0], c[1] - 0.02, c[2]], [112, 0, 117, 6], 3, 6 / 32, 6 / 32, 45, start=r.uniform(0, 90), out=0.5 / 32))
        m.add(tilted_quad([c[0], c[1] + 1.5 / 32, c[2]], 3 / 32, 0, 0, [117, 0, 120, 3]))
    return m

def mountain_avens():
    m = Model('mountain_avens', 96 + 10 + 9); nz = Noise(3061, 2.5)
    heads = head_points([1, 1, 0], (6, 10), 4, m, 3061, nz)
    for y in range(14):           # small oak-like crinkled leaf
        t = (13 - y) / 13; half = 4.3 * math.sin(math.pi * min(1, t ** 0.8)) ** 0.8
        for x in range(10):
            dx = x - 4.5
            if abs(dx) > half - (0.9 if y % 3 == 0 else 0): continue
            m.a.put(96 + x, y, paint(G_LEAF[0], G_LEAF[1], 0.3 + 0.4 * t - dx * 0.03 + nz(x, y) * 0.08 + (0.08 if abs(dx) < .6 else 0), 10))
    def flower(dx, dy, r, ang):
        if r > 4.3: return None
        if r < 1.4: return paint('#a88a10', '#f0d040', 0.6 - dy * 0.1, 8)
        k = (ang / (2 * math.pi) * 8) % 1
        if r > 3.0 and (k < 0.2 or k > 0.8): return None
        return paint('#b8b4a8', '#fdfcf6', 0.72 - dy * 0.05 - (0.15 if r < 2.0 else 0), 10)
    radial_sprite(m.a, 106, 0, 9, flower)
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
    for y in range(14):           # a cushion seen from above: tiny grey-green leaves, purple stars
        for x in range(14):
            dx, dy = x - 6.5, y - 6.5
            if dx * dx + dy * dy > 44: continue
            star = ((x * 5 + y * 3) % 7 == 0)
            if star or nz(x * 2, y * 2) > 0.5:
                m.a.put(x, y, paint('#5a1a5a', '#d86ad0', 0.6 - dy * 0.03 + (0.15 if star else 0), 8))
            else:
                m.a.put(x, y, paint('#2a4a32', '#7aa070', 0.45 + nz(x, y) * 0.3, 8))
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
    for (lx, ly, la, rad) in leaves:
        dx, dy = math.cos(la), math.sin(la)
        lr = ramp or G_LEAF
        span = int(math.ceil(leaf_w + 0.5))
        for k in range(int(leaf_len * 2) + 1):
            t = k / (leaf_len * 2)
            w = leaf_w * math.sin(math.pi * min(1, t * 1.1))
            if spiky and k % 2 == 0: w += 0.6
            for s_ in range(-span, span + 1):
                if abs(s_) > w + 0.3: continue
                px, py = lx + dx * t * leaf_len - dy * s_ * 0.6, ly + dy * t * leaf_len + dx * s_ * 0.6
                f = 0.42 + 0.45 * (1 - py / n) - 0.12 * (rad / (n / 2)) - (0.07 if s_ > 0 else -0.05) + nz(px, py) * 0.07 - dark
                if gloss and s_ == -1 and 0.3 < t < 0.6: f += 0.3
                a.put(x0 + px, y0 + py, paint(lr[0], lr[1], f, 12))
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
    accent_sprite(m.a, 44, 0, 10, 1043, 'bells', ['#8a3a82', '#d872c4', '#f6b2e6'], 6)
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

def round_leaf(a, x0, y0, n, nz, notch=True, ramp=None):
    """Kidney / round leaf seen from above, notch at the stalk, radiating veins."""
    ramp = ramp or G_LEAF; c = (n - 1) / 2
    for y in range(n):
        for x in range(n):
            dx, dy = x - c, y - c; r = math.hypot(dx, dy)
            if r > n / 2 - 0.3: continue
            if notch and dy > 0 and abs(dx) < 0.4 + dy * 0.45: continue
            vein = abs(math.atan2(dy, dx) * 5 / math.pi % 1 - 0.5) < 0.08
            f = 0.32 + 0.3 * (1 - r / (n / 2)) - dy * 0.04 + nz(x, y) * 0.06 + (0.1 if vein else 0)
            a.put(x0 + x, y0 + y, paint(ramp[0], ramp[1], f, 12))

def marsh_marigold():
    m = Model('marsh_marigold', 96 + 12 + 8); nz = Noise(4001, 2.5)
    heads = head_points([1, 1, 1], (9, 14), 5, m, 4001, nz)
    round_leaf(m.a, 96, 0, 12, nz)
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
    strap_leaf(m.a, 0, 0, 6, 24, nz)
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
    tall_blades(m, 32, 18, 4041, (14, 30), (1.0, 1.6), bend=10, ramp=('#3a5448', '#b8ccae'))   # painted blue-green
    m.add(panels(3, 1.0))
    return m

def sea_thrift():
    m = Model('sea_thrift', 96 + 7); nz = Noise(4051, 2.0)
    tall_blades(m, 32, 26, 4051, (3, 7), (1.0, 1.4), bend=6)       # dense cushion of fine leaves
    def pompom(dx, dy, r, ang):
        if r > 3.3: return None
        return paint('#a03a78', '#f6a8d6', 0.75 - dy * 0.08 - r * 0.06 + ((int(dx * 2) + int(dy * 2)) % 2) * 0.08, 10)
    radial_sprite(m.a, 96, 0, 7, pompom)
    m.add(panels(3, 1.0), 'grass')
    r = random.Random(4052)
    for i in range(3):
        a0 = i * 1.57 + r.uniform(-0.3, 0.3); rad = r.uniform(0.06, 0.18); h = r.uniform(0.38, 0.55)
        top = [math.cos(a0) * rad, h, math.sin(a0) * rad]
        m.add(stem_quads(m, [top[0] * 0.3, 0, top[2] * 0.3], top, width=1 / 32), 'foliage')
        m.add(crossed([top[0], top[1] - 1 / 32, top[2]], 7 / 32, 7 / 32, r.uniform(0, 3), [96, 0, 103, 7]))
    return m

SEA_HOLLY = ('#3a4a5e', '#b8c8d8')
def sea_holly():
    m = Model('sea_holly', 16 + 9, budget=32); nz = Noise(4061, 2.5)
    for y in range(24):           # spiny silver-blue leaf (painted)
        t = (23 - y) / 23; half = 6.4 * math.sin(math.pi * min(1, t ** 0.8)) ** 0.7
        lobe = 2.0 * abs(math.sin(y * 0.8)) if 0.1 < t < 0.9 else 0
        for x in range(16):
            dx = x - 7.5; w = half - lobe
            if abs(dx) > w + (0.9 if y % 3 == 0 and abs(abs(dx) - w) < 1.2 else 0): continue
            f = 0.3 + 0.4 * t - dx / max(half, .5) * 0.12 + nz(x, y) * 0.1 + (0.1 if abs(dx) < .7 else 0)
            m.a.put(x, y, paint(*SEA_HOLLY, f, 12))
    head = ["..3.3..", ".34543.", "3454543", ".45554.", "3454543", ".23432.", "2.2.2.2", "1.1.1.1", ".1...1."]
    ramp = ['#2a3a6a', '#4a5e9a', '#6a84c4', '#8aa4e0', '#aac2f2', '#d0e0ff']
    for y, row in enumerate(head):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(16 + x + 1, y, hex2(ramp[int(ch)]) + (255,))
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
def big_leaf(a, x0, y0, w, h, nz, shape='heart', holes=False, splits=False):
    """Large leaf, tip at the top of the sprite, stalk at the bottom: heart (elephant ear), oval
    (paddle) or monstera (holes and splits). Grey, tinted; veins from the midrib, lit left half."""
    cx = (w - 1) / 2; r = random.Random(w * h)
    hole_pts = [(r.uniform(-0.55, 0.55), r.uniform(0.25, 0.8)) for _ in range(5)] if holes else []
    for y in range(h):
        t = (h - 1 - y) / (h - 1)
        if shape == 'heart':
            half = (w / 2 - 0.5) * (math.sin(math.pi * min(1, (1 - t) ** 0.8 * 0.95 + 0.05)) if t > 0.15 else 0.9 - (0.15 - t) * 2)
        else:
            half = (w / 2 - 0.5) * math.sin(math.pi * min(1, 0.06 + 0.94 * t)) ** 0.7
        for x in range(w):
            dx = x - cx
            if abs(dx) > half: continue
            if shape == 'heart' and t < 0.12 and abs(dx) < (0.12 - t) * w * 1.4: continue      # the notch
            u = dx / max(half, 0.5)
            if splits and abs(u) > 0.55 and int((t + 0.08 * (1 if u > 0 else 0)) * 9) % 2 == 0 and 0.2 < t < 0.92: continue
            if any(abs(u - hx) < 0.09 and abs(t - hy) < 0.035 for hx, hy in hole_pts): continue
            vein = abs((t * 7 + abs(u) * 2.2) % 1 - 0.5) < 0.08 and abs(u) > 0.12
            f = 0.26 + 0.38 * t - u * 0.12 + nz(x, y * 0.6) * 0.06 + (0.07 if vein else 0) + (0.1 if abs(dx) < 0.7 else 0)
            a.put(x0 + x, y0 + y, paint(G_LEAF[0], G_LEAF[1], f, 12))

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
    big_leaf(m.a, 0, 0, 22, 24, nz, shape='heart', holes=True, splits=True)
    r = random.Random(5002)
    for i in range(5):
        yaw = i * 1.26 + r.uniform(-0.3, 0.3)
        leaf_on_stalk(m, [0, 0, 22, 24], [0, 0, 0], yaw, r.uniform(0.25, 0.55), r.uniform(55, 75), 22 / 32, 24 / 32)
    return m

def elephant_ear():
    m = Model('elephant_ear', 20, budget=32); nz = Noise(5011, 2.5)
    big_leaf(m.a, 0, 0, 20, 24, nz, shape='heart')
    r = random.Random(5012)
    for i in range(4):
        yaw = i * 1.57 + r.uniform(-0.3, 0.3)
        # the blade hangs from its stalk, tip down and out: a tilt past horizontal
        leaf_on_stalk(m, [0, 0, 20, 24], [0, 0, 0], yaw, r.uniform(0.6, 0.85), r.uniform(105, 125), 20 / 32, 24 / 32)
    return m

def bird_of_paradise():
    m = Model('bird_of_paradise', 10 + 12, budget=32); nz = Noise(5021, 2.5)
    big_leaf(m.a, 0, 0, 10, 26, nz, shape='oval')
    crest = ["......2...", ".....233..", "....2343..", "3..23443.5", "33234445.5", ".3322255..", "..11112...", "...1111...",
             "....11....", "....1....."]
    ramp = ['#3a4a3a', '#6a7a6a', '#e86a14', '#f48a1a', '#ffb02a', '#3a5ad8']
    for y, row in enumerate(crest):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(10 + x + 1, y, hex2(ramp[int(ch)]) + (255,))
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
    big_leaf(m.a, 0, 0, 12, 30, nz, shape='oval')
    for i, y in enumerate(range(2, 28, 4)):     # zigzag red bracts with yellow lips, alternating sides
        side = 1 if i % 2 else -1
        for k in range(5):
            for j in range(3):
                x = 12 + 3 + side * (k * 0.6) + j * 0.5
                col = '#c81e24' if k < 4 else '#f2c42a'
                if j == 0: col = '#8a1418'
                m.a.put(x, y + j + k * 0.3, hex2(col) + (255,))
    for y in range(28):
        m.a.put(12 + 3, y, hex2('#4a6a2a') + (255,))
    m.add(ring([0, 0, 12, 30], 4, 0.9, 0.38, 72, start=20), 'foliage')
    top = [0.03, 1.35, 0.0]
    m.add(stem_quads(m, [0, 0, 0], [0.02, 0.5, 0.0]), 'foliage')
    m.add(crossed([0.02, 0.5, 0.0], 8 / 32, 28 / 32, 0.4, [12, 0, 20, 28]))
    return m

def bromeliad():
    m = Model('bromeliad', 6 + 4, budget=32); nz = Noise(5041, 2.0)
    strap_leaf(m.a, 0, 0, 6, 24, nz)
    for y in range(10):           # a red bract, pointed
        t = (9 - y) / 9
        for x in range(4):
            if abs(x - 1.5) > 1.8 * (1 - t ** 1.2) + 0.2: continue
            m.a.put(6 + x, y, paint('#6a0a18', '#f04050', 0.45 + 0.35 * t - (x - 1.5) * 0.08, 10))
    m.add(ring([0, 0, 6, 24], 5, 0.5, 0.2, 32, start=0), 'foliage')
    m.add(ring([0, 0, 6, 24], 4, 0.42, 0.2, 62, start=36), 'foliage')
    m.add(ring([6, 0, 10, 10], 4, 10 / 32, 4 / 32, 78, start=20, lift=0.06))
    return m

def orchid():
    m = Model('orchid', 10 + 8, budget=32); nz = Noise(5051, 2.5)
    big_leaf(m.a, 0, 0, 10, 16, nz, shape='oval')
    flower = ["..1..1..", ".12..21.", "1222.221", "12233221", ".133331.", "..1441..", "...44...", "........"]
    ramp = ['#7a3a6a', '#f4e8f2', '#fbf4fa', '#e88ac8', '#b02878']
    for y, row in enumerate(flower):
        for x, ch in enumerate(row):
            if ch != '.': m.a.put(10 + x, y, hex2(ramp[int(ch)]) + (255,))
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
