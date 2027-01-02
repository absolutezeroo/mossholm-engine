"""What is made of sections and lines. Everything is a loft: rings of as many corners, one after the other, a strip of the picture for each run of facets."""
import math
from dataclasses import dataclass

import numpy as np

from .curves import frames, shares, spline
from .mesh import Facet, Mesh
from .sections import SQUARE, Square, area, round_, triangles


def _outline(section):
    return section.outline() if isinstance(section, Square) else np.asarray(section, float)


def rings(line, sections, up=(0, 1, 0), twist=0.0, square=True):
    """Sections set along a line, each square to it; `square=False`: all as the first stands. `twist`: degrees from one end to the other."""
    line = np.asarray(line, float)
    stands = frames(line, up)
    if not square:
        stands = [stands[0]] * len(line)
    out = []
    for at, (across, over), section, t in zip(line, stands, sections, shares(line)):
        a = math.radians(twist * t)
        x, y = across * math.cos(a) + over * math.sin(a), over * math.cos(a) - across * math.sin(a)
        out.append(at + _outline(section) @ np.array([x, y]))
    return out


def loft(ringed, runs=None, holds=None, ends=(True, True), lids=("front", "back")):
    """A skin over rings of points, from the first to the last. `runs`: the name of the strip of each facet around; `holds`: for each ring a bone, or {bone: how much}; `ends`: whether
    each end is closed, and `lids` their strips. A ring whose corners are all in one place is a point."""
    ringed = [np.asarray(r, float) for r in ringed]
    sides = len(ringed[0])
    if any(len(r) != sides for r in ringed):
        raise ValueError(f"rings of {sorted({len(r) for r in ringed})} corners: a loft joins those with as many")
    runs = list(runs or (SQUARE if sides == 4 else [f"side{k}" for k in range(sides)]))
    points, numbers, held = [], [], []
    for k, ring in enumerate(ringed):
        tip = np.ptp(ring, axis=0).max() < 1e-6
        first = len(points)
        points += [ring[0]] if tip else list(ring)
        numbers.append([first] * sides if tip else list(range(first, first + sides)))
        if holds:
            held += [({holds[k]: 1.0} if isinstance(holds[k], str) else dict(holds[k]))] * (len(points) - first)
    points = np.array(points)
    facets, strips = [], {}
    for j, name in enumerate(runs):
        m = (j + 1) % sides
        laid = _unfolded([(ring[j], ring[m]) for ring in ringed])
        if laid is None:
            continue
        for i in range(len(ringed) - 1):
            a, b, c, d = numbers[i][j], numbers[i][m], numbers[i + 1][m], numbers[i + 1][j]
            places = {a: laid[i][0], b: laid[i][1], c: laid[i + 1][1], d: laid[i + 1][0]}
            corners = tuple(dict.fromkeys((a, b, c, d)))
            if len(corners) > 2:
                facets.append(Facet(corners, name, tuple((float(u), float(v)) for u, v in (places[n] for n in corners))))
        strips[name] = tuple(float(v) for v in laid.reshape(-1, 2).max(0))
    for name, ring, number, closed, first in ((lids[0], ringed[0], numbers[0], ends[0], True), (lids[1], ringed[-1], numbers[-1], ends[1], False)):
        if closed and len(set(number)) == sides:
            more, size = _lid(ring, number, name, first)
            facets += more
            strips[name] = size
    return Mesh(points, tuple(facets), tuple(held), strips)


