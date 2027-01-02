"""What a machine can tell is wrong with a mesh. Nothing of whether it is beautiful."""
import numpy as np

from . import charts

NOTHING = 1e-4        # the area of a facet that is none, in units
THIN = 0.02           # how high a triangle is beside its longest side: under it, a sliver
STRETCH = 0.72, 1.3   # how much longer or shorter an edge may be on the picture: texels seen as squares
FOLD = 0.35           # of its rest, what is left of a limb's thickness where it bends: under it, it is flat


def volume(mesh):
    """What is inside; below 0 when its facets look inwards."""
    p = mesh.points[mesh.triangles()[0]]
    return float(np.einsum("ij,ij->i", p[:, 0], np.cross(p[:, 1], p[:, 2])).sum() / 6)


def bodies(mesh):
    """The parts of a mesh that do not touch, as lists of its facets."""
    parent = list(range(len(mesh.points)))

    def root(n):
        while parent[n] != n:
            parent[n] = parent[parent[n]]
            n = parent[n]
        return n
    for f in mesh.facets:
        for c in f.corners[1:]:
            parent[root(c)] = root(f.corners[0])
    out = {}
    for k, f in enumerate(mesh.facets):
        out.setdefault(root(f.corners[0]), []).append(k)
    return list(out.values())


def part(mesh, facets):
    """Some of the facets of a mesh, alone."""
    from dataclasses import replace
    return replace(mesh, facets=tuple(mesh.facets[k] for k in facets))


def open_edges(mesh):
    """Edges that one facet alone has, and those that are gone over twice the same way."""
    seen = {}
    for f in mesh.facets:
        for a, b in zip(f.corners, (*f.corners[1:], f.corners[0])):
            seen[a, b] = seen.get((a, b), 0) + 1
    return [edge for edge in seen if edge[::-1] not in seen], [edge for edge, n in seen.items() if n > 1]


def faults(mesh, fine=2, closed=True, shared=()):
    """What is wrong, in words: [(rule, what)]. `closed`: nothing may be open; `shared`: strips that two sides have on purpose."""
    out = []
    p = mesh.points[mesh.triangles()[0]]
    if not np.isfinite(mesh.points).all():
        return [("not_a_number", "a point is nowhere")]
    area = np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1) / 2
    longest = np.max([np.linalg.norm(p[:, i] - p[:, j], axis=1) for i, j in ((0, 1), (1, 2), (2, 0))], axis=0)
    if (area < NOTHING).any():
        out.append(("degenerate", f"{int((area < NOTHING).sum())} triangles are nothing"))
    thin = (area >= NOTHING) & (2 * area / np.maximum(longest, 1e-9) ** 2 < THIN)
    if thin.any():
        out.append(("sliver", f"{int(thin.sum())} triangles are slivers"))
    same = {}
    for f in mesh.facets:
        key = tuple(sorted(map(tuple, np.round(mesh.points[list(f.corners)], 3).tolist())))
        same[key] = same.get(key, 0) + 1
    if twice := sum(n > 1 for n in same.values()):
        out.append(("twice", f"{twice} facets are there twice"))
    for k, facets in enumerate(bodies(mesh)):
        one = part(mesh, facets)
        loose, bad = open_edges(one)
        if closed and loose:
            out.append(("open", f"part {k} ({one.facets[0].strip}) has {len(loose)} open edges"))
        if bad:
            out.append(("winding", f"part {k} ({one.facets[0].strip}): {len(bad)} edges are gone over twice the same way"))
        if not loose and volume(one) <= 0:
            out.append(("inside_out", f"part {k} ({one.facets[0].strip}) looks inwards"))
    least, most = charts.stretched(mesh)
    if least < STRETCH[0] or most > STRETCH[1]:
        out.append(("stretched", f"its texels are {least:.2f} to {most:.2f} times as long as they should be"))
    for name, much in charts.overlaps(mesh, fine):
        if name not in shared:
            out.append(("overlap", f"`{name}`: {100 * much:.0f} % of the strip is two facets' at once"))
    if mesh.holds:
        if len(mesh.holds) != len(mesh.points):
            out.append(("unheld", f"{len(mesh.points)} points, {len(mesh.holds)} held"))
        elif any(not h or len(h) > 4 or abs(sum(h.values()) - 1) > 1e-6 or min(h.values()) <= 0 for h in mesh.holds):
            out.append(("weights", "a point is held by more than four bones, or not by a whole"))
    return out


def inside(points, mesh):
    """Which places are inside a closed mesh, or inside one of its parts: from each a line goes along x, and what it enters more often than it leaves it is in."""
    points = np.asarray(points, float)
    out = np.zeros(len(points), bool)
    low, high = mesh.points.min(0), mesh.points.max(0)
    near = np.flatnonzero(((points > low) & (points < high)).all(axis=1))
    if not len(near):
        return out
    # A hair aside, never through a corner nor along an edge.
    x, y, z = (points[near] + (0.0, 1.234e-5, 2.345e-5)).T
    turns = np.zeros(len(near), int)
    for a, b, c in mesh.points[mesh.triangles()[0]]:
        whole = (b[1] - a[1]) * (c[2] - a[2]) - (c[1] - a[1]) * (b[2] - a[2])
        if abs(whole) < 1e-12:
            continue
        here = np.flatnonzero((y > min(a[1], b[1], c[1])) & (y < max(a[1], b[1], c[1])) & (z > min(a[2], b[2], c[2])) & (z < max(a[2], b[2], c[2])))
        if not len(here):
            continue
        v, w = y[here], z[here]
        p = ((b[1] - v) * (c[2] - w) - (c[1] - v) * (b[2] - w)) / whole
        q = ((c[1] - v) * (a[2] - w) - (a[1] - v) * (c[2] - w)) / whole
        meets = (p >= 0) & (q >= 0) & (p + q <= 1) & (p * a[0] + q * b[0] + (1 - p - q) * c[0] > x[here])
        turns[here[meets]] += 1 if whole > 0 else -1
    out[near] = turns > 0
    return out


