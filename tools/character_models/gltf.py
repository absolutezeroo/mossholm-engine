"""Writes a binary glTF 2.0 (.glb) of a box character: one node per bone, one mesh node per box
under its bone, the limbs that bend as skinned meshes, one NEAREST-sampled texture with alpha
cut-out, the animation clips.

Units: the glb is in blocks (1 unit = 1 block = 16 Blockbench units), as the game's other glbs.
Rotations of the clips are Euler degrees turned into the quaternion qz * qy * qx (see clips.py);
clips with few keys are resampled at 24 frames per second with a Catmull-Rom curve, the others are
linear. A looping clip's first and last keys are equal by construction.
"""
import io, json, math, struct

BB = 16.0  # Blockbench units per block
FPS = 24


def quat(x, y, z):
    """qz * qy * qx of Euler angles in degrees, as (x, y, z, w)."""
    def axis(a, i):
        h = math.radians(a) / 2
        q = [0.0, 0.0, 0.0, math.cos(h)]
        q[i] = math.sin(h)
        return q

    def mul(a, b):
        ax, ay, az, aw = a
        bx, by, bz, bw = b
        return [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
    return mul(axis(z, 2), mul(axis(y, 1), axis(x, 0)))


def catmull(keys, t):
    """Catmull-Rom through (time, (x, y, z)) keys, ends held, at time t."""
    if t <= keys[0][0]:
        return keys[0][1]
    for k in range(len(keys) - 1):
        t0, t1 = keys[k][0], keys[k + 1][0]
        if t0 <= t <= t1:
            p0 = keys[max(k - 1, 0)][1]
            p1, p2 = keys[k][1], keys[k + 1][1]
            p3 = keys[min(k + 2, len(keys) - 1)][1]
            s = 0 if t1 == t0 else (t - t0) / (t1 - t0)
            return tuple(0.5 * (2 * b + (-a + c) * s + (2 * a - 5 * b + 4 * c - d) * s * s
                                + (-a + 3 * b - 3 * c + d) * s ** 3) for a, b, c, d in zip(p0, p1, p2, p3))
    return keys[-1][1]


class Buffer:
    def __init__(self):
        self.data = bytearray()
        self.views, self.accessors = [], []

    def add(self, fmt, rows, ctype, gtype, target=None, minmax=False):
        while len(self.data) % 4:
            self.data.append(0)
        start = len(self.data)
        for row in rows:
            self.data += struct.pack("<" + fmt * (len(row) if isinstance(row, (tuple, list)) else 1),
                                     *(row if isinstance(row, (tuple, list)) else [row]))
        view = {"buffer": 0, "byteOffset": start, "byteLength": len(self.data) - start}
        if target:
            view["target"] = target
        self.views.append(view)
        acc = {"bufferView": len(self.views) - 1, "componentType": ctype, "count": len(rows), "type": gtype}
        if minmax:
            cols = list(zip(*[(r if isinstance(r, (tuple, list)) else [r]) for r in rows]))
            acc["min"], acc["max"] = [min(c) for c in cols], [max(c) for c in cols]
        self.accessors.append(acc)
        return len(self.accessors) - 1


def packed(doc, buf):
    """The file of a glTF document and its buffer."""
    while len(buf.data) % 4:
        buf.data.append(0)
    doc["buffers"][0]["byteLength"] = len(buf.data)
    js = json.dumps(doc, separators=(",", ":")).encode()
    js += b" " * (-len(js) % 4)
    out = bytearray(b"glTF") + struct.pack("<II", 2, 12 + 8 + len(js) + 8 + len(buf.data))
    out += struct.pack("<I", len(js)) + b"JSON" + js
    out += struct.pack("<I", len(buf.data)) + b"BIN\x00" + bytes(buf.data)
    return bytes(out)


def glb_bytes(bones, meshes, limbs, skin, clips, smooth, bright=(), sheet=None):
    """bones: [(name, parent, pivot in BB units)]; meshes: [(name, bone, [(4 corners relative to the
    bone's pivot in BB units, 4 uv in texels)])], counter-clockwise seen from outside; limbs: [(name, [bones that hold it], quads)] with the corners
    from the model's origin and, third in each quad, the bone that holds each corner, or {bone: how much} of four at most, and fourth, if there, the way it
    looks; a quad may have three corners; skin: PIL RGBA image; clips: [(name, length, loop, tracks)] with tracks {bone: {"rotation"|"position": [(t, xyz)]}}, or "quat" with (t, xyzw);
    smooth: names of the clips resampled with Catmull-Rom; bright: names of the meshes that are as bright in the dark;
    sheet: the size the uv are counted in, when the skin has more pixels than that."""
    buf = Buffer()
    pivot = {b: p for b, _, p in bones}
    w, h = sheet or skin.size
    nodes, node_of = [], {}
    for name, parent, piv in bones:
        rel = [(piv[k] - (pivot[parent][k] if parent else 0)) / BB for k in range(3)]
        node = {"name": name}
        if any(abs(c) > 1e-9 for c in rel):
            node["translation"] = rel
        node_of[name] = len(nodes)
        nodes.append(node)
    for name, parent, _ in bones:
        if parent:
            nodes[node_of[parent]].setdefault("children", []).append(node_of[name])
    gl_meshes, skins = [], []

    def primitive(quads, material=0):
        pos, nrm, uv, idx = [], [], [], []
        for corners, uvs, *more in quads:
            a, b, c = corners[0], corners[1], corners[2]
            u = [b[k] - a[k] for k in range(3)]
            v = [c[k] - a[k] for k in range(3)]
            n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
            ln = math.sqrt(sum(x * x for x in n)) or 1.0
            n = more[1] if len(more) > 1 else [x / ln for x in n]
            base = len(pos)
            for p, t in zip(corners, uvs):
                pos.append(tuple(x / BB for x in p))
                nrm.append(tuple(n))
                uv.append((t[0] / w, t[1] / h))
            idx += [base, base + 1, base + 2, base, base + 2, base + 3][:3 * (len(corners) - 2)]
        return {"attributes": {"POSITION": buf.add("f", pos, 5126, "VEC3", 34962, True),
                               "NORMAL": buf.add("f", nrm, 5126, "VEC3", 34962),
                               "TEXCOORD_0": buf.add("f", uv, 5126, "VEC2", 34962)},
                "indices": buf.add("H", idx, 5123, "SCALAR", 34963), "material": material}

    for name, bone, quads in meshes:
        gl_meshes.append({"name": name, "primitives": [primitive(quads, int(name in bright))]})
        nodes.append({"name": name, "mesh": len(gl_meshes) - 1})
        nodes[node_of[bone]].setdefault("children", []).append(len(nodes) - 1)
    held_by = {}  # the skin of each set of bones
    roots = [node_of[b] for b, p, _ in bones if p is None]
    for name, joints, quads in limbs:
        prim = primitive(quads)
        # The bone that holds a corner most comes first: what is measured of a clip goes by that one.
        holds = [sorted({held: 1.0}.items() if isinstance(held, str) else held.items(), key=lambda one: -one[1]) for _, _, by, *_ in quads for held in by]
        prim["attributes"]["JOINTS_0"] = buf.add("B", [tuple([joints.index(b) for b, _ in held] + [0] * (4 - len(held))) for held in holds], 5121, "VEC4", 34962)
        prim["attributes"]["WEIGHTS_0"] = buf.add("f", [tuple([float(w) for _, w in held] + [0.0] * (4 - len(held))) for held in holds], 5126, "VEC4", 34962)
        gl_meshes.append({"name": name, "primitives": [prim]})
        if tuple(joints) not in held_by:
            # From the model's origin to the bone, column by column.
            back = [(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, *(-c / BB for c in pivot[j]), 1) for j in joints]
            held_by[tuple(joints)] = len(skins)
            skins.append({"joints": [node_of[j] for j in joints],
                          "inverseBindMatrices": buf.add("f", back, 5126, "MAT4")})
        # Beside the skeleton: only its bones move it.
        nodes.append({"name": name, "mesh": len(gl_meshes) - 1, "skin": held_by[tuple(joints)]})
        roots.append(len(nodes) - 1)

    animations = []
    for cname, length, _loop, tracks in clips:
        samplers, channels = [], []
        for bone in sorted(tracks):
            for chan in sorted(tracks[bone]):
                keys = sorted(tracks[bone][chan])
                if cname in smooth and chan != "quat":
                    n = max(1, round(length * FPS))
                    keys = [(round(length * k / n, 5), catmull(keys, length * k / n)) for k in range(n + 1)]
                times = [t for t, _ in keys]
                if chan == "quat":
                    vals, gtype, path = [tuple(q) for _, q in keys], "VEC4", "rotation"
                elif chan == "rotation":
                    vals, prev = [], None
                    for _, e in keys:
                        q = quat(*e)
                        if prev and sum(a * b for a, b in zip(q, prev)) < 0:
                            q = [-c for c in q]  # same hemisphere as the previous key
                        vals.append(tuple(q))
                        prev = q
                    gtype, path = "VEC4", "rotation"
                else:
                    rest = nodes[node_of[bone]].get("translation", [0, 0, 0])
                    vals = [tuple(rest[k] + e[k] / BB for k in range(3)) for _, e in keys]
                    gtype, path = "VEC3", "translation"
                samplers.append({"input": buf.add("f", times, 5126, "SCALAR", None, True),
                                 "output": buf.add("f", vals, 5126, gtype), "interpolation": "LINEAR"})
                channels.append({"sampler": len(samplers) - 1, "target": {"node": node_of[bone], "path": path}})
        animations.append({"name": cname, "samplers": samplers, "channels": channels})

    png = io.BytesIO()
    skin.save(png, "PNG")
    while len(buf.data) % 4:
        buf.data.append(0)
    img_start = len(buf.data)
    buf.data += png.getvalue()
    buf.views.append({"buffer": 0, "byteOffset": img_start, "byteLength": len(png.getvalue())})
    doc = {
        "asset": {"version": "2.0", "generator": "mossholm tools/character_models"},
        "scene": 0, "scenes": [{"nodes": roots}],
        "nodes": nodes, "meshes": gl_meshes, "skins": skins,
        "materials": [{"name": "skin", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0},
                                                              "metallicFactor": 0.0, "roughnessFactor": 1.0},
                       "alphaMode": "MASK", "alphaCutoff": 0.5}],
        "textures": [{"sampler": 0, "source": 0}],
        "samplers": [{"magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071}],
        "images": [{"bufferView": len(buf.views) - 1, "mimeType": "image/png"}],
        "animations": animations,
        "accessors": buf.accessors, "bufferViews": buf.views,
        "buffers": [{"byteLength": 0}],
    }
    if bright:
        doc["materials"].append({**doc["materials"][0], "name": "bright", "extensions": {"KHR_materials_unlit": {}}})
        doc["extensionsUsed"] = ["KHR_materials_unlit"]
    return packed(doc, buf)


def clip_glb(nodes, name, tracks):
    """A `.glb` of the bones among `nodes` (a character's own) and one clip, its tracks as `glb_bytes`'s with
    quaternions: what a pack gives to animate a character that another pack draws."""
    bones = [n for n in nodes if "mesh" not in n and not n["name"].endswith("_mid")]
    place = {n["name"]: i for i, n in enumerate(bones)}
    kept = []
    for n in bones:
        below = [place[c] for c in (nodes[i]["name"] for i in n.get("children", [])) if c in place]
        kept.append({"name": n["name"], **({"translation": n["translation"]} if "translation" in n else {}),
                     **({"children": below} if below else {})})
    buf, samplers, channels = Buffer(), [], []
    for bone, chans in tracks.items():
        rest = kept[place[bone]].get("translation", [0, 0, 0])
        for chan, keys in chans.items():
            turns = chan == "quat"
            values = [tuple(v) if turns else tuple(rest[k] + v[k] / BB for k in range(3)) for _, v in keys]
            samplers.append({"input": buf.add("f", [t for t, _ in keys], 5126, "SCALAR", None, True),
                             "output": buf.add("f", values, 5126, "VEC4" if turns else "VEC3"),
                             "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1,
                             "target": {"node": place[bone], "path": "rotation" if turns else "translation"}})
    held = {c for n in kept for c in n.get("children", [])}
    return packed({"asset": {"version": "2.0", "generator": "mossholm tools/character_models"},
                   "scene": 0, "scenes": [{"nodes": [i for i in range(len(kept)) if i not in held]}],
                   "nodes": kept, "animations": [{"name": name, "samplers": samplers, "channels": channels}],
                   "accessors": buf.accessors, "bufferViews": buf.views, "buffers": [{"byteLength": 0}]}, buf)


def read_glb(data):
    """(json, binary chunk) of a .glb, for the self-checks."""
    assert data[:4] == b"glTF", "not a binary glTF"
    jl = struct.unpack_from("<I", data, 12)[0]
    js = json.loads(data[20:20 + jl])
    bl = struct.unpack_from("<I", data, 20 + jl)[0]
    return js, data[28 + jl:28 + jl + bl]
