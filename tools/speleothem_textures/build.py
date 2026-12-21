"""Builds the speleothems' part textures (ADR 0022 amendment of 2026-12-21: an appearance's
`parts`) from the Faithful 32x pointed dripstone sprites, and a preview of the stacks.

  dripstone_spike_{base,middle,tip}.png  32 x 32, Faithful's `pointed_dripstone_up_*` fitted to
                                         the boxes of blocks/dripstone_spike.ron, opaque
  stone_spike_{base,middle,tip}.png      the same, their values matched to stone.png (grey)

Faithful 32x is licensed by the Faithful Resource Pack (https://faithfulpack.net/license):
credited in content/mossholm_survival/CREDITS.md. The sprites are not committed: pass their
folder (the pack's assets/minecraft/textures/block).

Each part is painted as a stalagmite (its boxes are authored so); a hanging one turns its side
images half a turn (the engine does it, `parts` in game_content's appearance.rs). A box face
shows the texels of where it lies in its cell (mesher: image down is world down), so each row
of a part's texture is the sprite's opaque span on that row, stretched (nearest texel) over the
columns of the box at that height: every face shows the whole rounded column, its light side
and its dark side, whatever its width. Rows above a sprite's first opaque row (the tip's point)
take the sprite's opaque rows stretched over the part's height.

Usage: python tools/speleothem_textures/build.py FAITHFUL_BLOCK_DIR [--write]
Writes target/speleothem_textures/ (textures and preview.png); with --write also the pack's
assets/textures/blocks/."""
import os
import re
import sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
PACK = os.path.join(REPO, 'content', 'mossholm_survival')
BLOCKS = os.path.join(PACK, 'assets', 'textures', 'blocks')
OUT = os.path.join(REPO, 'target', 'speleothem_textures')
N = 32
PARTS = ('base', 'middle', 'tip')


def tapered_boxes(block_file):
    """The `tapered` component's boxes of a block file, by part: lists of (x0, y0, z0, x1, y1, z1)
    in sixteenths, authored as a stalagmite."""
    with open(block_file, encoding='utf-8') as f:
        text = f.read()
    found = re.search(r'tapered\((.*?)\)\s*,\s*requires_support', text, re.S)
    if not found:
        sys.exit(f'no tapered component in {block_file}')
    parts = {}
    for part in PARTS:
        entry = re.search(part + r':\s*\[(.*?)\]', found.group(1), re.S)
        boxes = re.findall(r'\(([^()]*)\)', entry.group(1))
        parts[part] = [tuple(int(v) for v in box.split(',')) for box in boxes]
    return parts


def spans(sprite):
    """Per row, the (first, last) opaque columns, or None."""
    alpha = sprite[:, :, 3] > 0
    out = []
    for row in alpha:
        cols = np.nonzero(row)[0]
        out.append((int(cols[0]), int(cols[-1])) if len(cols) else None)
    return out


def fit(sprite, boxes):
    """The sprite fitted to the boxes: row by row its opaque span stretched over the box at that
    height; opaque everywhere (columns no box shows repeat the edge texels)."""
    rows = spans(sprite)
    opaque = [r for r, s in enumerate(rows) if s]
    first, last = opaque[0], opaque[-1]
    out = np.zeros((N, N, 4), np.uint8)
    for r in range(N):
        # The sprite row painted on texture row r: the sprite's opaque rows over the whole
        # height when its top is empty (the tip), else the same row.
        src_row = first + (r * (last - first + 1)) // N if first > 0 else r
        while rows[src_row] is None:
            src_row += 1
        a, b = rows[src_row]
        y16 = (N - 1 - r) // 2  # the sixteenth this row covers, from the bottom
        box = next((bx for bx in boxes if bx[1] <= y16 < bx[4]), None)
        c0, c1 = (2 * box[0], 2 * box[3]) if box else (2 * 4, 2 * 12)
        width = c1 - c0
        for c in range(N):
            k = min(max(c - c0, 0), width - 1)
            src = a + ((2 * k + 1) * (b - a + 1)) // (2 * width)
            out[r, c] = sprite[src_row, src]
        out[r, :, 3] = 255
    return out


