"""Outlines, as lines of (across, up), counter-clockwise for who looks at them with across to the right. What a form is cut like somewhere along its length: lofts join those with as many
corners."""
import math
from dataclasses import dataclass

import numpy as np

# The runs of a square section, in its order.
SQUARE = ("right", "top", "left", "bottom")


@dataclass(frozen=True)
class Square:
    """A section with four corners and flat sides: our world is square, and so is what lives in it. `wide`: half its width; `up`, `down`: from its middle to its top and to its bottom; `top`,
    `bottom`: how wide it is there, a share of `wide`."""
    wide: float
    up: float
    down: float
    top: float = 1.0
    bottom: float = 1.0

    def outline(self):
        t, b = self.wide * self.top, self.wide * self.bottom
        return np.array([(b, -self.down), (t, self.up), (-t, self.up), (-b, -self.down)], float)


def round_(radius, sides, tall=None, turned=0.0):
    """A regular outline of `sides` corners; `tall`: its radius upwards, when it is not the same. `turned` in degrees: at 0 a flat edge faces the right."""
    at = np.radians(turned + (np.arange(sides) - 0.5) * 360 / sides)
    return np.stack([radius * np.cos(at), (tall or radius) * np.sin(at)], 1)


def area(outline):
    """Above 0 when it turns counter-clockwise."""
    x, y = np.asarray(outline, float).T
    return float(np.sum(x * np.roll(y, -1) - np.roll(x, -1) * y) / 2)


def triangles(outline):
    """The corners of an outline without holes, three by three: ears cut one after the other, the one that is nearest to an even triangle first."""
    outline = np.asarray(outline, float)
    left = list(range(len(outline)))
    if area(outline) < 0:
        left.reverse()
    out = []

    def cross(a, b, c):
        return float((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
    n = len(outline)
    for i in range(n):
        for j in range(i + 2, n - (i == 0)):
            a, b, c, d = outline[i], outline[i + 1], outline[j], outline[(j + 1) % n]
            if cross(a, b, c) * cross(a, b, d) < 0 and cross(c, d, a) * cross(c, d, b) < 0:
                raise ValueError("this outline crosses itself")
    while len(left) > 3:
        best = None
        for k in range(len(left)):
            i, j, m = left[k - 1], left[k], left[(k + 1) % len(left)]
            a, b, c = outline[i], outline[j], outline[m]
            if cross(a, b, c) <= 1e-9:
                continue
            if any(min(cross(a, b, p), cross(b, c, p), cross(c, a, p)) > -1e-9 for n in left if n not in (i, j, m) for p in [outline[n]]):
                continue
            sides = [math.dist(a, b), math.dist(b, c), math.dist(c, a)]
            good = cross(a, b, c) / max(sides) ** 2
            if best is None or good > best[0] + 1e-9:
                best = good, k, (i, j, m)
        if best is None:
            raise ValueError("this outline cannot be cut: it goes back over itself")
        out.append(best[2])
        del left[best[1]]
    return [*out, tuple(left)]
