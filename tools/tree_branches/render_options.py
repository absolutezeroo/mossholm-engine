"""Side-by-side renders of the two ways a tree-wood branch can meet a thinner one (forests stage
B0, ADR 0034 amendment of 2026-12-21), for the owner to choose:

  D  each arm keeps its own cell's radius (a collar step where a thick cell meets a thin one)
  M  an arm takes the thinner of the two radii (Dynamic Trees' rule: the thick cell narrows)

The same small tree (a tapering trunk, two limbs, twigs) drawn both ways with the oak's bark,
each box's grain along its long axis (ADR 0022 amendment of the same day), from two angles.

Usage: python tools/tree_branches/render_options.py
Writes target/tree_branches/d_vs_m.png. Floats are fine here: a picture, not the world."""
import os

import numpy as np
from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
BARK = os.path.join(REPO, 'content', 'mossholm_survival', 'assets', 'textures', 'blocks', 'oak_log_side.png')
RINGS = os.path.join(REPO, 'content', 'mossholm_survival', 'assets', 'textures', 'blocks', 'oak_log_top.png')
OUT = os.path.join(REPO, 'target', 'tree_branches')
FACES = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]

# A small tree: cell -> radius (sixteenths of half-width; 8 is the full cube).
TREE = {}
for y, r in enumerate([7, 6, 6, 5, 5, 4, 3, 2, 1]):
    TREE[(0, y, 0)] = r
TREE.update({(1, 3, 0): 3, (2, 3, 0): 2, (3, 3, 0): 1, (3, 4, 0): 1, (3, 5, 0): 1})
TREE.update({(0, 5, -1): 2, (0, 5, -2): 1, (0, 6, -2): 1, (-1, 5, -2): 1})
TREE.update({(-1, 2, 0): 2, (-2, 2, 0): 1, (-2, 3, 0): 1})


def boxes(cell, rule):
    """The cell's boxes in sixteenths (x0, y0, z0, x1, y1, z1) and each box's long axis."""
    r = TREE[cell]
    out = [((8 - r, 8 - r, 8 - r, 8 + r, 8 + r, 8 + r), 1)]
    for f in FACES:
        n = (cell[0] + f[0], cell[1] + f[1], cell[2] + f[2])
        if n not in TREE:
            continue
        a = r if rule == 'D' else min(r, TREE[n])
        lo, hi = [8 - a] * 3, [8 + a] * 3
        axis = [i for i in range(3) if f[i] != 0][0]
        if f[axis] > 0:
            lo[axis], hi[axis] = 8 + r, 16
        else:
            lo[axis], hi[axis] = 0, 8 - r
        if lo[axis] < hi[axis]:
            out.append(((lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]), axis))
    return out


def render(rule, below, size=(560, 700), scale=4.2):
    bark = np.asarray(Image.open(BARK).convert('RGB')).astype(float)
    rings = np.asarray(Image.open(RINGS).convert('RGB')).astype(float)
    w, h = size
    img = np.full((h, w, 3), 52.0)
    depth = np.full((h, w), -1e9)
    s = scale * 16
    cos, sin = 0.866, 0.5
    light = {0: 0.80, 2: 1.0, 4: 0.62}

    def project(p):
        x, y, z = p
        lean = (x + z) * sin * s * (-1 if below else 1)
        return np.array([(x - z) * cos * s + w / 2, -y * s + lean + (h * 0.86 if not below else h * 0.97)])

    for cell in TREE:
        for box, axis in boxes(cell, rule):
            lo = np.array(box[:3], float) / 16 + cell
            hi = np.array(box[3:], float) / 16 + cell
            # Faces seen from +x, +z and above (or below).
            for n in (0, 2, 4):
                # The face's axis; from below, the bottom face (lo) replaces the top one.
                k = n // 2
                corner = lo.copy()
                corner[k] = lo[k] if (k == 1 and below) else hi[k]
                u_axis, v_axis = [a for a in range(3) if a != k]
                du = np.zeros(3); du[u_axis] = hi[u_axis] - lo[u_axis]
                dv = np.zeros(3); dv[v_axis] = hi[v_axis] - lo[v_axis]
                p0, pu, pv = project(corner), project(corner + du) - project(corner), project(corner + dv) - project(corner)
                m = np.array([[pu[0], pv[0]], [pu[1], pv[1]]])
                if abs(np.linalg.det(m)) < 1e-6:
                    continue
                inv = np.linalg.inv(m)
                xs = [p0[0], p0[0] + pu[0], p0[0] + pv[0], p0[0] + pu[0] + pv[0]]
                ys = [p0[1], p0[1] + pu[1], p0[1] + pv[1], p0[1] + pu[1] + pv[1]]
                x0, x1 = max(int(min(xs)), 0), min(int(max(xs)) + 1, w)
                y0, y1 = max(int(min(ys)), 0), min(int(max(ys)) + 1, h)
                if x0 >= x1 or y0 >= y1:
                    continue
                gx, gy = np.meshgrid(np.arange(x0, x1) + 0.5, np.arange(y0, y1) + 0.5)
                rel = np.stack([gx - p0[0], gy - p0[1]])
                ab = np.tensordot(inv, rel, axes=1)
                a, b = ab[0], ab[1]
                inside = (a >= 0) & (a < 1) & (b >= 0) & (b < 1)
                pts = corner[:, None, None] + du[:, None, None] * a + dv[:, None, None] * b
                d = pts[0] + pts[2] + (pts[1] if not below else -pts[1])
                frac = pts - np.floor(pts)
                # Grain along the box's long axis: on a face containing it, texture v runs along it.
                if k == axis:
                    tex = rings
                    tu, tv = frac[u_axis], frac[v_axis]
                else:
                    tex = bark
                    along = axis
                    other = u_axis if v_axis == along else v_axis
                    tu, tv = frac[other], 1 - frac[along]
                tx = np.clip((tu * 32).astype(int), 0, 31)
                ty = np.clip((tv * 32).astype(int), 0, 31)
                color = tex[ty, tx] * light[n]
                ok = inside & (d > depth[y0:y1, x0:x1])
                depth[y0:y1, x0:x1][ok] = d[ok]
                img[y0:y1, x0:x1][ok] = color[ok]
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))


def main():
    os.makedirs(OUT, exist_ok=True)
    tiles = [(render(rule, below), f'{rule}  ({"from below" if below else "from above"})')
             for below in (False, True) for rule in ('D', 'M')]
    w, h = tiles[0][0].size
    sheet = Image.new('RGB', (w * 2, h * 2 + 60), (40, 40, 40))
    draw = ImageDraw.Draw(sheet)
    for i, (tile, label) in enumerate(tiles):
        x, y = (i % 2) * w, (i // 2) * (h + 30)
        sheet.paste(tile, (x, y + 30))
        draw.text((x + 12, y + 8), label, fill=(235, 235, 235))
    path = os.path.join(OUT, 'd_vs_m.png')
    sheet.save(path)
    print('wrote', path)


if __name__ == '__main__':
    main()
