"""Generates the cave crystal models in the blocky style: square columns rising in tiers, each
narrower than the one under it up to a small point, leaning satellites around a main column, and
a collar of plates tipped outwards at the foot. Every part is a box (a voxel look), turned freely.

Painted in neutral grey so one texture serves every crystal type: a type is the same model
tinted with its own colour (the block's `tint`) and glowing with its own light
(`light(color: ..)`). The painting: soft growth chevrons and streaks on the sides, edges that
brighten in two steps, concentric rings on each tier's top. The alpha channel makes it translucent:
clear in the heart of a face, denser at the edges and towards the root, like cut glass (the
engine needs a translucent pass for non-liquid blocks, ADR 0017's planned `TRANSLUCENT`).

Authored for a floor (growing up +Y from the cell's bottom face, centred in the cell); a ceiling
flips it, a wall turns it. It turns by quarter turns only (like the terrain's random rotation),
so the whole square of the cell is its room; roots sink at most 1/4 block into the supporting
block, so a tilted column shows no gap at its foot. 32 px per block, like every block texture.

Five shapes at five growth stages each (`crystal_spire_1` a seed of crystal, `crystal_spire_5`
fully grown); the stages double as sizes for world generation.

Writes target/crystals/ (git-ignored): per model a grey atlas, the triangles as JSON, a
Blockbench file (free format, mesh elements), and preview renders (`sizes.png`, `lineup.png`, `closeup.png`, `hero.png`).

    python tools/crystals/crystals.py
"""
import base64
import io
import json
import math
import os
import random
import sys
import uuid

import numpy as np
from PIL import Image, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, os.path.join(REPO, 'tools', 'plants'))
from soft import Noise  # noqa: E402

OUT = os.path.join(REPO, 'target', 'crystals')
PX = 32                     # texels per block
MAX_SINK = 0.25             # how deep a root may go into the supporting block
STEPS = 24                  # close quantised grey values: soft transitions
G = 1 / 16                  # sizes are written in sixteenths of a block


# ---- small vector helpers ------------------------------------------------------------------------
def v(*c): return np.array(c, dtype=float)
def norm(a): return a / np.linalg.norm(a)


def basis(axis):
    helper = v(1, 0, 0) if abs(axis[0]) < 0.9 else v(0, 0, 1)
    u = norm(np.cross(helper, axis))
    return u, np.cross(axis, u)


def direction(tilt_deg, azimuth_deg):
    t, a = math.radians(tilt_deg), math.radians(azimuth_deg)
    return v(math.sin(t) * math.cos(a), math.cos(t), math.sin(t) * math.sin(a))


# ---- geometry ------------------------------------------------------------------------------------
class Face:
    """A quad: p0 bottom-left, p1 bottom-right, p2 top-right, p3 top-left, seen from outside;
    `w`, `h` its size in texels; `along` the height along its column (0 root, 1 point) at its
    bottom and top edges, for the painting."""
    def __init__(self, pts, normal, kind, along, seed):
        self.pts, self.n, self.kind, self.along, self.seed = pts, normal, kind, along, seed
        self.w = max(1, round(np.linalg.norm(pts[1] - pts[0]) * PX))
        self.h = max(1, round(np.linalg.norm(pts[3] - pts[0]) * PX))


class Model:
    def __init__(self, name, budget, note):
        self.name, self.budget, self.note = name, budget, note
        self.faces = []
        self.seed = 0
        self.scale = 1.0

    def _at(self, xz):
        """A position on the cell's floor, scaled about the cell's centre."""
        return (0.5 + (xz[0] - 0.5) * self.scale, 0.5 + (xz[1] - 0.5) * self.scale)

    def _box(self, base, a, u, w, hu, hw, height, kind, along0, along1, sides=True):
        """A box standing on `base` along axis `a`: its four sides and its top (its bottom is
        always against the rock or the tier under it)."""
        top = base + a * height
        if sides:
            for n, half_n, half_r in ((u, hu, hw), (w, hw, hu), (-u, hu, hw), (-w, hw, hu)):
                r = np.cross(a, n)
                p0 = base + n * half_n - r * half_r
                p1 = base + n * half_n + r * half_r
                self.seed += 1
                self.faces.append(Face([p0, p1, p1 + a * height, p0 + a * height], n, kind,
                                       (along0, along1), self.seed))
        r = np.cross(u, a)
        self.seed += 1
        self.faces.append(Face([top - r * hw - u * hu, top + r * hw - u * hu,
                                top + r * hw + u * hu, top - r * hw + u * hu], a, kind + '_top',
                               (along1, along1), self.seed))

    def column(self, xz, tilt, azimuth, tiers, spin=0.0, shift=None):
        """A crystal: `tiers` of (width, height) in sixteenths, each standing centred on the one
        under it (or moved by `shift[i]` sixteenths across), along an axis tilted by `tilt`
        degrees towards `azimuth`, turned by `spin` about it."""
        a = direction(tilt, azimuth)
        u0, w0 = basis(a)
        s = math.radians(spin)
        u = u0 * math.cos(s) + w0 * math.sin(s)
        w = np.cross(a, u)
        xz = self._at(xz)
        tiers = [(tw * self.scale, th * self.scale) for tw, th in tiers]
        half = tiers[0][0] * G / 2
        drop = half * math.sqrt(2) * math.sin(math.radians(tilt)) + 1 / 64
        base = v(xz[0], -drop, xz[1])
        total = sum(h for _, h in tiers) * G
        at = 0.0
        for i, (width, height) in enumerate(tiers):
            if shift and i and shift[i]:
                base = base + u * shift[i][0] * G + w * shift[i][1] * G
            hh = height * G
            self._box(base, a, u, w, width * G / 2, width * G / 2, hh, 'side',
                      at / total, (at + hh) / total)
            base = base + a * hh
            at += hh

    def plate(self, xz, tilt, azimuth, width, thick, length):
        """A plate of the collar: a flat box at the foot, tipped outwards by `tilt` degrees."""
        a = direction(tilt, azimuth)
        out = v(math.cos(math.radians(azimuth)), 0, math.sin(math.radians(azimuth)))
        # Its thin side faces outwards and upwards, its broad face along the azimuth's tangent.
        u = norm(out - a * np.dot(out, a))
        w = np.cross(a, u)
        xz = self._at(xz)
        width, thick, length = width * self.scale, thick * self.scale, length * self.scale
        drop = thick * G * math.sin(math.radians(tilt)) + width * G / 2 * 0.1 + 1 / 64
        base = v(xz[0], -drop, xz[1])
        self._box(base, a, u, w, thick * G / 2, width * G / 2, length * G, 'plate', 0.05, 0.35)

    def triangles(self):
        return 2 * len(self.faces)

    def check(self):
        """The cell rules: inside the cell's square (which a quarter turn keeps), at most one block
        tall, roots at most MAX_SINK deep."""
        pts = np.array([p for f in self.faces for p in f.pts])
        reach = np.max(np.abs(pts[:, [0, 2]] - 0.5))
        problems = []
        if reach > 0.5 + 1e-6:
            problems.append(f'reaches {reach:.3f} from the centre')
        if pts[:, 1].max() > 1 + 1e-6:
            problems.append(f'top {pts[:, 1].max():.3f}')
        if pts[:, 1].min() < -MAX_SINK - 1e-6:
            problems.append(f'root {pts[:, 1].min():.3f}')
        if self.triangles() > self.budget:
            problems.append(f'{self.triangles()} triangles over {self.budget}')
        return reach, pts[:, 1].max(), problems


