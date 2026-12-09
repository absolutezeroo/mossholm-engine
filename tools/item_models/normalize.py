"""Brings held-item .bbmodel files to the item convention of ADR 0023, and previews them.

Usage:
  python -I tools/item_models/normalize.py <source_dir>        # writes content/core/models/items/
  python -I tools/item_models/normalize.py --preview <out.png>  # contact sheet of the outputs

Convention (ADR 0023, skill `voxel-character-art`): Generic ("free") format, 1 Blockbench
unit = 1 voxel (1/32 block), the item upright with its head toward +Y, its striking edge
toward -Z, and the origin at the centre of the grip.

Sources (for instance PixMesh exports) are modelled upright and centred on X/Z but each
faces its own way. Each output keeps the source elements untouched except for one
translation (grip centre to the origin), and wraps them in one root group `item`, pivot at
the origin, whose rotation turns the head and edge to the convention. Lossless: no cube is
converted to a mesh and no UV is rewritten, so the file stays editable in Blockbench, and
the glTF export carries the rotation as the root node's transform.

Export each written .bbmodel to .glb from Blockbench (File > Export > glTF, binary) once
the item renderer exists (item system step I0).
"""
import base64
import io
import json
import math
import os
import sys
import uuid

from PIL import Image, ImageDraw

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(REPO, "content", "core", "models", "items")

# source file stem -> (output stem, root rotation in degrees (x, y, z), grip).
# The grip is the name of the element whose centre is the grip, or explicit (x, y, z).
# Rotation y = 90 turns +X toward -Z (right-handed, as in Blockbench); 180 turns +Z toward
# -Z. Shovels are modelled blade down: z = 180 puts the blade up.
ITEMS = {
    "low-poly-wooden-axe": ("wooden_axe", (0, 90, 0), "grip"),
    "low-poly-wooden-hammer": ("wooden_hammer", (0, 90, 0), "grip"),
    "low-poly-wooden-hoe": ("wooden_hoe", (0, 180, 0), "handle_grip"),
    "low-poly-wooden-knife": ("wooden_knife", (0, 180, 0), "handle"),
    "low-poly-wooden-pickaxe": ("wooden_pickaxe", (0, 90, 0), "grip"),
    "low-poly-wooden-shovel": ("wooden_shovel", (0, 0, 180), "handle_grip"),
    "low-poly-wooden-sword": ("wooden_sword", (0, 90, 0), "grip"),
    "low-poly-primitive-flint-axe": ("flint_axe", (0, 180, 0), "grip_wrap"),
    "low-poly-primitive-flint-hammer": ("flint_hammer", (0, 90, 0), "grip_wrap"),
    # No grip element: the middle of the lower handle, as on the other tools.
    "low-poly-primitive-flint-hoe": ("flint_hoe", (0, 180, 0), (0.0, 6.5, -0.25)),
    "low-poly-primitive-flint-knife": ("flint_knife", (0, 90, 0), "handle"),
    "low-poly-primitive-flint-pickaxe": ("flint_pickaxe", (0, 90, 0), "grip_wrap"),
    "low-poly-primitive-flint-shovel": ("flint_shovel", (0, 0, 180), "grip_wrap"),
}

# Items whose striking end is shorter than their back end, so the geometric check cannot
# tell the edge: checked by eye on the preview instead.
EDGE_CHECK_SKIP = {
    "flint_hammer",  # the flat flint face strikes, the longer pointed peen is behind
}

ROOT_UUID_NS = uuid.UUID("6f1d3c2a-9a51-4c0e-8f3e-2b7f61a0c9d4")


def euler(v, r):
    """Rotates v by Blockbench Euler angles r (degrees), applied X, then Y, then Z."""
    x, y, z = v
    rx, ry, rz = (math.radians(a) for a in r)
    y, z = y * math.cos(rx) - z * math.sin(rx), y * math.sin(rx) + z * math.cos(rx)
    x, z = x * math.cos(ry) + z * math.sin(ry), -x * math.sin(ry) + z * math.cos(ry)
    x, y = x * math.cos(rz) - y * math.sin(rz), x * math.sin(rz) + y * math.cos(rz)
    return [x, y, z]


def cube_points(e):
    f, t, o = e["from"], e["to"], e.get("origin", [0, 0, 0])
    r = e.get("rotation", [0, 0, 0])
    for x in (f[0], t[0]):
        for y in (f[1], t[1]):
            for z in (f[2], t[2]):
                p = euler([x - o[0], y - o[1], z - o[2]], r)
                yield [p[i] + o[i] for i in range(3)]


def element_points(e):
    if e.get("type") == "mesh":
        o, r = e.get("origin", [0, 0, 0]), e.get("rotation", [0, 0, 0])
        for v in e["vertices"].values():
            p = euler(v, r)
            yield [p[i] + o[i] for i in range(3)]
    else:
        yield from cube_points(e)


