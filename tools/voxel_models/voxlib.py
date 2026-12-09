"""Shared voxel-to-Blockbench machinery for the model builders (humanoid.py, iron_tools.py).

A model is a dict of voxels: (x, y, z) -> (colour, region). Each region becomes one Blockbench mesh,
greedy-meshed (faces merged regardless of colour, 1 texel per voxel face), packed in one atlas.
"""
import base64, io, os, uuid
from PIL import Image

NS = uuid.UUID("7d3c1f0e-5a4b-4c2d-9e8f-000000000000")
AXES = {0: (1, 2), 1: (2, 0), 2: (0, 1)}  # normal axis -> (u, v) with u x v = +normal


def uid(s):
    return str(uuid.uuid5(NS, s))


def hx(c):
    return tuple(int(c[i:i + 2], 16) for i in (1, 3, 5))


def write_if_changed(path, text):
    """Writes only when the content differs, so file dates tell check_glb.py whether a .glb
    export is older than its source."""
    if os.path.exists(path) and open(path, encoding="utf-8").read() == text:
        return
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)


def fmt(v):
    v = round(v, 2)
    return str(int(v)) if v == int(v) else str(v)


def greedy(V, color_of, offset=(0, 0, 0)):
    """Greedy quads per region: [(region, axis, sign, plane, u0, v0, w, h, colours)].
    color_of(colour, voxel, axis, sign, y0, y1) gives the texel colour of one exposed face, where
    y0/y1 are the region's lowest and highest voxel rows."""
    rects = []
    for region in sorted({r for _, r in V.values()}):
        vox = {p for p, (_, r) in V.items() if r == region}
        ys = [p[1] for p in vox]
        y0, y1 = min(ys), max(ys)
        for axis in range(3):
            ua, va = AXES[axis]
            for sign in (1, -1):
                planes = {}
                for p in vox:
                    n = list(p)
                    n[axis] += sign
                    if tuple(n) in vox:
                        continue
                    plane = p[axis] + (1 if sign > 0 else 0) + offset[axis]
                    planes.setdefault(plane, {})[(p[ua] + offset[ua], p[va] + offset[va])] = \
                        color_of(V[p][0], p, axis, sign, y0, y1)
                for plane, cells in planes.items():
                    todo = dict(cells)
                    for (u, v) in sorted(cells, key=lambda c: (c[1], c[0])):
                        if (u, v) not in todo:
                            continue
                        w = 1
                        while (u + w, v) in todo:
                            w += 1
                        h = 1
                        while all((u + i, v + h) in todo for i in range(w)):
                            h += 1
                        cols = [[todo.pop((u + i, v + j)) for i in range(w)] for j in range(h)]
                        rects.append((region, axis, sign, plane, u, v, w, h, cols))
    return rects


def atlas(rects):
    order = sorted(range(len(rects)), key=lambda i: -rects[i][7])
    size = 32
    while True:
        place, x, y, row, ok = {}, 0, 0, 0, True
        for i in order:
            w, h = rects[i][6] + 2, rects[i][7] + 2
            if x + w > size:
                x, y, row = 0, y + row, 0
            if y + h > size:
                ok = False
                break
            place[i] = (x + 1, y + 1)
            x += w
            row = max(row, h)
        if ok:
            break
        size *= 2
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    for i, (U, Vv) in place.items():
        w, h, cols = rects[i][6], rects[i][7], rects[i][8]
        for j in range(-1, h + 1):                                  # edge texels repeated into padding
            for k in range(-1, w + 1):
                img.putpixel((U + k, Vv + j), (*cols[min(max(j, 0), h - 1)][min(max(k, 0), w - 1)], 255))
    return img, place, size