# ---- the models ----------------------------------------------------------------------------------
# Five shapes, five growth stages each (`crystal_spire_1`, a seed of crystal, to `crystal_spire_5`,
# fully grown). The stages of one shape are one crystal growing: every part is drawn once from the
# shape's seed, at a fixed place; a stage shows the parts that have appeared by then (satellites
# one by one, spread around; the needles last), all scaled by the stage's size. The stages also
# serve as sizes: world generation may place any stage. The largest stages are shrunk until they
# fit the cell.
#
# Budgets: every box costs 10 triangles (four sides and a top). Crystals are far rarer than plants
# (a few percent of one cave biome's surfaces, against ten percent of the meadow for grass), so
# they take more than the plants' 16-48: up to 160 for a large crystal. My call, not measured: the
# G4 model-rendering measurements decide.
SIZES = [0.55, 0.70, 0.85, 1.00, 1.15]
SPREAD = [0, 2, 4, 1, 3, 5, 6]     # the order in which slots around a core fill: spread out first


def jit(rng, x, amount):
    return x + rng.uniform(-amount, amount)


def slots(rng, n, radius, tilt, start=None):
    """n places around the core, drawn once: (x, z, tilt, azimuth, spin), in filling order."""
    start = rng.uniform(0, 360) if start is None else start
    out = []
    for j in range(n):
        az = start + 360 * j / n + rng.uniform(-10, 10)
        out.append((0.5 + radius * math.cos(math.radians(az)), 0.5 + radius * math.sin(math.radians(az)),
                    tilt + rng.uniform(-3, 3), az, rng.uniform(0, 90)))
    order = [i for i in SPREAD if i < n]
    return [out[i] for i in order]


def plates(m, rng, n_max, count, radius, tilt, size):
    """The collar: n_max plates drawn once, the first `count` shown."""
    start = rng.uniform(0, 360)
    drawn = []
    for j in range(n_max):
        az = start + 360 * j / n_max + rng.uniform(-12, 12)
        drawn.append((az, tilt + rng.uniform(-8, 8), size[0] + rng.choice((-1, 0, 0, 1)), size[2] + rng.choice((-1, 0, 1))))
    for j in [i for i in SPREAD if i < n_max][:count]:
        az, t, w, ln = drawn[j]
        m.plate((0.5 + radius * math.cos(math.radians(az)), 0.5 + radius * math.sin(math.radians(az))), t, az, w, size[1], ln)


def spire(m, rng, k):
    core = [(jit(rng, 6, 0.5), jit(rng, 7, 1)), (4, jit(rng, 3, 0.5)), (2, jit(rng, 4, 1))]
    spin = 45 + rng.uniform(-10, 10)
    sats = slots(rng, 5, 2.8 * G, jit(rng, 24, 4))
    tiers = [[(3, jit(rng, 6, 1)), (1.5, 3)] if j % 2 else [(2.5, jit(rng, 5, 1)), (1, 2)] for j in range(5)]
    m.column((0.5, 0.5), 0, 0, core if k >= 1 else core[:2], spin=spin)
    for j, (x, z, t, az, sp) in enumerate(sats[:[2, 3, 4, 4, 5][k]]):
        m.column((x, z), t, az, tiers[j] if k >= 2 else tiers[j][:1], spin=sp)
    plates(m, rng, 4, [0, 1, 2, 3, 3][k], 2.5 * G, 76, (6, 2, 3.5))