def centre(points):
    pts = list(points)
    return [(min(p[i] for p in pts) + max(p[i] for p in pts)) / 2 for i in range(3)]


def shift(e, d):
    for key in ("from", "to", "origin"):
        if key in e:
            e[key] = [round(e[key][i] - d[i], 4) for i in range(3)]


def normalize(src, stem, rotation, grip):
    model = json.load(open(src, encoding="utf-8"))
    if model.get("meta", {}).get("model_format") != "free":
        raise SystemExit(f"{src}: not a Generic (free) model")
    if model.get("groups") or any(isinstance(o, dict) for o in model["outliner"]):
        raise SystemExit(f"{src}: already has groups, normalise it by hand")
    if isinstance(grip, str):
        found = [e for e in model["elements"] if e["name"] == grip]
        if len(found) != 1:
            raise SystemExit(f"{src}: expected one element named {grip!r}")
        g = centre(element_points(found[0]))
    else:
        g = list(grip)
    for e in model["elements"]:
        shift(e, g)
    group = {
        "name": "item",
        "uuid": str(uuid.uuid5(ROOT_UUID_NS, stem)),
        "origin": [0.0, 0.0, 0.0],
        "rotation": list(rotation),
        "export": True,
    }
    model["groups"] = [group]
    model["outliner"] = [dict(group, isOpen=True, children=model["outliner"])]
    model["name"] = stem
    for tex in model.get("textures", []):
        tex["name"] = f"{stem}.png"
    path = os.path.join(OUT, f"{stem}.bbmodel")
    text = json.dumps(model, indent=1, ensure_ascii=False) + "\n"
    if not os.path.exists(path) or open(path, encoding="utf-8").read() != text:
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    return model


def world_points(model):
    """Every element's points after the root group's rotation (the in-game pose)."""
    rot = model["groups"][0]["rotation"] if model.get("groups") else (0, 0, 0)
    for e in model["elements"]:
        for p in element_points(e):
            yield euler(p, rot)


def check(model, stem):
    """The convention, as far as geometry tells: grip at the origin, head up, edge to -Z."""
    pts = list(world_points(model))
    lo = [min(p[i] for p in pts) for i in range(3)]
    hi = [max(p[i] for p in pts) for i in range(3)]
    problems = []
    if hi[1] < -lo[1]:
        problems.append("head is not toward +Y")
    # The head (upper third) must reach at least as far toward -Z as toward +Z.
    top = [p for p in pts if p[1] > lo[1] + 2 * (hi[1] - lo[1]) / 3]
    if stem not in EDGE_CHECK_SKIP and top and -min(p[2] for p in top) + 0.5 < max(p[2] for p in top):
        problems.append("head reaches further toward +Z than -Z")
    size = [round(hi[i] - lo[i], 1) for i in range(3)]
    print(f"  {stem:16} size {size}  y {lo[1]:.1f}..{hi[1]:.1f}  "
          f"{'OK' if not problems else 'CHECK: ' + '; '.join(problems)}")
    return not problems


# --- preview -----------------------------------------------------------------------------

CUBE_FACES = {
    "north": lambda f, t: [(t[0], t[1], f[2]), (f[0], t[1], f[2]), (f[0], f[1], f[2]), (t[0], f[1], f[2])],
    "south": lambda f, t: [(f[0], t[1], t[2]), (t[0], t[1], t[2]), (t[0], f[1], t[2]), (f[0], f[1], t[2])],
    "east": lambda f, t: [(t[0], t[1], t[2]), (t[0], t[1], f[2]), (t[0], f[1], f[2]), (t[0], f[1], t[2])],
    "west": lambda f, t: [(f[0], t[1], f[2]), (f[0], t[1], t[2]), (f[0], f[1], t[2]), (f[0], f[1], f[2])],
    "up": lambda f, t: [(f[0], t[1], f[2]), (t[0], t[1], f[2]), (t[0], t[1], t[2]), (f[0], t[1], t[2])],
    "down": lambda f, t: [(f[0], f[1], t[2]), (t[0], f[1], t[2]), (t[0], f[1], f[2]), (f[0], f[1], f[2])],
}


def texture(model):
    src = model["textures"][0]["source"]
    return Image.open(io.BytesIO(base64.b64decode(src.split(",", 1)[1]))).convert("RGBA")