def meshes(rects, place, pivot_of, name_of, voxel):
    """One Blockbench mesh per region; vertices relative to the region's pivot (in voxels)."""
    out = {}
    for i, (region, axis, sign, plane, u0, v0, w, h, _) in enumerate(rects):
        name, piv = name_of(region), pivot_of(region)
        mesh = out.setdefault(name, {"verts": {}, "faces": {}, "piv": piv, "region": region})
        ua, va = AXES[axis]
        corners = [(u0, v0), (u0 + w, v0), (u0 + w, v0 + h), (u0, v0 + h)]
        if sign < 0:
            corners.reverse()
        U, Vv = place[i]
        keys, uv = [], {}
        for (cu, cv) in corners:
            p = [0, 0, 0]
            p[axis], p[ua], p[va] = plane, cu, cv
            k = f"v{len(mesh['verts'])}"
            mesh["verts"][k] = [round((p[a] - piv[a]) * voxel, 4) for a in range(3)]
            uv[k] = [U + (cu - u0), Vv + (cv - v0)]
            keys.append(k)
        mesh["faces"][f"f{len(mesh['faces'])}"] = {"uv": uv, "vertices": keys, "texture": 0}
    return out


def bbmodel(name, meshes_by_name, img, size, groups, pivots, parent_of, voxel,
            animations=(), smooth_clips=(), open_groups=("root", "body")):
    """A Blockbench 5.0 free-format document. groups: [(name, parent, pivot)]; pivots: name -> pivot
    (voxels); parent_of(mesh name) -> group name or None; animations: [(name, length, loop, tracks)]."""
    buf = io.BytesIO()
    img.save(buf, "PNG")
    elements = []
    for mname, m in meshes_by_name.items():
        elements.append({
            "name": mname, "color": 0, "origin": [c * voxel for c in m["piv"]], "rotation": [0, 0, 0],
            "shading": "flat", "export": True, "visibility": True, "locked": False,
            "render_order": "default", "allow_mirror_modeling": False,
            "vertices": m["verts"], "faces": m["faces"], "type": "mesh", "uuid": uid(f"mesh:{name}:{mname}"),
        })

    def node(g):
        kids = [node(c) for c, p, _ in groups if p == g]
        kids += [e["uuid"] for e in elements if parent_of(e["name"]) == g]
        return {"name": g, "uuid": uid(f"group:{name}:{g}"), "origin": [c * voxel for c in pivots[g]],
                "rotation": [0, 0, 0], "export": True, "isOpen": g in open_groups, "children": kids}

    anims = []
    for aname, length, loop, tracks in animations:
        animators = {}
        for g, chans in sorted(tracks.items()):
            kfs = [{"channel": ch, "uuid": uid(f"kf:{aname}:{g}:{ch}:{t}"), "time": t,
                    "interpolation": "catmullrom" if aname in smooth_clips else "linear",
                    "color": -1, "data_points": [{"x": fmt(x), "y": fmt(y), "z": fmt(z)}]}
                   for ch, keyz in sorted(chans.items()) for t, (x, y, z) in keyz]
            animators[uid(f"group:{name}:{g}")] = {"name": g, "type": "bone", "keyframes": kfs}
        anims.append({"uuid": uid(f"anim:{aname}"), "name": aname, "loop": loop, "override": False,
                      "length": length, "snapping": 20, "selected": False, "animators": animators})
    roots = [g for g, p, _ in groups if p is None]
    return {
        "meta": {"format_version": "5.0", "model_format": "free", "box_uv": False},
        "name": name, "resolution": {"width": size, "height": size}, "elements": elements,
        "groups": [{"name": g, "uuid": uid(f"group:{name}:{g}"), "origin": [c * voxel for c in pivots[g]],
                    "rotation": [0, 0, 0], "export": True} for g, _, _ in groups],
        "outliner": [node(r) for r in roots] + [e["uuid"] for e in elements if parent_of(e["name"]) is None],
        "textures": [{"name": f"{name}.png", "uuid": uid(f"tex:{name}"), "internal": True, "width": size,
                      "height": size, "uv_width": size, "uv_height": size,
                      "source": "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()}],
        "animations": anims,
    }