def cluster(m, rng, k):
    core_at = (jit(rng, 0.47, 0.03), jit(rng, 0.52, 0.03))
    core_lean = (jit(rng, 8, 4), rng.uniform(0, 360))
    core = [(5, jit(rng, 7, 1)), (3, 3), (1.5, jit(rng, 3, 1))]
    spin = rng.uniform(0, 90)
    start = rng.uniform(0, 360)
    others = []
    for i in range(5):
        az = start + 72 * i + rng.uniform(-20, 20)
        r = rng.uniform(0.10, 0.15)
        width = max(2.0, 4.2 - 0.5 * i + rng.uniform(-0.3, 0.3))
        others.append(((0.5 + r * math.cos(math.radians(az)), 0.5 + r * math.sin(math.radians(az))),
                       18 + 9 * i + rng.uniform(-4, 4), az,
                       [(width, jit(rng, 2 + width, 0.8)), (max(1.0, width / 2), jit(rng, 2.5, 0.5))],
                       rng.uniform(0, 90)))
    m.column(core_at, core_lean[0], core_lean[1], core if k >= 1 else core[:2], spin=spin)
    for xz, t, az, tiers, sp in others[:[1, 2, 3, 4, 5][k]]:
        m.column(xz, t, az, tiers if k >= 2 else tiers[:1], spin=sp)
    plates(m, rng, 3, [0, 1, 2, 3, 3][k], 2.5 * G, 76, (6, 2, 3.5))


def bloom(m, rng, k):
    core = [(4, jit(rng, 5, 1)), (2, jit(rng, 3, 0.5))]
    spin = rng.uniform(0, 90)
    petals = slots(rng, 7, 1.4 * G, jit(rng, 38, 4))
    tiers = [[(3, jit(rng, 6, 1)), (1.5, 3)] if j % 2 == 0 else [(2.5, jit(rng, 5, 1))] for j in range(7)]
    m.column((0.5, 0.5), 0, 0, core, spin=spin)
    for j, (x, z, t, az, sp) in enumerate(petals[:[3, 4, 5, 6, 7][k]]):
        m.column((x, z), t, az, tiers[j] if k >= 2 else tiers[j][:1], spin=sp)
    plates(m, rng, 2, [0, 0, 1, 2, 2][k], 1.6 * G, 78, (5, 2, 3))


def shard(m, rng, k):
    lean = rng.uniform(0, 360)
    core = [(4, jit(rng, 6, 1)), (2.5, 3), (1, jit(rng, 2, 0.5))]
    tilt, spin = jit(rng, 10, 4), rng.uniform(0, 90)
    comps = []
    for i in range(3):
        az = lean + 180 + (i - 0.5) * 80 + rng.uniform(-20, 20)
        comps.append(((0.5 + 0.11 * math.cos(math.radians(az)), 0.5 + 0.11 * math.sin(math.radians(az))),
                      34 + 10 * i, az, [(2.5 - 0.4 * i, jit(rng, 5 - i, 0.8))] + ([(1, 2)] if i < 2 else []),
                      rng.uniform(0, 90)))
    plate_az = rng.uniform(0, 360)
    m.column((0.48, 0.50), tilt, lean, core if k >= 1 else core[:2], spin=spin)
    for xz, t, az, tiers, sp in comps[:[0, 1, 1, 2, 3][k]]:
        m.column(xz, t, az, tiers if k >= 3 else tiers[:1], spin=sp)
    if k >= 2:
        m.plate((0.5 + 0.12 * math.cos(math.radians(plate_az)), 0.5 + 0.12 * math.sin(math.radians(plate_az))),
                76, plate_az, 5, 2, 3.5)


def bud(m, rng, k):
    core = [(3, jit(rng, 4, 0.8)), (1.5, jit(rng, 2, 0.5))]
    tilt, lean, spin = jit(rng, 8, 4), rng.uniform(0, 360), rng.uniform(0, 90)
    sides = []
    for i in range(2):
        az = lean + 140 + 100 * i + rng.uniform(-20, 20)
        sides.append(((0.5 + 0.10 * math.cos(math.radians(az)), 0.5 + 0.10 * math.sin(math.radians(az))),
                      40 + rng.uniform(-6, 6), az, [(2, jit(rng, 3, 0.5))] + ([(1, 1.5)] if i == 0 else []),
                      rng.uniform(0, 90)))
    m.column((0.50, 0.50), tilt, lean, core if k >= 1 else core[:1], spin=spin)
    for xz, t, az, tiers, sp in sides[:[0, 1, 1, 2, 2][k]]:
        m.column(xz, t, az, tiers if k >= 3 else tiers[:1], spin=sp)


SHAPES = [
    ('crystal_spire', spire, 160, 101, 'a tall tiered column, a ring of leaning satellites, a collar'),
    ('crystal_cluster', cluster, 160, 202, 'a leaning group of tiered columns of every size, a collar'),
    ('crystal_bloom', bloom, 160, 303, 'columns opening like petals around a core, for walls and ceilings'),
    ('crystal_shard', shard, 96, 404, 'a tiered column and its leaning companions, a plate'),
    ('crystal_bud', bud, 56, 505, 'little tiered points, for scattering densely'),
]