def faces(model):
    """(world polygon, colour) per face, coloured by the texel at the face's UV centre."""
    tex = texture(model)
    res = model["resolution"]
    sx, sy = tex.width / res["width"], tex.height / res["height"]
    rot = model["groups"][0]["rotation"] if model.get("groups") else (0, 0, 0)

    def colour(u, v):
        px = min(max(int(u * sx), 0), tex.width - 1)
        py = min(max(int(v * sy), 0), tex.height - 1)
        return tex.getpixel((px, py))

    for e in model["elements"]:
        o, r = e.get("origin", [0, 0, 0]), e.get("rotation", [0, 0, 0])

        def world(p, mesh):
            q = euler(p if mesh else [p[i] - o[i] for i in range(3)], r)
            return euler([q[i] + o[i] for i in range(3)], rot)

        if e.get("type") == "mesh":
            for face in e["faces"].values():
                keys = face["vertices"]
                if len(keys) < 3:
                    continue
                uv = face.get("uv", {})
                us = [uv[k][0] for k in keys if k in uv] or [0]
                vs = [uv[k][1] for k in keys if k in uv] or [0]
                poly = [world(e["vertices"][k], True) for k in keys]
                if len(poly) == 4:  # Blockbench quads are stored in fan order 0 1 3 2
                    poly = [poly[0], poly[1], poly[3], poly[2]]
                yield poly, colour(sum(us) / len(us), sum(vs) / len(vs))
        else:
            for name, face in e.get("faces", {}).items():
                if face.get("texture") is None:
                    continue
                u1, v1, u2, v2 = face["uv"]
                poly = [world(p, False) for p in CUBE_FACES[name](e["from"], e["to"])]
                yield poly, colour((u1 + u2) / 2, (v1 + v2) / 2)


def render(model, yaw, pitch, scale=8, size=300):
    img = Image.new("RGB", (size, size), (40, 44, 52))
    draw = ImageDraw.Draw(img)
    cy, sy_, cp, sp = math.cos(math.radians(yaw)), math.sin(math.radians(yaw)), \
        math.cos(math.radians(pitch)), math.sin(math.radians(pitch))

    def view(p):
        x, y, z = p
        x, z = x * cy + z * sy_, -x * sy_ + z * cy
        y, z = y * cp - z * sp, y * sp + z * cp
        return x, y - 12, z  # grip at the origin: shift down so the head fits

    polys = []
    for poly, col in faces(model):
        v = [view(p) for p in poly]
        a, b, c = v[0], v[1], v[2]
        n = ((b[1] - a[1]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[1] - a[1]),
             (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]),
             (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
        length = math.sqrt(sum(k * k for k in n)) or 1
        shade = 0.5 + 0.5 * abs(n[2]) / length
        depth = sum(p[2] for p in v) / len(v)
        pts = [(size / 2 + p[0] * scale, size / 2 - p[1] * scale) for p in v]
        polys.append((depth, pts, tuple(int(col[i] * shade) for i in range(3))))
    for _, pts, col in sorted(polys, key=lambda p: p[0]):  # far (low z) first
        draw.polygon(pts, fill=col)
    # Origin marker (grip centre) and the -Z direction.
    o = view((0, 0, 0))
    ox, oy = size / 2 + o[0] * scale, size / 2 - o[1] * scale
    draw.ellipse((ox - 3, oy - 3, ox + 3, oy + 3), outline=(255, 60, 60))
    return img


def preview(out):
    files = sorted(f for f in os.listdir(OUT) if f.endswith(".bbmodel"))
    # Front (camera on -Z looking +Z: the edge faces the viewer), side (camera on -X: -Z is
    # on the left), 3/4.
    views = [(180, 0), (90, 0), (145, 20)]
    cell = 300
    sheet = Image.new("RGB", (cell * len(views), (cell + 18) * len(files)), (20, 20, 20))
    draw = ImageDraw.Draw(sheet)
    for row, name in enumerate(files):
        model = json.load(open(os.path.join(OUT, name), encoding="utf-8"))
        for col, (yaw, pitch) in enumerate(views):
            sheet.paste(render(model, yaw, pitch), (col * cell, row * (cell + 18) + 18))
        draw.text((4, row * (cell + 18) + 3),
                  f"{name}   front (from -Z) / side (from -X, -Z on the left) / 3-4; red ring = grip origin",
                  fill=(230, 230, 230))
    sheet.save(out)
    print(f"preview: {out}")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--preview":
        preview(sys.argv[2])
        return
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    os.makedirs(OUT, exist_ok=True)
    ok = True
    for name in sorted(os.listdir(sys.argv[1])):
        stem, ext = os.path.splitext(name)
        if ext != ".bbmodel":
            continue
        if stem not in ITEMS:
            print(f"  skipped {name}: not in ITEMS")
            continue
        out_stem, rotation, grip = ITEMS[stem]
        model = normalize(os.path.join(sys.argv[1], name), out_stem, rotation, grip)
        ok &= check(model, out_stem)
    sys.exit(0 if ok else 1)


main()