def _unfolded(edges):
    """A run of facets laid flat one after the other, as paper is unfolded: each keeps its size and its shape, so that texels are as large and as square everywhere. `edges`: (its left end,
    its right end) in each ring, for who sees it from outside with the first at the top; given back in the plane, right end on the left, turned for the rings to be level on the whole."""
    if max(np.linalg.norm(b - a) for a, b in edges) < 1e-6:
        return None
    first = np.linalg.norm(edges[0][1] - edges[0][0])
    out = [(np.array((0.0, 0.0)), np.array((-first, 0.0)))]
    way = np.array((0.0, 1.0))
    for (a, b), (c, d) in zip(edges, edges[1:]):
        p, q = out[-1]
        # Its far left corner by the two ends it is from, or straight on where the last ring is a point; then its far right one by the edge between.
        left = _beyond(p, q, np.linalg.norm(c - a), np.linalg.norm(c - b), way)
        right = _beyond(left, q, np.linalg.norm(d - c), np.linalg.norm(d - b), way)
        step = (left + right - p - q) / 2
        way = step / max(np.linalg.norm(step), 1e-9)
        out.append((left, right))
    flat = np.array(out)
    runs = (flat[:, 0] - flat[:, 1]).sum(axis=0)
    c, s = runs / max(np.linalg.norm(runs), 1e-9)
    flat = flat @ np.array([[c, -s], [s, c]])
    return flat - flat.reshape(-1, 2).min(0)


def _beyond(p, q, to_p, to_q, way):
    """The place so far from `p` and so far from `q`, on the left of who goes from `q` to `p`: where a strip that began at the top goes on. `way`: where it goes from a point."""
    step = q - p
    long = np.linalg.norm(step)
    if long < 1e-6:
        return p + way * to_p
    along = (to_p ** 2 - to_q ** 2 + long ** 2) / (2 * long)
    up = math.sqrt(max(to_p ** 2 - along ** 2, 0.0))
    return p + step / long * along + np.array((step[1], -step[0])) / long * up