def build(name, fn, budget, seed, note, k):
    """Stage k of a shape: the same seed at every stage (one crystal growing); the scale shrinks
    by 3 % steps until the cell rules hold."""
    scale = SIZES[k]
    while True:
        m = Model(f'{name}_{k + 1}', budget, note)
        m.scale = scale
        fn(m, random.Random(seed), k)
        reach, top, problems = m.check()
        if (reach <= 0.5 and top <= 1.0) or scale < 0.3:
            return m
        scale *= 0.97



# ---- painting and atlas --------------------------------------------------------------------------
def quant(val, alpha=1.0):
    """A grey value on STEPS close steps and an alpha on 8: soft transitions, clean pixels."""
    val = max(0.0, min(1.0, val))
    q = round(val * STEPS) / STEPS
    g = int(round(255 * q))
    a = int(round(255 * round(max(0.0, min(1.0, alpha)) * 8) / 8))
    # A barely cool shift in the shadows, warm in the lights: survives any tint.
    return (max(0, g - 2 + int(4 * q)), g, min(255, g + 2 - int(4 * q)), a)


def rim_of(w, h, x, y, bottom=False):
    """1 on the face's edge, 0.45 one texel in, 0 deeper: an edge that brightens in two steps."""
    d = min(x, w - 1 - x, y, *((h - 1 - y,) if bottom else ()))
    return 1.0 if d == 0 else 0.45 if d == 1 else 0.0


def paint_side(face, x, y):
    """A gradient from a denser root to a clear bright point, faint streaks, soft growth chevrons,
    edges that brighten and thicken like the rim of a glass."""
    w, h = face.w, face.h
    nz = Noise(face.seed, cell=3.0)
    rng = random.Random(face.seed)
    a0, a1 = face.along
    along = a0 + (a1 - a0) * (1 - (y + 0.5) / h)
    val = 0.60 + 0.28 * along ** 0.9
    streak = nz(x, y, 0.6, 3.0)
    val += 0.025 * streak
    if w >= 5 and h >= 8:                                   # stacked growth chevrons, soft
        period = 6 + rng.randint(0, 1)
        phase = (y - 0.8 * abs(x - (w - 1) / 2) + rng.randint(0, period)) % period
        val -= 0.04 * max(0.0, 1 - abs(phase - 1.0) / 1.2)
        val += 0.02 * max(0.0, 1 - abs(phase - 2.4) / 1.0)
    rim = rim_of(w, h, x, y)
    val += 0.09 * rim
    alpha = 0.42 + 0.22 * (1 - along) + 0.04 * streak + 0.36 * rim
    return quant(val, min(alpha, 0.94))


def paint_top(face, x, y):
    """Concentric rings, softly: a light dense rim, a clearer ring, a light heart."""
    w, h = face.w, face.h
    r = min(x, y, w - 1 - x, h - 1 - y)
    if min(w, h) <= 4:
        return quant(0.90, 0.80)            # a needle's point: one value, never a hole
    val = {0: 0.92, 1: 0.84}.get(r, 0.88 if r % 2 == 0 else 0.85)
    alpha = {0: 0.92, 1: 0.70}.get(r, 0.58)
    return quant(val, alpha)


def paint_plate(face, x, y):
    w, h = face.w, face.h
    nz = Noise(face.seed, cell=2.5)
    t = 1 - (y + 0.5) / h
    val = 0.58 + 0.10 * t + 0.025 * nz(x, y, 1.0, 2.5)
    rim = rim_of(w, h, x, y) if w > 3 else 0.0
    return quant(val + 0.07 * rim, 0.80 + 0.12 * rim)


def paint(face, img, U, V):
    fn = {'side': paint_side, 'side_top': paint_top, 'plate': paint_plate, 'plate_top': paint_plate}[face.kind]
    px = img.load()
    for y in range(-1, face.h + 1):
        for x in range(-1, face.w + 1):
            cx, cy = min(max(x, 0), face.w - 1), min(max(y, 0), face.h - 1)   # margin = edge texel
            px[U + 1 + x, V + 1 + y] = fn(face, cx, cy)


def pack(faces, width):
    order = sorted(range(len(faces)), key=lambda i: -(faces[i].h + 2))
    places, x, y, row = {}, 0, 0, 0
    for i in order:
        w, h = faces[i].w + 2, faces[i].h + 2
        if x + w > width:
            x, y, row = 0, y + row, 0
        places[i] = (x, y)
        x, row = x + w, max(row, h)
    height = 1
    while height < y + row:
        height *= 2
    return places, height


def build_atlas(model):
    """Every face its own sprite (1 px margin), shelf-packed in the smallest power-of-two atlas."""
    faces = model.faces
    width, (places, height) = min(((w, pack(faces, w)) for w in (32, 64, 128)), key=lambda c: c[0] * c[1][1])
    img = Image.new('RGBA', (width, height), (0, 0, 0, 0))
    uvs = []
    for i, f in enumerate(faces):
        U, V = places[i]
        paint(f, img, U, V)
        uvs.append([(U + 1, V + 1 + f.h), (U + 1 + f.w, V + 1 + f.h), (U + 1 + f.w, V + 1), (U + 1, V + 1)])
    return img, uvs


# ---- outputs -------------------------------------------------------------------------------------
def uid(s): return str(uuid.uuid5(uuid.NAMESPACE_URL, 'mossholm-crystals:' + s))


