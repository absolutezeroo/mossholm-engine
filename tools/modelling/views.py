"""A mesh without its coat: in clay, as a shadow, by its edges, by the way its facets look, by its strips and by the bones that hold it. Drawn by `character_models/render.py`, in Python: a
simulation, never a picture of the game."""
import math
import os
import sys

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "character_models"))
import render as R  # noqa: E402

CLAY, BACK, INK = (196, 186, 172), (150, 172, 150), (30, 32, 38)
LIGHT = (0.5, 0.75, -0.6)
# Hues far from one another, for bones and for strips.
HUES = ((214, 96, 44), (36, 108, 176), (92, 160, 72), (196, 64, 120), (226, 178, 60), (110, 84, 170), (60, 168, 170), (150, 98, 60), (128, 128, 128), (232, 142, 140), (70, 92, 60), (150, 190, 230))


def scene(mesh, paint="clay", points=None):
    """What `render.render` draws of a mesh. `paint`: `clay`, `shadow`, `ways`, `strips`, `texels`, `bones`, or a colour for each facet."""
    points = mesh.points if points is None else points
    now = mesh.at(points)
    triangles, of = now.triangles()
    flat = np.zeros(len(triangles), bool)
    if paint == "texels":
        # A chequer as large as the texels are, on every strip.
        tex = np.array([[(214, 206, 192, 255), (150, 140, 126, 255)], [(150, 140, 126, 255), (214, 206, 192, 255)]], np.uint8)
        tex = np.tile(tex, (128, 128, 1))
        where = [dict(zip(f.corners, f.uv)) for f in mesh.facets]
        uv = np.array([[where[k][n] for n in three] for three, k in zip(triangles, of)], float) * 2
        return {"P": points[triangles], "UV": uv, "N": now.normals()[of], "tex": tex}
    if isinstance(paint, str) and paint == "bones":
        bones = list(dict.fromkeys(b for one in mesh.holds for b in one))
        hue = lambda n: sum(np.array(HUES[bones.index(b) % len(HUES)], float) * w for b, w in mesh.holds[n].items())
        colours = [np.mean([hue(n) for n in three], axis=0) for three in triangles]
    elif isinstance(paint, str) and paint == "strips":
        names = list(mesh.strips)
        colours = [HUES[names.index(mesh.facets[k].strip) % len(HUES)] for k in of]
    elif isinstance(paint, str) and paint == "ways":
        colours, flat = [tuple(127 + 127 * n) for n in now.normals()[of]], ~flat
    elif isinstance(paint, str):
        colours = [INK if paint == "shadow" else CLAY] * len(triangles)
        flat = ~flat if paint == "shadow" else flat
    else:
        colours = [paint[k] for k in of]
    tex = np.array([[(*np.clip(c, 0, 255).astype(int), 255) for c in colours]], np.uint8)
    uv = np.repeat(np.stack([np.arange(len(triangles)) + 0.5, np.full(len(triangles), 0.5)], 1)[:, None], 3, axis=1)
    return {"P": points[triangles], "UV": uv, "N": now.normals()[of], "tex": tex, "flat": flat}


def span(mesh):
    """(its middle, how large it is)."""
    low, high = mesh.points.min(0), mesh.points.max(0)
    return tuple((low + high) / 2), float(max(high - low))


def shot(mesh, yaw, wide=(360, 320), paint="clay", pitch=8, near=1.0, text="", at=None, points=None, edges=False, ss=2):
    """One picture. `at`: (middle, size) to stand as for another; `edges`: every edge that is seen over it, as a wire."""
    middle, size = at or span(mesh)
    dist = (size * 1.28 / (2 * math.tan(math.radians(12))) + size / 2) * near
    image, depth = R.render(scene(mesh, paint, points), *wide, yaw=yaw, pitch=pitch, dist=dist, target=middle, bg=BACK if paint != "shadow" else (226, 226, 222), ss=ss, light=LIGHT, deep=True)
    if edges:
        _wire(image, depth, mesh, points, wide, yaw, pitch, dist, middle, ss)
    return R.label(image, text) if text else image


def _wire(image, depth, mesh, points, wide, yaw, pitch, dist, middle, ss):
    points = mesh.points if points is None else points
    pos, f, r, u = R.camera(yaw, pitch, dist, middle)
    focal = (wide[1] / 2) / math.tan(math.radians(24) / 2)
    d = points - pos
    z = d @ f
    x, y = wide[0] / 2 + focal * (d @ r) / z, wide[1] / 2 - focal * (d @ u) / z
    pen = ImageDraw.Draw(image)
    triangles, _ = mesh.at(points).triangles()
    drawn = {tuple(sorted(e)) for t in triangles for e in ((t[0], t[1]), (t[1], t[2]), (t[2], t[0]))}
    for a, b in drawn:
        steps = max(2, int(np.hypot(x[b] - x[a], y[b] - y[a]) / 3))
        last = None
        for t in np.linspace(0, 1, steps + 1):
            px, py, pz = x[a] + (x[b] - x[a]) * t, y[a] + (y[b] - y[a]) * t, 1 / ((1 - t) / z[a] + t / z[b])
            i, j = int(px * ss), int(py * ss)
            seen = 0 <= i < depth.shape[1] and 0 <= j < depth.shape[0] and pz <= depth[j, i] + 0.12
            if seen and last:
                pen.line([last, (px, py)], fill=INK)
            last = (px, py) if seen else None


def sheet(mesh, text="", beside=None):
    """A model before its coat, each picture from the same place and in the same light. `beside`: another, in clay and as a shadow, from as far."""
    at = span(mesh) if beside is None else max(span(mesh), span(beside), key=lambda one: one[1])
    near, wide = 0.66, (452, 380)
    look = lambda yaw, paint="clay", **more: shot(mesh, yaw, wide, paint, near=near, at=at, **more)
    lines = [[look(40, text=text), look(90), look(0), look(180)],
             [look(140, pitch=30), look(0, pitch=89), look(40, edges=True, text="edges"), look(40, "ways", text="ways")],
             [look(40, "strips", text="strips"), look(40, "texels", text="texels"), look(40, "bones", text="bones"), look(90, "bones")],
             [shot(mesh, yaw, (224, 200), "shadow", pitch=3, near=far, at=at, ss=1) for far in (near, 3.0) for yaw in (90, 40, 0, 180)]]
    if beside is not None:
        lines.append([shot(beside, yaw, wide, paint, near=near, at=at, text="before") for yaw, paint in ((40, "clay"), (90, "clay"), (90, "shadow"), (40, "shadow"))])
    return R.column([R.row(line) for line in lines])