def _lid(ring, number, name, first):
    """What closes an end: its outline flat on a strip of its own, level as the world is, in facets of four corners where it may be."""
    sides, middle = len(ring), ring.mean(axis=0)
    n = sum(np.cross(ring[k] - middle, ring[(k + 1) % sides] - middle) for k in range(sides))
    n = (-n if first else n) / np.linalg.norm(n)
    x = np.array((1.0, 0, 0) if abs(n[0]) < 0.8 else (0, 0, 1.0))
    x = x - (x @ n) * n
    x = x / np.linalg.norm(x)
    flat = np.stack([(ring - middle) @ x, (ring - middle) @ np.cross(n, x)], 1)
    seen = flat * (1, -1)
    seen = seen - seen.min(axis=0)
    # In bands from one side to the other; an outline that goes in is cut in ears.
    bands = [(k, k + 1, sides - 2 - k, sides - 1 - k) for k in range(sides // 2 - 1)] if sides % 2 == 0 else None
    if bands is None or not _bulges(flat):
        bands = [three[::-1] if first else three for three in triangles(flat)]
    out = []
    for band in bands:
        band = band[::-1] if first else band
        out.append(Facet(tuple(number[k] for k in band), name, tuple((float(seen[k][0]), float(seen[k][1])) for k in band)))
    return out, tuple(float(v) for v in np.ptp(seen, axis=0))


def _bulges(flat):
    """Whether an outline never goes in."""
    steps = np.roll(flat, -1, axis=0) - flat
    after = np.roll(steps, -1, axis=0)
    turns = steps[:, 0] * after[:, 1] - steps[:, 1] * after[:, 0]
    return bool((turns > -1e-9).all() or (turns < 1e-9).all())


# ------------------------------------------------------------------ the ones one asks for by name
def block(x0, x1, y0, y1, z0, z1, cut=0.0, taper=(1.0, 1.0)):
    """A box that stands, its upright edges cut by `cut`; `taper`: how wide its top is beside its foot, along x and z."""
    w, d = (x1 - x0) / 2, (z1 - z0) / 2
    foot = np.array([(x1 - w, y0, z0 + d)], float)[0]

    def ring(y, sx, sz):
        a, b = w * sx, d * sz
        c = min(cut, 0.95 * min(a, b))
        flat = [(a, -b + c), (a, b - c), (a - c, b), (-a + c, b), (-a, b - c), (-a, -b + c), (-a + c, -b), (a - c, -b)] if c else [(a, -b), (a, b), (-a, b), (-a, -b)]
        # Around +Y, across is +X and up is -Z.
        return np.array([(foot[0] + x, y, foot[2] - z) for x, z in flat])
    runs = ("east", "north_east", "north", "north_west", "west", "south_west", "south", "south_east") if cut else ("east", "north", "west", "south")
    return loft([ring(y0, 1, 1), ring(y1, *taper)], runs, lids=("down", "up"))


def prism(radius, sides, line, tall=None, turned=0.0):
    """A rod of `sides` flat sides; `radius` may be one number for each place of the line."""
    line = np.asarray(line, float)
    radii = np.broadcast_to(radius, len(line))
    return loft(rings(line, [round_(r, sides, tall and tall * r, turned) for r in radii], up=(0, 0, -1) if abs(line[-1][1] - line[0][1]) > abs(line[-1][2] - line[0][2]) else (0, 1, 0)))


def tube(line, radii, sides=4, flat=1.0, tip=True, up=(0, 1, 0), twist=0.0, holds=None, foot=True):
    """What follows a curve and thins to its end: a horn, a tail, a root. `radii`: from its foot to its end, spread evenly over its length; `flat`: how thick it is beside how wide;
    `tip`: it ends in a point; `foot`: closed where it begins."""
    line = np.asarray(line, float)
    wide = np.interp(shares(line), np.linspace(0, 1, len(radii)), radii)
    sections = [round_(max(r, 1e-3), sides, max(r, 1e-3) * flat) for r in wide]
    if tip:
        sections[-1] = np.zeros((sides, 2))
    return loft(rings(line, sections, up, twist), holds=holds, ends=(foot, not tip))


@dataclass(frozen=True)
class Branch:
    """What grows along a line and forks: an antler, a root, a dead tree. `points`: what it goes through, the first its foot; `radii`: from its foot to its tip; `forks`: [(at what share of its
    length, a branch whose points are counted from there)]."""
    points: tuple
    radii: tuple
    forks: tuple = ()
    steps: int = 2


def branched(branch, sides=4, holds=None, name="beam", foot=(0, 0, 0)):
    """A branch and all its forks, each a tube that ends in a point and begins inside the one it leaves. `holds`: the bone of it all."""
    line = spline([np.add(foot, p) for p in branch.points], branch.steps)
    tube_ = tube(line, branch.radii, sides, holds=[holds] * len(line) if holds else None)
    out = tube_.named(f"{name}.")
    far = shares(line)
    for k, (at, fork) in enumerate(branch.forks):
        out = out + branched(fork, sides, holds, f"{name}{k}", tuple(np.interp(at, far, line[:, i]) for i in range(3)))
    return out


def slab(outline, thick, edge=0.0, rim=0.0):
    """An outline (across, up) given a thickness along z, its middle at 0. `edge`: how thick it is at its rim, when it is thinner there; `rim`: how far in from the rim that goes."""
    outline = np.asarray(outline, float)
    if area(outline) < 0:
        outline = outline[::-1]
    at = lambda flat, z: np.c_[flat, np.full(len(flat), z)]
    half = thick / 2
    if not rim:
        return loft([at(outline, -half), at(outline, half)])
    inner = inset(outline, rim)
    e = edge / 2
    if e > 1e-6:
        return loft([at(inner, -half), at(outline, -e), at(outline, e), at(inner, half)])
    return loft([at(inner, -half), at(outline, 0.0), at(inner, half)])


def inset(outline, by):
    """An outline drawn in by `by`, its corners kept: a number, or one for each of its edges."""
    n = len(outline)
    by = np.broadcast_to(by, n)
    out = []
    for k in range(n):
        before, here, after = outline[k - 1], outline[k], outline[(k + 1) % n]
        one, two = (here - before) / np.linalg.norm(here - before), (after - here) / np.linalg.norm(after - here)
        # The two edges moved in, where they meet.
        a, b = here + by[k - 1] * np.array((-one[1], one[0])), here + by[k] * np.array((-two[1], two[0]))
        turns = one[0] * two[1] - one[1] * two[0]
        out.append((a + b) / 2 if abs(turns) < 1e-3 else a + one * (((b - a)[0] * two[1] - (b - a)[1] * two[0]) / turns))
    return np.array(out)