def bbmodel(model, img, uvs):
    buf = io.BytesIO()
    img.save(buf, 'PNG')
    verts, faces = {}, {}
    for fi, (f, uv) in enumerate(zip(model.faces, uvs)):
        keys, fuv = [], {}
        for p, t in zip(f.pts, uv):
            k = f'v{len(verts)}'
            verts[k] = [round((p[0] - 0.5) * 16, 4), round(p[1] * 16, 4), round((p[2] - 0.5) * 16, 4)]
            fuv[k] = [round(t[0], 4), round(t[1], 4)]
            keys.append(k)
        faces[f'f{fi}'] = {'uv': fuv, 'vertices': keys, 'texture': 0}
    el = {'name': model.name, 'color': 0, 'origin': [0, 0, 0], 'rotation': [0, 0, 0],
          'shading': 'flat', 'export': True, 'visibility': True, 'locked': False,
          'render_order': 'default', 'allow_mirror_modeling': False,
          'vertices': verts, 'faces': faces, 'type': 'mesh', 'uuid': uid(model.name)}
    W, H = img.size
    return {
        'meta': {'format_version': '5.0', 'model_format': 'free', 'box_uv': False},
        'name': model.name, 'resolution': {'width': W, 'height': H}, 'elements': [el],
        'outliner': [el['uuid']],
        'textures': [{'name': f'{model.name}.png', 'uuid': uid('tex:' + model.name), 'internal': True,
                      'width': W, 'height': H, 'uv_width': W, 'uv_height': H,
                      'source': 'data:image/png;base64,' + base64.b64encode(buf.getvalue()).decode()}],
    }


def mesh_json(model, img, uvs):
    tris = []
    for f, uv in zip(model.faces, uvs):
        for i in range(1, len(f.pts) - 1):
            idx = (0, i, i + 1)
            tris.append({'p': [[round(float(c), 5) for c in f.pts[k]] for k in idx],
                         'uv': [[round(uv[k][0] / img.size[0], 5), round(uv[k][1] / img.size[1], 5)] for k in idx],
                         'n': [round(float(c), 5) for c in f.n]})
    return {'atlas': f'{model.name}.png', 'atlas_size': list(img.size), 'triangles': tris}


# ---- preview renderer ----------------------------------------------------------------------------
# Not the game's renderer: an approximation of the toon terrain (flat facets, three light bands,
# block light by colour) to judge shapes and values before an engine model kind exists.
TYPES = [
    ('neutral', None),
    ('amethyst', '#a77bff'),
    ('rose quartz', '#ff9cc8'),
    ('citrine', '#ffc653'),
    ('emerald', '#45e09a'),
    ('sapphire', '#5aa2ff'),
    ('ruby', '#ff4f66'),
    ('frost quartz', '#cfeeff'),
]


def hexc(c):
    return np.array([int(c[i:i + 2], 16) for i in (1, 3, 5)], dtype=float) / 255 if c else np.ones(3)


class Mesh:
    """Triangles in world space, each with uv in a texture, a normal and a material."""
    def __init__(self):
        self.tris = []

    def add(self, p, uv, n, tex, mat):
        self.tris.append((np.array(p, dtype=float), np.array(uv, dtype=float), np.array(n, dtype=float), tex, mat))


def place_model(mesh, model, uvs, tex, mat, at, yaw=0.0, mount='floor'):
    """Adds `model` at block `at` (its cell's minimum corner), turned by yaw, mounted on a floor,
    a ceiling, or a wall facing +Z."""
    cy, sy = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))

    def tf(p, is_dir=False):
        x, y, z = (p[0], p[1], p[2]) if is_dir else (p[0] - 0.5, p[1], p[2] - 0.5)
        x, z = x * cy - z * sy, x * sy + z * cy
        if mount == 'ceiling':
            y, z = -y, -z
            off = v(0.5, 1.0, 0.5)
        elif mount == 'wall':   # up becomes +Z, out of a wall on the cell's -Z face
            y, z = -z, y
            off = v(0.5, 0.5, 0.0)
        else:
            off = v(0.5, 0.0, 0.5)
        r = v(x, y, z)
        return r if is_dir else r + off + v(*at)

    W, H = tex.size
    for f, uv in zip(model.faces, uvs):
        n = tf(f.n, True)
        for i in range(1, len(f.pts) - 1):
            idx = (0, i, i + 1)
            mesh.add([tf(f.pts[k]) for k in idx], [(uv[k][0] / W, uv[k][1] / H) for k in idx], n, tex, mat)


def add_block_faces(mesh, at, tex, faces=('up', 'north', 'east', 'west', 'south', 'down')):
    x, y, z = at
    quads = {
        'up': ([(x, y + 1, z), (x + 1, y + 1, z), (x + 1, y + 1, z + 1), (x, y + 1, z + 1)], (0, 1, 0)),
        'down': ([(x, y, z + 1), (x + 1, y, z + 1), (x + 1, y, z), (x, y, z)], (0, -1, 0)),
        'south': ([(x, y, z + 1), (x + 1, y, z + 1), (x + 1, y + 1, z + 1), (x, y + 1, z + 1)], (0, 0, 1)),
        'north': ([(x + 1, y, z), (x, y, z), (x, y + 1, z), (x + 1, y + 1, z)], (0, 0, -1)),
        'east': ([(x + 1, y, z + 1), (x + 1, y, z), (x + 1, y + 1, z), (x + 1, y + 1, z + 1)], (1, 0, 0)),
        'west': ([(x, y, z), (x, y, z + 1), (x, y + 1, z + 1), (x, y + 1, z)], (-1, 0, 0)),
    }
    uv = [(0, 1), (1, 1), (1, 0), (0, 0)]
    for name in faces:
        q, n = quads[name]
        mesh.add([q[0], q[1], q[2]], [uv[0], uv[1], uv[2]], n, tex, {'kind': 'stone'})
        mesh.add([q[0], q[2], q[3]], [uv[0], uv[2], uv[3]], n, tex, {'kind': 'stone'})


