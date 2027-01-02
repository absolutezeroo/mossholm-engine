"""Points, and facets of three or four corners between them. Each facet lies on a named strip of the picture, at places counted in units as the body is: a texel is as large everywhere.
A point may be held by several bones. A mesh never changes: what is done to one gives another."""
from dataclasses import dataclass, field, replace
from functools import cached_property

import numpy as np

from .curves import turned as _turned


@dataclass(frozen=True)
class Facet:
    corners: tuple     # numbers of points, counter-clockwise seen from outside
    strip: str
    uv: tuple          # a place on the strip for each corner, in units


@dataclass(frozen=True)
class Mesh:
    points: np.ndarray
    facets: tuple
    # The bones that hold each point: {bone: how much}, whose sum is 1. Empty for what no bone holds.
    holds: tuple = ()
    strips: dict = field(default_factory=dict)   # name: (across, along), in units

    def __add__(self, other):
        """Both, each with its own points: they go into each other, and are not sewn."""
        if shared := set(self.strips) & set(other.strips):
            if any(not np.allclose(self.strips[one], other.strips[one]) for one in shared):
                raise ValueError(f"two strips of one name: {sorted(shared)}")
        n = len(self.points)
        if bool(self.holds) != bool(other.holds):
            raise ValueError("one of the two is held by bones, and the other is not")
        more = tuple(replace(f, corners=tuple(c + n for c in f.corners)) for f in other.facets)
        return Mesh(np.concatenate([self.points, other.points]), self.facets + more, self.holds + other.holds, {**self.strips, **other.strips})

    def at(self, points):
        return replace(self, points=np.asarray(points, float))

    def moved(self, x=0.0, y=0.0, z=0.0):
        return self.at(self.points + (x, y, z))

    def turned(self, axis, degrees, about=(0, 0, 0)):
        about = np.array(about, float)
        axis = np.array(axis, float) / np.linalg.norm(axis)
        return self.at([_turned(p - about, axis, degrees) + about for p in self.points])

    def mirrored(self, name=lambda strip: strip, bone=lambda bone: bone):
        """Seen in a mirror across x = 0. `name` and `bone` give those of the other side; a strip that keeps its name is shared, and both sides have one picture."""
        facets = tuple(Facet(f.corners[::-1], name(f.strip), f.uv[::-1]) for f in self.facets)
        holds = tuple({bone(b): w for b, w in one.items()} for one in self.holds)
        return Mesh(self.points * (-1, 1, 1), facets, holds, {name(s): size for s, size in self.strips.items()})

    def held(self, hold):
        """Held by one bone, or as a function of a place says: {bone: how much}."""
        told = (lambda _: {hold: 1.0}) if isinstance(hold, str) else hold
        return replace(self, holds=tuple(settled(told(p)) for p in self.points))

    def named(self, before):
        """Its strips, each with this before its name."""
        return replace(self, facets=tuple(replace(f, strip=before + f.strip) for f in self.facets), strips={before + s: size for s, size in self.strips.items()})

    def normals(self):
        """Which way each facet looks: its mean when its corners are not in one plane. A line of 0 for one that is nothing."""
        out = np.zeros((len(self.facets), 3))
        for k, f in enumerate(self.facets):
            p = self.points[list(f.corners)]
            n = np.cross(p[2] - p[0], p[3] - p[1]) if len(p) == 4 else np.cross(p[1] - p[0], p[2] - p[0])
            long = np.linalg.norm(n)
            out[k] = n / long if long > 1e-9 else 0
        return out

    def areas(self):
        t = self.points[self.triangles()[0]]
        out = np.zeros(len(self.facets))
        np.add.at(out, self.triangles()[1], np.linalg.norm(np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]), axis=1) / 2)
        return out

    def soft(self):
        """Which way the body looks at each point, as if it were round: what light painted on it goes by. The facets themselves stay flat."""
        out, normals, areas = np.zeros((len(self.points), 3)), self.normals(), self.areas()
        for f, n, a in zip(self.facets, normals, areas):
            out[list(f.corners)] += n * a
        return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)

    def split(self, facet):
        """A facet as triangles, places in its corners: a bent one along the edge that leaves the body full."""
        if len(facet.corners) == 3:
            return ((0, 1, 2),)
        a, b, c, d = self.points[list(facet.corners)]
        bulges = np.cross(c - a, d - b) @ (b + d - a - c)
        return ((0, 1, 3), (1, 2, 3)) if bulges > 1e-9 else ((0, 1, 2), (0, 2, 3))

    def triangles(self):
        """(three points each, the facet each is of)."""
        return self._triangles

    @cached_property
    def _triangles(self):
        out, of = [], []
        for k, f in enumerate(self.facets):
            for three in self.split(f):
                out.append([f.corners[i] for i in three])
                of.append(k)
        return np.array(out, int).reshape(-1, 3), np.array(of, int)

    def quads(self, about=(0, 0, 0)):
        """[(corners from `about`, places on the strip, bones that hold each, normal, strip)] of its triangles, as they are written."""
        out, normals = [], self.normals()
        points = self.points - np.array(about, float)
        for f, n in zip(self.facets, normals):
            for three in (range(4),) if len(f.corners) == 4 and self.split(f)[0] == (0, 1, 2) else self.split(f):
                at = [f.corners[i] for i in three]
                out.append(([[round(float(v), 4) for v in points[i]] for i in at], [f.uv[i] for i in three], [self.holds[i] for i in at] if self.holds else None, tuple(map(float, n)), f.strip))
        return out


def settled(hold, most=4):
    """Bones and how much each holds, at most `most` of them, whose sum is 1."""
    kept = sorted(((w, b) for b, w in hold.items() if w > 0.004), reverse=True)[:most]
    whole = sum(w for w, _ in kept)
    if not whole:
        raise ValueError(f"held by nothing: {hold}")
    return {b: w / whole for w, b in kept}
