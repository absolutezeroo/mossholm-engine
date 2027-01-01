"""Blocks drawn in Python as the game draws them, to look at a face before anything is built: NOT the game. It has the game's
numbers (the brightness of each face, the shade of corners, mips made in linear light, turns by the block's place), and neither
its fog, its sky, its smooth light nor its graphics card. What is judged here is looked at again in the game."""
import numpy as np

# East, west, up, down, south, north: the way each looks, then where the right and the bottom of its picture go.
NAMES = ("east", "west", "up", "down", "south", "north")
OUT = np.array([(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)])
RIGHT = np.array([(0, 0, -1), (0, 0, 1), (1, 0, 0), (1, 0, 0), (1, 0, 0), (-1, 0, 0)])
DOWN = np.array([(0, -1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0), (0, -1, 0)])
# `ShadingSettings::default` of `crates/game_client/src/shading.rs`.
BRIGHT = np.array([0.6, 0.6, 1.0, 0.5, 0.8, 0.8])
AO_LEAST, AO_POWER = 0.65, 0.75
CUTOFF = 0.5
FOV, TALL = 70.0, 1080
SKY = np.array([0.42, 0.62, 0.86])


def linear(byte):
    v = np.asarray(byte, float) / 255
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def encoded(value):
    v = np.clip(value, 0, 1)
    return np.round(255 * np.where(v <= 0.0031308, v * 12.92, 1.055 * v ** (1 / 2.4) - 0.055)).astype(np.uint8)


def quarter_turns(x, y, z):
    """`random_quarter_turns` of `block_uv.wesl`, bit for bit."""
    with np.errstate(over="ignore"):
        x, y, z = (np.asarray(v, np.int64).astype(np.uint32) for v in (x, y, z))
        h = (x * np.uint32(0x9E3779B1)) ^ (y * np.uint32(0x85EBCA77)) ^ (z * np.uint32(0xC2B2AE3D))
        h ^= h >> np.uint32(16)
        h = h * np.uint32(0x85EBCA6B)
        h ^= h >> np.uint32(13)
        h = h * np.uint32(0xC2B2AE35)
        h ^= h >> np.uint32(16)
    return (h >> np.uint32(30)).astype(int)


def mips(image):
    """A face and its halves down to one pixel, in linear light, as `block_textures/mips.rs` makes them: weighted by what covers,
    and for one with holes, with as much of it past the cutoff as at first."""
    full = np.array(image.convert("RGBA"))
    level = np.dstack([linear(full[..., :3]), full[..., 3] / 255])
    out, kept = [level], (level[..., 3] >= CUTOFF).mean() if (level[..., 3] < 1).any() else None
    while level.shape[0] > 1:
        n = level.shape[0] // 2
        four = level.reshape(n, 2, n, 2, 4)
        cover = four[..., 3:].sum((1, 3))
        colour = (four[..., :3] * four[..., 3:]).sum((1, 3)) / np.maximum(cover, 1e-9)
        # Bytes again at each step, as the game stores them.
        level = np.dstack([linear(encoded(colour)), cover[..., 0] / 4])
        if kept is not None:
            past = lambda by: (np.minimum(level[..., 3] * by, 1) >= CUTOFF).mean()
            low, high = 0.0, 4.0
            for _ in range(16):
                middle = (low + high) / 2
                low, high = (middle, high) if past(middle) < kept else (low, middle)
            level[..., 3] = np.minimum(level[..., 3] * min((low, high), key=lambda by: abs(past(by) - kept)), 1)
        out.append(level)
    return out


def worn(image, tint=None, over=None, over_tint=None):
    """A face as its block wears it: tinted, or with what is laid over it, tinted alone."""
    from PIL import Image

    def times(picture, colour):
        if not colour:
            return picture.convert("RGBA")
        part = np.array(picture.convert("RGBA"))
        by = linear([int(colour[k:k + 2], 16) for k in (1, 3, 5)])
        part[..., :3] = encoded(linear(part[..., :3]) * by)
        return Image.fromarray(part)

    out = times(image, tint)
    if over is not None:
        above = np.array(times(over, over_tint))
        below = np.array(out)
        out = Image.fromarray(np.where(above[..., 3:] >= 128, np.dstack([above[..., :3], np.full(above.shape[:2], 255, np.uint8)]), below))
    return out