def toon(ndl):
    return np.where(ndl < 0.12, 0.55, np.where(ndl < 0.5, 0.78, 1.0))


def render(mesh, eye, target, size, fov=32, scene='studio', lights=(), ss=2):
    """Opaque triangles first with a depth buffer, then the crystals' faces, front and back, from
    the farthest to the nearest, blended by their texture's alpha without writing depth."""
    Wp, Hp = size[0] * ss, size[1] * ss
    eye = v(*eye)
    fwd = norm(v(*target) - eye)
    right = norm(np.cross(fwd, v(0, 1, 0)))
    up = np.cross(right, fwd)
    f = 1 / math.tan(math.radians(fov) / 2)
    aspect = Wp / Hp
    color = np.zeros((Hp, Wp, 3))
    emis = np.zeros((Hp, Wp, 3))
    depth = np.full((Hp, Wp), np.inf)
    yy = np.linspace(0, 1, Hp)[:, None, None]
    if scene == 'studio':
        color[:] = (v(0.23, 0.25, 0.30) * (1 - yy) + v(0.14, 0.15, 0.19) * yy)
    else:
        color[:] = (v(0.035, 0.04, 0.07) * (1 - yy) + v(0.015, 0.015, 0.03) * yy)
    key = norm(v(-0.45, 0.85, 0.55))
    tex_cache = {}

    def raster(P, UV, tex):
        rel = P - eye
        xv, yv, zv = rel @ right, rel @ up, rel @ fwd
        if np.any(zv < 0.05):
            return None
        sx = (xv * f / aspect / zv * 0.5 + 0.5) * Wp
        sy = (0.5 - yv * f / zv * 0.5) * Hp
        x0, x1 = int(max(0, math.floor(sx.min()))), int(min(Wp - 1, math.ceil(sx.max())))
        y0, y1 = int(max(0, math.floor(sy.min()))), int(min(Hp - 1, math.ceil(sy.max())))
        if x0 > x1 or y0 > y1:
            return None
        gx, gy = np.meshgrid(np.arange(x0, x1 + 1) + 0.5, np.arange(y0, y1 + 1) + 0.5)
        d = (sy[1] - sy[2]) * (sx[0] - sx[2]) + (sx[2] - sx[1]) * (sy[0] - sy[2])
        if abs(d) < 1e-12:
            return None
        b0 = ((sy[1] - sy[2]) * (gx - sx[2]) + (sx[2] - sx[1]) * (gy - sy[2])) / d
        b1 = ((sy[2] - sy[0]) * (gx - sx[2]) + (sx[0] - sx[2]) * (gy - sy[2])) / d
        b2 = 1 - b0 - b1
        inside = (b0 >= -1e-6) & (b1 >= -1e-6) & (b2 >= -1e-6)
        z = 1 / (b0 / zv[0] + b1 / zv[1] + b2 / zv[2])
        m = inside & (z < depth[y0:y1 + 1, x0:x1 + 1])
        if not m.any():
            return None
        u = (b0 * UV[0, 0] / zv[0] + b1 * UV[1, 0] / zv[1] + b2 * UV[2, 0] / zv[2]) * z
        w = (b0 * UV[0, 1] / zv[0] + b1 * UV[1, 1] / zv[1] + b2 * UV[2, 1] / zv[2]) * z
        if id(tex) not in tex_cache:
            tex_cache[id(tex)] = np.asarray(tex.convert('RGBA'), dtype=float) / 255
        T = tex_cache[id(tex)]
        th, tw = T.shape[:2]
        texel = T[np.clip((w * th).astype(int), 0, th - 1), np.clip((u * tw).astype(int), 0, tw - 1)]
        wp = (b0[..., None] * P[0] / zv[0] + b1[..., None] * P[1] / zv[1] + b2[..., None] * P[2] / zv[2]) * z[..., None]
        return (slice(y0, y1 + 1), slice(x0, x1 + 1)), m, z, texel, wp

    def block_light(wp):
        lit = np.zeros(wp.shape)
        for pos, col, level in lights:
            dist = np.abs(wp - v(*pos)).sum(-1)            # taxicab, like a flood fill
            lit = np.maximum(lit, ((np.clip(level - dist, 0, 15) / 15) ** 1.5)[..., None] * col)
        return lit

    crystals = []
    for P, UV, N, tex, mat in mesh.tris:
        if mat['kind'] == 'crystal':
            crystals.append((P, UV, N, tex, mat))
            continue
        r = raster(P, UV, tex)
        if r is None:
            continue
        win, m, z, texel, wp = r
        band = float(toon(np.array(max(0.0, float(np.dot(N, key))))))
        albedo = texel[..., :3]
        if scene == 'studio':
            c = albedo * (0.30 + 0.70 * band) * v(1.0, 0.98, 0.95)
        else:
            c = albedo * (v(0.05, 0.06, 0.10) + block_light(wp) * (0.79 + 0.21 * abs(float(N[1]))))
        color[win][m] = c[m]
        depth[win][m] = z[m]

    crystals.sort(key=lambda t: -float(np.dot(t[0].mean(0) - eye, fwd)))
    for P, UV, N, tex, mat in crystals:
        r = raster(P, UV, tex)
        if r is None:
            continue
        win, m, z, texel, wp = r
        back = float(np.dot(N, eye - P.mean(0))) < 0
        n = -N if back else N
        band = float(toon(np.array(max(0.0, float(np.dot(n, key))))))
        albedo, alpha = texel[..., :3], texel[..., 3:4]
        tint = mat['tint']
        if scene == 'studio':
            c = albedo * tint * (0.34 + 0.66 * band) * v(1.0, 0.98, 0.95)
            e = np.zeros_like(c)
        else:
            c = albedo * tint * (0.58 + 0.42 * band)       # lit by its own light
            e = albedo * tint * 0.9
        if back:                                            # the inside, seen through the front
            c, alpha = c * 0.72, alpha * 0.85
        color[win][m] = (c * alpha + color[win] * (1 - alpha))[m]
        emis[win][m] = (e * alpha + emis[win] * (1 - alpha))[m]
    img = Image.fromarray((np.clip(color, 0, 1) * 255).astype(np.uint8))
    if scene == 'cave':
        glow = Image.fromarray((np.clip(emis, 0, 1) * 255).astype(np.uint8))
        halo = np.asarray(glow.filter(ImageFilter.GaussianBlur(9 * ss)), dtype=float) / 255
        halo2 = np.asarray(glow.filter(ImageFilter.GaussianBlur(28 * ss)), dtype=float) / 255
        out = np.asarray(img, dtype=float) / 255 + halo * 0.5 + halo2 * 0.4
        img = Image.fromarray((np.clip(out, 0, 1) * 255).astype(np.uint8))
    return img.resize(size, Image.LANCZOS)