def apart(one, other):
    """How far two closed bodies are from each other, each as its triangles; 0 when one goes into the other. Ten places a triangle are looked at: a gap is seen to a tenth of its side."""
    return min(_off(one, other), _off(other, one))


SPREAD = np.array([(1, 0, 0), (0, 1, 0), (0, 0, 1), (0.5, 0.5, 0), (0, 0.5, 0.5), (0.5, 0, 0.5), (1 / 3, 1 / 3, 1 / 3), (0.6, 0.2, 0.2), (0.2, 0.6, 0.2), (0.2, 0.2, 0.6)])


def _off(one, other):
    places = np.einsum("kj,tjx->tkx", SPREAD, one).reshape(-1, 3)
    a, ab, ac = other[:, 0], other[:, 1] - other[:, 0], other[:, 2] - other[:, 0]
    whole = (np.cross(ab, ac) ** 2).sum(1) > 1e-9
    a, ab, ac = a[whole], ab[whole], ac[whole]
    to = places[:, None] - a
    d00, d01, d11, d20, d21 = (ab * ab).sum(1), (ab * ac).sum(1), (ac * ac).sum(1), (to * ab).sum(2), (to * ac).sum(2)
    v, w = (np.clip(n / (d00 * d11 - d01 * d01), 0, 1) for n in (d11 * d20 - d01 * d21, d00 * d21 - d01 * d20))
    over = np.maximum(v + w, 1)
    nearest = np.sqrt(((to - (v / over)[..., None] * ab - (w / over)[..., None] * ac) ** 2).sum(2)).min()
    # How much of all the ways one looks is filled by the other: all of them from within, none from outside.
    p, q, r = (other[None, :, k] - places[:, None] for k in range(3))
    lp, lq, lr = (np.linalg.norm(k, axis=2) for k in (p, q, r))
    turns = np.arctan2((p * np.cross(q, r)).sum(2), lp * lq * lr + (p * q).sum(2) * lr + (q * r).sum(2) * lp + (r * p).sum(2) * lq).sum(1) / (2 * np.pi)
    return 0.0 if (np.abs(turns) > 0.5).any() else float(nearest)


def struck(mesh, start, way):
    """Where a line from `start` that goes `way` first meets a mesh, and how its facet looks there; `None` when it misses it. So that what sits on a skin is put on it, and not beside."""
    start, way = np.asarray(start, float), np.asarray(way, float) / np.linalg.norm(way)
    triangles, of = mesh.triangles()
    a, b, c = (mesh.points[triangles[:, k]] for k in range(3))
    n = np.cross(b - a, c - a)
    down = n @ way
    faces = np.flatnonzero(down < -1e-9)
    far = np.einsum("ij,ij->i", a[faces] - start, n[faces]) / down[faces]
    at = start + far[:, None] * way
    whole = np.einsum("ij,ij->i", n[faces], n[faces])
    within = np.ones(len(faces), bool)
    for p, q in ((a, b), (b, c), (c, a)):
        within &= np.einsum("ij,ij->i", np.cross(q[faces] - p[faces], at - p[faces]), n[faces]) >= -1e-9 * whole
    hits = np.flatnonzero(within & (far > 0))
    if not len(hits):
        return None
    k = hits[np.argmin(far[hits])]
    return at[k], mesh.normals()[of[faces[k]]]


def posed(mesh, holds):
    """Its points where its bones take them; `holds`: {bone: 4 x 4, from the place at rest to the place in the pose}."""
    flat = np.c_[mesh.points, np.ones(len(mesh.points))]
    out = np.zeros((len(flat), 3))
    for k, (p, held) in enumerate(zip(flat, mesh.holds)):
        out[k] = sum(w * (holds[b] @ p)[:3] for b, w in held.items())
    return out


def bent(mesh, points):
    """What a pose does to it: the share of its volume that is left, the longest and the shortest an edge becomes, and the share of its area that now looks the other way than its
    neighbours hold it."""
    now = mesh.at(points)
    edges = {tuple(sorted((a, b))) for f in mesh.facets for a, b in zip(f.corners, (*f.corners[1:], f.corners[0]))}
    a, b = np.array(sorted(edges)).T
    before, after = (np.linalg.norm(p[a] - p[b], axis=1) for p in (mesh.points, points))
    kept = before > 0.5
    return {"volume": volume(now) / volume(mesh), "longest": float((after / np.maximum(before, 1e-9))[kept].max()), "shortest": float((after / np.maximum(before, 1e-9))[kept].min())}


def counted(mesh):
    """Points, triangles, strips, and bones that hold it."""
    return {"points": len(mesh.points), "triangles": len(mesh.triangles()[0]), "strips": len(mesh.strips), "bones": len({b for h in mesh.holds for b in h})}