class Scene:
    """`cells[x, y, z]`: 0 is air, k the k-th of `blocks`, each a dict of its faces' pictures with `turned`, those that turn."""

    def __init__(self, cells, blocks):
        self.cells, layers, self.layer = np.asarray(cells), [], np.zeros((len(blocks) + 1, 6), int)
        self.turns = np.zeros((len(blocks) + 1, 6), bool)
        for k, (faces, turned) in enumerate(blocks, 1):
            for f, name in enumerate(NAMES):
                layers.append(mips(faces[name]))
                self.layer[k, f], self.turns[k, f] = len(layers) - 1, name in turned
        self.levels = [np.stack(level) for level in zip(*layers)]
        self.opaque = np.array([False, *(bool((self.levels[0][self.layer[k]][..., 3] == 1).all()) for k in range(1, len(blocks) + 1))])

    def at(self, cell):
        inside = ((cell >= 0) & (cell < self.cells.shape)).all(-1)
        held = np.clip(cell, 0, np.array(self.cells.shape) - 1)
        return np.where(inside, self.cells[held[..., 0], held[..., 1], held[..., 2]], 0)

    def shade(self, cell, face, s, t):
        """The corners of a face are darker for each block that stands beside them, and smooth in between."""
        front = cell + OUT[face]
        dark = lambda way: self.opaque[self.at(front + way)]

        def corner(a, b):
            one, other, both = dark(RIGHT[face] * a), dark(DOWN[face] * b), dark(RIGHT[face] * a + DOWN[face] * b)
            return np.where(one & other, 0, 3 - one.astype(int) - other - both) / 3

        open_ = ((1 - s) * (1 - t) * corner(-1, -1) + s * (1 - t) * corner(1, -1) + (1 - s) * t * corner(-1, 1) + s * t * corner(1, 1))
        return BRIGHT[face] * (AO_LEAST + (1 - AO_LEAST) * np.maximum(open_, 1e-4) ** AO_POWER)

    def sample(self, block, face, cell, s, t, lod):
        k = np.where(self.turns[block, face], quarter_turns(*cell.T), 0)
        p, q = s - 0.5, t - 0.5
        p, q = np.where(k & 1, q, p), np.where(k & 1, -p, q)
        p, q = np.where(k >= 2, -p, p) + 0.5, np.where(k >= 2, -q, q) + 0.5
        lod = np.clip(lod, 0, len(self.levels) - 1)
        layer, near, part = self.layer[block, face], np.floor(lod).astype(int), (lod % 1)[:, None]

        def level(which):
            out = np.zeros((len(p), 4))
            for n in np.unique(which):
                here, side = which == n, self.levels[n].shape[1]
                row, column = (np.clip((v[here] * side).astype(int), 0, side - 1) for v in (q, p))
                out[here] = self.levels[n][layer[here], row, column]
            return out

        return level(near) * (1 - part) + level(np.minimum(near + 1, len(self.levels) - 1)) * part

    def look(self, eye, to, size, tall=None, fov=FOV):
        """A picture `size` of what is seen from `eye` towards `to`. `tall`: of how high a screen it is a piece, its own height if
        none; what is far is then as small as on that screen."""
        from PIL import Image
        wide, high = size
        tall = tall or high
        eye, ahead = np.array(eye, float), np.subtract(to, eye).astype(float)
        ahead /= np.linalg.norm(ahead)
        right = np.cross(ahead, (0, 1, 0)) if abs(ahead[1]) < 0.999 else np.array((1.0, 0, 0))
        right /= np.linalg.norm(right)
        up, step = np.cross(right, ahead), 2 * np.tan(np.radians(fov / 2)) / tall
        x, y = np.meshgrid((np.arange(wide) + 0.5 - wide / 2) * step, (high / 2 - np.arange(high) - 0.5) * step)
        rays = (ahead + x[..., None] * right + y[..., None] * up).reshape(-1, 3)
        out = self.cast(eye, rays, step)
        return Image.fromarray(encoded(out).reshape(high, wide, 3), "RGB").convert("RGBA")

    def cast(self, eye, rays, step):
        rays = np.where(np.abs(rays) < 1e-9, 1e-9, rays)
        long = np.linalg.norm(rays, axis=1)
        out = np.tile(SKY, (len(rays), 1))
        # To the box of the cells first, then from cell to cell.
        first, last = (-eye) / rays, (np.array(self.cells.shape) - eye) / rays
        enters, leaves = np.minimum(first, last), np.maximum(first, last)
        near, face_axis = np.maximum(enters.max(1), 0), enters.argmax(1)
        left = np.flatnonzero(leaves.min(1) > near)
        way, rays, long, t0, axis = np.sign(rays[left]).astype(int), rays[left], long[left], near[left], face_axis[left]
        cell = np.floor(eye + rays * (t0 + 1e-6)[:, None]).astype(int)
        after = ((cell + (way > 0)) - eye) / rays
        for _ in range(sum(self.cells.shape) + 3):
            if not len(left):
                break
            block = self.at(cell)
            hit = np.flatnonzero(block)
            done = np.zeros(len(left), bool)
            if len(hit):
                face = 2 * axis[hit] + (way[hit, axis[hit]] > 0)
                place = eye + rays[hit] * t0[hit, None] - cell[hit]
                s = ((place * RIGHT[face]).sum(1)) % 1
                t = ((place * DOWN[face]).sum(1)) % 1
                slant = np.abs(rays[hit, axis[hit]])
                # How many of its pixels one of the screen covers, along the way that is the most slanted.
                lod = np.log2(np.maximum(32 * step * t0[hit] * long[hit] / slant, 1e-6))
                colour = self.sample(block[hit], face, cell[hit], s, t, lod)
                solid = colour[:, 3] >= CUTOFF
                shown = hit[solid]
                out[left[shown]] = colour[solid, :3] * self.shade(cell[shown], face[solid], s[solid], t[solid])[:, None]
                done[shown] = True
            axis = after.argmin(1)
            row = np.arange(len(left))
            t0 = after[row, axis]
            cell = cell.copy()
            cell[row, axis] += way[row, axis]
            after[row, axis] += way[row, axis] / rays[row, axis]
            gone = ((cell < 0) & (way < 0) | (cell >= self.cells.shape) & (way > 0)).any(1)
            keep = ~(done | gone)
            left, way, rays, long, t0, axis, cell, after = (v[keep] for v in (left, way, rays, long, t0, axis, cell, after))
        return out


def room(beside=1):
    """The cells of a small place where a block is all it may be: a floor, a wall with an inner corner and an outer one, a
    ceiling, steps, a pillar. Block 1 makes it; 2 and on lie beside it, in the floor and in the wall."""
    cells = np.zeros((13, 7, 10), int)
    cells[:, 0, :] = 1
    cells[:, :5, 0:2] = 1                # the wall behind, seen from the south
    cells[0:2, :5, :6] = 1               # the one at the left: an inner corner, and its end an outer one
    cells[2:6, 4, 2:5] = 1               # a ceiling over the corner
    for k in range(3):                   # steps
        cells[10 - k:13, 1 + k, 2:5 - k] = 1
    cells[12, 1:4, 7] = 1                # a pillar
    for k in range(beside):
        cells[3 + 3 * k:6 + 3 * k, 0, 6:9] = 2 + k
        cells[4 + 3 * k:6 + 3 * k, 1:3, 1] = 2 + k
    return cells


def wall(blocks=40, high=24):
    cells = np.zeros((blocks, high, 2), int)
    cells[:, :, 0] = 1
    return cells