def label(img, text, xy, size=16):
    from PIL import ImageDraw, ImageFont
    try:
        font = ImageFont.truetype('C:/Windows/Fonts/segoeui.ttf', size)
    except OSError:
        font = ImageFont.load_default()
    ImageDraw.Draw(img).text(xy, text, fill=(225, 228, 236), font=font)


ROW_TINTS = ['#a77bff', '#5aa2ff', '#45e09a', '#ff9cc8', '#ffc653']


def sizes_sheet(built, stone):
    """Every shape (rows) at its five growth stages (columns), one crystal type per row."""
    cell = 260
    sheet = Image.new('RGB', (5 * cell, len(SHAPES) * cell + 34), (20, 22, 28))
    for c in range(5):
        label(sheet, f'stage {c + 1}', (c * cell + 10, 8), 18)
    for r, (name, *_rest) in enumerate(SHAPES):
        for c in range(5):
            model, img, uvs = built[f'{name}_{c + 1}']
            mesh = Mesh()
            add_block_faces(mesh, (0, -1, 0), stone, ('up', 'south', 'east'))
            place_model(mesh, model, uvs, img, {'kind': 'crystal', 'tint': hexc(ROW_TINTS[r])}, (0, 0, 0))
            sheet.paste(render(mesh, (1.95, 1.35, 2.45), (0.5, 0.42, 0.5), (cell, cell), fov=30), (c * cell, r * cell + 34))
            label(sheet, f'{model.name}  {model.triangles()}', (10 + c * cell, r * cell + 34 + cell - 26), 14)
    return sheet


def lineup(built, stone):
    """Size 4 of every shape in every crystal type."""
    cell = 260
    cols = len(TYPES)
    sheet = Image.new('RGB', (cols * cell, len(SHAPES) * cell + 34), (20, 22, 28))
    for c, (tname, _) in enumerate(TYPES):
        label(sheet, tname, (c * cell + 10, 8), 18)
    for r, (name, *_rest) in enumerate(SHAPES):
        model, img, uvs = built[f'{name}_4']
        for c, (tname, hx) in enumerate(TYPES):
            mesh = Mesh()
            add_block_faces(mesh, (0, -1, 0), stone, ('up', 'south', 'east'))
            place_model(mesh, model, uvs, img, {'kind': 'crystal', 'tint': hexc(hx)}, (0, 0, 0), yaw=0)
            pic = render(mesh, (1.95, 1.35, 2.45), (0.5, 0.42, 0.5), (cell, cell), fov=30)
            sheet.paste(pic, (c * cell, r * cell + 34))
        label(sheet, f'{model.name}  {model.triangles()} tris', (10, r * cell + 34 + cell - 26), 15)
    return sheet


def closeup(built, stone):
    cell = 520
    sheet = Image.new('RGB', (cell * 3, cell), (20, 22, 28))
    for i, (model, img, uvs) in enumerate(built[f'{n}_4'] for n, *_r in SHAPES[:3]):
        mesh = Mesh()
        add_block_faces(mesh, (0, -1, 0), stone, ('up', 'south', 'east'))
        place_model(mesh, model, uvs, img, {'kind': 'crystal', 'tint': np.ones(3)}, (0, 0, 0))
        sheet.paste(render(mesh, (1.55, 1.15, 1.95), (0.5, 0.42, 0.5), (cell, cell), fov=30), (i * cell, 0))
    return sheet


