"""The strips of a mesh on a picture: where each goes, and where on the body each of its texels is. Texels are square and as many everywhere, never turned nor shrunk to fit."""
import math
from dataclasses import dataclass

import numpy as np

# Texels drawn past the edge of a strip, for what reads the picture a hair beside it.
AROUND = 1


def shelves(items, width):
    """Places for rectangles [(name, wide, high)], side by side and then under one another, the tallest first: {name: (x, y)}, and how high it all is. A size that is no whole number
    of texels ranks as it is, and takes the nearest whole one."""
    place, x, y, row = {}, 0, 0, 0
    for name, wide, high in sorted(items, key=lambda one: (-one[2], -one[1], str(one[0]))):
        wide, high = round(wide), round(high)
        if wide > width:
            raise ValueError(f"{name} is {wide} texels wide, and the picture {width}")
        if x + wide > width:
            x, y, row = 0, y + row, 0
        place[name] = (x, y)
        x, row = x + wide, max(row, high)
    return place, y + row


def sizes(mesh, fine):
    """{strip: (wide, high)} in texels, `fine` for each unit, what is drawn around it included."""
    return {name: tuple(max(1, math.ceil(v * fine - 1e-6)) + 2 * AROUND for v in size) for name, size in mesh.strips.items()}


def uv(place, fine):
    """A place on a strip that lies at `place`, in texels of the picture."""
    return lambda at: (place[0] + AROUND + at[0] * fine, place[1] + AROUND + at[1] * fine)


@dataclass
class Strip:
    """Each texel of a strip: the nearest triangle, and how much of each of its corners. `inside`: whether any of it is seen."""
    name: str
    size: tuple
    three: np.ndarray     # rows, columns, the numbers of three points
    share: np.ndarray     # rows, columns, how near it is to each
    facet: np.ndarray
    inside: np.ndarray

    def of(self, values):
        """What each texel has of something said of each point."""
        return np.einsum("rck,rckd->rcd", self.share, np.asarray(values, float)[self.three])


def texels(mesh, fine):
    """Every strip of a mesh as `Strip`, by its name."""
    triangles, of = mesh.triangles()
    wide = sizes(mesh, fine)
    flat = {}
    for three, k in zip(triangles, of):
        f = mesh.facets[k]
        where = dict(zip(f.corners, f.uv))
        flat.setdefault(f.strip, []).append((three, k, np.array([where[n] for n in three], float) * fine + AROUND))
    out = {}
    for name, (w, h) in wide.items():
        x, y = np.meshgrid(np.arange(w) + 0.5, np.arange(h) + 0.5)
        best = np.full((h, w), np.inf)
        three, share, facet = np.zeros((h, w, 3), int), np.zeros((h, w, 3)), np.zeros((h, w), int)
        for corners, k, at in flat.get(name, []):
            far, parts = _near(x, y, at)
            better = far < best - 1e-9
            best = np.where(better, far, best)
            three[better], facet[better], share[better] = corners, k, parts[better]
        # Half a diagonal: a texel whose middle is no farther from a facet shows by a corner at least.
        out[name] = Strip(name, (w, h), three, share, facet, best < 0.72)
    return out


def _near(x, y, at):
    """How far each place is from a triangle, and what share of its corners the nearest place of it has."""
    (ax, ay), (bx, by), (cx, cy) = at
    whole = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay)
    if abs(whole) < 1e-9:
        return np.full(x.shape, np.inf), np.zeros((*x.shape, 3))
    p = ((bx - x) * (cy - y) - (cx - x) * (by - y)) / whole
    q = ((cx - x) * (ay - y) - (ax - x) * (cy - y)) / whole
    parts = np.stack([p, q, 1 - p - q], -1)
    far = np.where((parts >= -1e-9).all(-1), 0.0, np.inf)
    for i, j in ((0, 1), (1, 2), (2, 0)):
        one, two = at[i], at[j]
        step = two - one
        t = np.clip(((x - one[0]) * step[0] + (y - one[1]) * step[1]) / max(step @ step, 1e-12), 0, 1)
        gone = np.hypot(x - one[0] - t * step[0], y - one[1] - t * step[1])
        nearer = gone < far
        edge = np.zeros((*x.shape, 3))
        edge[..., i], edge[..., j] = 1 - t, t
        far, parts = np.where(nearer, gone, far), np.where(nearer[..., None], edge, parts)
    return far, parts


def overlaps(mesh, fine):
    """Strips on which two facets lie in one place: [(strip, share of its texels)]. Meant where a strip is shared by two sides."""
    out = []
    triangles, of = mesh.triangles()
    for name, (w, h) in sizes(mesh, fine).items():
        x, y = np.meshgrid(np.arange(w) + 0.5, np.arange(h) + 0.5)
        count = np.zeros((h, w), int)
        for three, k in zip(triangles, of):
            f = mesh.facets[k]
            if f.strip == name:
                where = dict(zip(f.corners, f.uv))
                (ax, ay), (bx, by), (cx, cy) = (np.array(where[n]) * fine + AROUND for n in three)
                turn = [(px - x) * (qy - y) - (qx - x) * (py - y) for px, py, qx, qy in ((ax, ay, bx, by), (bx, by, cx, cy), (cx, cy, ax, ay))]
                count += np.minimum.reduce(turn) > 1e-6
                count += np.maximum.reduce(turn) < -1e-6
        if (count > 1).any():
            out.append((name, float((count > 1).sum() / max((count > 0).sum(), 1))))
    return out


def stretched(mesh):
    """How long each edge is on its strip beside what it is on the body, the least and the most, over all facets."""
    found = [1.0]
    for f in mesh.facets:
        n = len(f.corners)
        for k in range(n):
            a, b = f.corners[k], f.corners[(k + 1) % n]
            real = np.linalg.norm(mesh.points[a] - mesh.points[b])
            if real > 0.5:
                found.append(float(np.hypot(*np.subtract(f.uv[k], f.uv[(k + 1) % n])) / real))
    return min(found), max(found)
