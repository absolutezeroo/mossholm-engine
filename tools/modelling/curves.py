"""Lines in space that a form follows, and how its sections stand on them. Those of a picture are in `pixel_art/drawing/paths.py`: they count in pixels, and these do not."""
import numpy as np


def spline(points, steps):
    """A curve through every point, `steps` places between two of them (Catmull-Rom). Few: each is a ring of facets."""
    points = [np.array(p, float) for p in points]
    if len(points) < 3:
        return np.array([points[0] + (points[-1] - points[0]) * k / steps for k in range(steps + 1)])
    line = [2 * points[0] - points[1], *points, 2 * points[-1] - points[-2]]
    out = []
    for a, b, c, d in zip(line, line[1:], line[2:], line[3:]):
        for t in np.arange(steps) / steps:
            out.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t ** 2 + (3 * b - a - 3 * c + d) * t ** 3))
    return np.array([*out, points[-1]])


def shares(line):
    """How far along it each place is, from 0 to 1."""
    steps = np.linalg.norm(np.diff(line, axis=0), axis=1)
    far = np.concatenate([[0.0], np.cumsum(steps)])
    return far / max(far[-1], 1e-9)


def along(line):
    """Which way a line goes at each of its places, each of length 1."""
    line = np.asarray(line, float)
    steps = np.diff(line, axis=0)
    steps = steps / np.maximum(np.linalg.norm(steps, axis=1, keepdims=True), 1e-9)
    ways = np.concatenate([steps[:1], steps[:-1] + steps[1:], steps[-1:]])
    return ways / np.maximum(np.linalg.norm(ways, axis=1, keepdims=True), 1e-9)


def frames(line, up=(0, 1, 0)):
    """(across, up) at each place of a line, square to it: what was up at its beginning is carried along without a twist."""
    ways = along(line)
    up = np.array(up, float)
    up = up - (up @ ways[0]) * ways[0]
    if np.linalg.norm(up) < 1e-3:
        up = np.cross(ways[0], (1.0, 0.0, 0.0))
    up = up / np.linalg.norm(up)
    out = []
    for before, way in zip([ways[0], *ways], ways):
        # The turn that takes the last way to this one, on what was up.
        axis, cos = np.cross(before, way), float(before @ way)
        up = up * cos + np.cross(axis, up) + axis * (axis @ up) / max(1 + cos, 1e-6)
        up = up - (up @ way) * way
        up = up / np.linalg.norm(up)
        out.append((np.cross(up, way), up))
    return out


def turned(vector, axis, degrees):
    """A vector turned around an axis of length 1."""
    a = np.radians(degrees)
    vector, axis = np.asarray(vector, float), np.asarray(axis, float)
    return vector * np.cos(a) + np.cross(axis, vector) * np.sin(a) + axis * (axis @ vector) * (1 - np.cos(a))