def hero(built, stone):
    """A cave corner: a stone floor and a back wall, crystals of several types on the floor, the
    wall and an overhang, each lighting the stone with its colour."""
    by = built
    mesh = Mesh()
    for x in range(-3, 5):
        for z in range(-2, 4):
            add_block_faces(mesh, (x, -1, z), stone, ('up',))
    for x in range(-3, 5):
        for y in range(0, 4):
            add_block_faces(mesh, (x, y, -3), stone, ('south',))
    for x in range(-3, 0):                 # a ledge on the left
        add_block_faces(mesh, (x, 0, -2), stone, ('up', 'south', 'east'))
    for x in range(2, 5):                  # an overhang on the right
        add_block_faces(mesh, (x, 3, -2), stone, ('down', 'south', 'west'))
    placed = [
        # Amethyst heart of the room.
        ('crystal_cluster_5', '#a77bff', (0, 0, -1), 20, 'floor'),
        ('crystal_spire_4', '#a77bff', (1, 0, -2), 70, 'floor'),
        ('crystal_bud_3', '#a77bff', (-1, 0, 0), 140, 'floor'),
        ('crystal_bloom_2', '#a77bff', (1, 0, 0), 30, 'floor'),
        ('crystal_bud_1', '#a77bff', (0, 0, 1), 200, 'floor'),
        ('crystal_shard_2', '#a77bff', (2, 0, -2), 90, 'floor'),
        ('crystal_bud_2', '#a77bff', (-1, 0, -1), 0, 'floor'),
        # Sapphire on the ledge.
        ('crystal_bloom_4', '#5aa2ff', (-2, 1, -2), 0, 'floor'),
        ('crystal_shard_5', '#5aa2ff', (-3, 1, -2), 210, 'floor'),
        ('crystal_bud_2', '#5aa2ff', (-1, 1, -2), 90, 'floor'),
        ('crystal_bud_1', '#5aa2ff', (-2, 0, -1), 180, 'floor'),
        # Emerald corner.
        ('crystal_cluster_3', '#45e09a', (3, 0, -1), 300, 'floor'),
        ('crystal_spire_5', '#45e09a', (4, 0, -2), 0, 'floor'),
        ('crystal_shard_3', '#45e09a', (3, 0, 1), 120, 'floor'),
        ('crystal_bud_4', '#45e09a', (2, 0, 1), 10, 'floor'),
        ('crystal_bloom_1', '#45e09a', (4, 0, 0), 60, 'floor'),
        ('crystal_bud_1', '#45e09a', (2, 0, 0), 270, 'floor'),
        # Rose quartz hanging from the overhang.
        ('crystal_cluster_4', '#ff9cc8', (3, 2, -2), 120, 'ceiling'),
        ('crystal_spire_2', '#ff9cc8', (2, 2, -2), 40, 'ceiling'),
        ('crystal_bud_5', '#ff9cc8', (4, 2, -2), 40, 'ceiling'),
        # Citrine in the wall.
        ('crystal_bloom_5', '#ffc653', (0, 2, -2), 0, 'wall'),
        ('crystal_shard_1', '#ffc653', (-1, 2, -2), 90, 'wall'),
        ('crystal_bud_3', '#ffc653', (1, 1, -2), 0, 'wall'),
        ('crystal_bloom_1', '#ffc653', (-2, 3, -2), 0, 'wall'),
        # Ruby in the foreground.
        ('crystal_spire_3', '#ff4f66', (-2, 0, 2), 250, 'floor'),
        ('crystal_bud_2', '#ff4f66', (-1, 0, 2), 250, 'floor'),
        ('crystal_bud_1', '#ff4f66', (-3, 0, 1), 30, 'floor'),
    ]
    lights = []
    for name, hx, at, yaw, mount in placed:
        m, img, uvs = by[name]
        place_model(mesh, m, uvs, img, {'kind': 'crystal', 'tint': hexc(hx)}, at, yaw, mount)
        c = v(*at) + v(0.5, 0.5, 0.5)
        lights.append((c, np.clip(hexc(hx) * 1.1, 0, 1), 11))
    return render(mesh, (1.6, 2.4, 6.0), (0.4, 0.8, -1.0), (1280, 760), fov=50, scene='cave', lights=lights)


def main():
    os.makedirs(OUT, exist_ok=True)
    stone = Image.open(os.path.join(REPO, 'content', 'mossholm_survival', 'assets', 'textures', 'blocks', 'stone.png'))
    built, failed = {}, False
    for name, fn, budget, seed, note in SHAPES:
        for k in range(5):
            model = build(name, fn, budget, seed, note, k)
            reach, top, problems = model.check()
            img, uvs = build_atlas(model)
            img.save(os.path.join(OUT, f'{model.name}.png'))
            with open(os.path.join(OUT, f'{model.name}.bbmodel'), 'w') as fh:
                json.dump(bbmodel(model, img, uvs), fh)
            with open(os.path.join(OUT, f'{model.name}.json'), 'w') as fh:
                json.dump(mesh_json(model, img, uvs), fh)
            flag = 'OK' if not problems else 'PROBLEM: ' + '; '.join(problems)
            print(f'{model.name:18} {model.triangles():3} triangles (budget {model.budget}), scale {model.scale:.2f}, '
                  f'reach {reach:.2f}, top {top:.2f}, atlas {img.size[0]}x{img.size[1]}  {flag}')
            failed |= bool(problems)
            built[model.name] = (model, img, uvs)
    sizes_sheet(built, stone).save(os.path.join(OUT, 'sizes.png'))
    lineup(built, stone).save(os.path.join(OUT, 'lineup.png'))
    closeup(built, stone).save(os.path.join(OUT, 'closeup.png'))
    hero(built, stone).save(os.path.join(OUT, 'hero.png'))
    print('previews:', *(os.path.join(OUT, f) for f in ('sizes.png', 'lineup.png', 'hero.png')))
    sys.exit(1 if failed else 0)


if __name__ == '__main__':
    main()