def match_values(image, reference):
    """`image` recoloured with `reference`'s colours: each texel takes the reference texel of the
    same luminance rank (histogram matching on luminance), so the grain stays and the values,
    hue and spread become the reference's."""
    def lum(a):
        return a[:, :, 0] * 0.2126 + a[:, :, 1] * 0.7152 + a[:, :, 2] * 0.0722
    ref = reference[:, :, :3].reshape(-1, 3)
    ref_order = np.argsort(lum(reference).reshape(-1), kind='stable')
    order = np.argsort(lum(image).reshape(-1), kind='stable')
    out = image.copy().reshape(-1, 4)
    for rank, i in enumerate(order):
        out[i, :3] = ref[ref_order[(rank * len(ref_order)) // len(order)]]
    return out.reshape(image.shape)


# --- preview: an isometric render of the boxes with their textures -------------------------

def face_quads(box, y0, flipped):
    """The faces of a box (in blocks, cell bottom at y0) seen from +X +Z, from above (a
    stalagmite) or below (a stalactite): (corner, u edge, v edge, face, shade), u and v the
    mesher's image axes."""
    x0, by0, z0, x1, by1, z1 = (c / 16 for c in box)
    if flipped:  # FLIP_Y about the cell centre
        by0, by1 = 1 - by1, 1 - by0
    ya, yb = y0 + by0, y0 + by1
    quads = [
        # +X: image right -Z, down -Y
        ((x1, yb, z1), (0, 0, -(z1 - z0)), (0, -(yb - ya), 0), 'side', (1 - z1, 1 - by1), (z1 - z0, by1 - by0), 0.80),
        # +Z: image right +X, down -Y
        ((x0, yb, z1), (x1 - x0, 0, 0), (0, -(yb - ya), 0), 'side', (x0, 1 - by1), (x1 - x0, by1 - by0), 0.62),
    ]
    if flipped:  # bottom: right +X, down -Z
        quads.append(((x0, ya, z1), (x1 - x0, 0, 0), (0, 0, -(z1 - z0)), 'cap', (x0, 1 - z1), (x1 - x0, z1 - z0), 0.5))
    else:  # top: right +X, down +Z
        quads.append(((x0, yb, z0), (x1 - x0, 0, 0), (0, 0, z1 - z0), 'cap', (x0, z0), (x1 - x0, z1 - z0), 1.0))
    return quads


def render(stacks, textures, scale=7):
    """stacks: list of (x offset in blocks, [(part, flipped, cell y)...]); textures: part ->
    side image, 'cap' -> cap image. Painter's order: far to near."""
    w, h = 900, 820
    img = np.full((h, w, 3), 46, np.uint8)
    depth = np.full((h, w), -1e9)
    cos, sin = 0.866, 0.5
    s = scale * 16

    def project(p, below):
        x, y, z = p
        # From above, nearer (larger x + z) is lower on screen; from below, higher.
        lean = (x + z) * sin * s * (1 if not below else -1)
        return np.array([(x - z) * cos * s + w / 2, -y * s + lean + (h * 0.78 if not below else h * 0.2)])

    for ox, cells in stacks:
        for part, flipped, cy, below in cells:
            boxes = textures['boxes'][part]
            for box in boxes:
                for corner, du, dv, kind, uv0, uvs, shade in face_quads(box, cy, flipped):
                    corner = np.array(corner, float) + [ox, 0, 0]
                    du, dv = np.array(du, float), np.array(dv, float)
                    p0 = project(corner, below)
                    pu = project(corner + du, below) - p0
                    pv = project(corner + dv, below) - p0
                    tex = textures[part] if kind == 'side' else textures['cap']
                    turned = flipped and kind == 'side'
                    xs = [p0[0], p0[0] + pu[0], p0[0] + pv[0], p0[0] + pu[0] + pv[0]]
                    ys = [p0[1], p0[1] + pu[1], p0[1] + pv[1], p0[1] + pu[1] + pv[1]]
                    mat = np.array([[pu[0], pv[0]], [pu[1], pv[1]]])
                    if abs(np.linalg.det(mat)) < 1e-6:
                        continue
                    inv = np.linalg.inv(mat)
                    d = float(np.dot(corner + (du + dv) / 2, (1, 0, 1)))
                    for py in range(int(min(ys)), int(max(ys)) + 1):
                        for px in range(int(min(xs)), int(max(xs)) + 1):
                            if not (0 <= px < w and 0 <= py < h):
                                continue
                            a, b = inv @ (np.array([px + 0.5, py + 0.5]) - p0)
                            if not (0 <= a < 1 and 0 <= b < 1) or depth[py, px] > d:
                                continue
                            u = uv0[0] + a * uvs[0]
                            v = uv0[1] + b * uvs[1]
                            if turned:
                                u, v = 1 - u, 1 - v
                            tx = min(int(u * N), N - 1)
                            ty = min(int(v * N), N - 1)
                            img[py, px] = (tex[ty, tx, :3] * shade).astype(np.uint8)
                            depth[py, px] = d
    return Image.fromarray(img)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    if len(args) != 1:
        sys.exit(__doc__)
    faithful = args[0]
    write = '--write' in sys.argv
    boxes = tapered_boxes(os.path.join(PACK, 'blocks', 'dripstone_spike.ron'))
    stone = np.asarray(Image.open(os.path.join(BLOCKS, 'stone.png')).convert('RGBA'))
    os.makedirs(OUT, exist_ok=True)
    made = {}
    for part in PARTS:
        sprite = np.asarray(Image.open(os.path.join(faithful, f'pointed_dripstone_up_{part}.png')).convert('RGBA'))
        drip = fit(sprite, boxes[part])
        made[f'dripstone_spike_{part}'] = drip
        made[f'stone_spike_{part}'] = match_values(drip, stone)
    for name, pixels in made.items():
        image = Image.fromarray(pixels, 'RGBA')
        image.save(os.path.join(OUT, f'{name}.png'))
        if write:
            image.save(os.path.join(BLOCKS, f'{name}.png'))
    caps = {
        'dripstone': np.asarray(Image.open(os.path.join(BLOCKS, 'dripstone_block.png')).convert('RGBA')),
        'stone': stone,
    }
    for kind in ('dripstone', 'stone'):
        textures = {part: made[f'{kind}_spike_{part}'] for part in PARTS}
        textures['cap'] = caps[kind]
        textures['boxes'] = boxes
        # A stalagmite of four (base, middle, middle, tip), one of two (base, tip) and one
        # alone (tip), then the same hanging, seen from below.
        up = [
            (-1.5, [('base', False, 0, False), ('middle', False, 1, False), ('middle', False, 2, False), ('tip', False, 3, False)]),
            (0.5, [('base', False, 0, False), ('tip', False, 1, False)]),
            (2.5, [('tip', False, 0, False)]),
        ]
        down = [
            (-1.5, [('base', True, 0, True), ('middle', True, -1, True), ('middle', True, -2, True), ('tip', True, -3, True)]),
            (0.5, [('base', True, 0, True), ('tip', True, -1, True)]),
            (2.5, [('tip', True, 0, True)]),
        ]
        left = render(up, textures)
        right = render(down, textures)
        sheet = Image.new('RGB', (left.width * 2, left.height))
        sheet.paste(left, (0, 0))
        sheet.paste(right, (left.width, 0))
        sheet.save(os.path.join(OUT, f'preview_{kind}.png'))
    print('wrote', OUT, '(and the pack)' if write else '')


if __name__ == '__main__':
    main()
