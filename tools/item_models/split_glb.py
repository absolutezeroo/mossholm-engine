"""Splits the purchased PrimitiveTools pack into one held-item .glb per tool (ADR 0023).

Usage:
  python -I tools/item_models/split_glb.py                    # writes content/mossholm_survival/assets/models/items/*.glb
  python -I tools/item_models/split_glb.py --check            # checks the written files
  python -I tools/item_models/split_glb.py --preview <out.png> [filter]  # contact sheet

Source: `content/mossholm_survival/assets/models/items/primitive_tools/source/PrimitiveTools.glb` (licensed asset,
see the README.md next to it). It holds 76 nodes, `<Material>_<Type>`: 19 tool types in 4
materials (Vine, Rope, Obsidian, Birch), one mesh and one material each, the 4 textures
embedded. Each output `<material>_<type>.glb` (snake_case, the pack's `HeavyPicake` typo
becomes `heavy_pickaxe`) holds that node's mesh, its material and its texture, nothing else.
Derived tiers (DERIVED: Iron from Obsidian, Flint from Vine) reuse a base material's meshes and
UVs with the recoloured texture derive_textures.py writes next to the source: 19 more files each.

Convention (ADR 0023, skill `voxel-character-art`): upright, head or blade toward +Y,
striking edge toward -Z, origin at the centre of the grip, Y up. Runtime unit: 1 glb unit =
1 block, the unit of the player glb, so a held item needs no scale under
`item_r` / `item_l`.

Scale: the pack is authored on a 1/16 grid with 16 texels per pack unit (one texel per grid
step), and is kept at its native size: 1 pack unit = 1 block (SCALE = 1), so one pack step is
exactly 2 voxels and every vertex stays on our 1/32 grid. This follows the developer's tool
style guide (`.agents/skills/voxel-character-art/references/tool-style.md`: the pack's lengths,
one-hand tools 1.1 to 1.4 blocks, long weapons up to 2.3). Texel density: 16 texels per
block, half of our own models' 32; the textures are not resampled.

Material: opaque in the source, yet the arrowheads, fletching, spear and trident heads and
bone spikes are single quads cut out by the texture's alpha (transparent texels are black),
so the output uses alphaMode MASK (cutoff 0.5). The source's KHR_materials_specular (factor
0) and KHR_materials_ior extensions are dropped for metallic 0 and roughness 1, as in the
repository's other glbs. Sampler NEAREST and clamped (every UV is inside [0, 1]). The whole
256 x 256 texture of the tool's material is embedded as is.

The transform is baked into the vertices (positions and normals), and the single node has
no transform: the runtime file is then already in the convention whatever the loader does
with node transforms, the display transforms compose on an identity, and `--check` reads
the convention straight from the vertex data. Nothing is lost, since the source .glb and
the .blend stay in the repository and this script regenerates every output from them.

Deterministic: the same source gives the same bytes (no timestamp, sorted output, rotations
are exact signed axis permutations, positions are computed in float64 then stored as f32).
"""
import io
import json
import math
import os
import struct
import sys

from PIL import Image, ImageDraw

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(REPO, "content", "mossholm_survival", "assets", "models", "items")
SOURCE = os.path.join(OUT, "primitive_tools", "source", "PrimitiveTools.glb")

SCALE = 1.0  # blocks per pack unit: 1 pack grid step (1/16) = 2 voxels
PIXEL = 1 / 16  # one pack grid step, in pack units
VOXEL = 1 / 32  # one voxel, in blocks (the output unit)

MATERIALS = {"Vine": "vine", "Rope": "rope", "Obsidian": "obsidian", "Birch": "birch"}

# Derived materials: the pack's meshes and UVs of a base material with a recoloured texture,
# written by tools/item_models/derive_textures.py next to the source (<Variant>Tools.png).
# Variant -> (base material, output stem prefix). Iron takes the sleeker Obsidian geometry
# (thin blades, guarded sword), Flint the knapped Vine geometry.
DERIVED = {"Iron": ("Obsidian", "iron"), "Flint": ("Vine", "flint")}

# Pack type name -> (output type stem, rotation, grip rule), from the geometry analysis of
# the source (cross-section profile along Y per grid step, head and blade offsets, the wraps
# on the handles, textured renders). After its node rotation every tool already lies along
# Y with its head up.
#
# Rotation: Euler degrees (x, y, z), multiples of 90, applied X then Y then Z (right-handed,
# as in normalize.py), from the source node's frame to the convention. y = -90 turns -X
# toward -Z: the pack puts blades, heads, the skull's face and the bow's stave toward -X,
# and flat blades (swords, knives, spear and trident heads, the arrowhead) in its X-Y
# plane, so the same turn brings their edges toward -Z. The shovel's blade is already in
# the X-Y plane (as on the hand-made shovels) with its tip leaning toward +Z: y = 180.
#
# Grip rules (pack grid steps of 1/16, along Y in the rotated frame):
#   ("butt", d): the grip centre is d steps above the butt end: the middle of the wrapped
#                part of the handle where there is one (bands near the butt of the axe,
#                hammer, pickaxe, shovel, spear, trident), else of the bare handle below
#                the head, or of the hilt below the guard. The arrow has no grip: it is
#                held at its middle (balance point).
#   ("stave",):  the bow, held at the middle of its stave, not of the string: the section
#                at mid-height is split at its gap along Z, and the part toward -Z (the
#                stave) is the grip.
# X and Z of a ("butt", d) grip are the centre of the handle's section there.
TYPES = {
    "Arrow": ("arrow", (0, -90, 0), ("butt", 9.5)),
    "Axe": ("axe", (0, -90, 0), ("butt", 3)),
    "BoneClub": ("bone_club", (0, 0, 0), ("butt", 3)),
    "BoneKnife": ("bone_knife", (0, -90, 0), ("butt", 1.5)),
    "Bow": ("bow", (0, -90, 0), ("stave",)),
    "Club": ("club", (0, 0, 0), ("butt", 4)),
    "Hammer": ("hammer", (0, -90, 0), ("butt", 4)),
    "HeavyAxe": ("heavy_axe", (0, -90, 0), ("butt", 4.5)),
    "HeavyPicake": ("heavy_pickaxe", (0, -90, 0), ("butt", 2)),
    "ImprovedSpear": ("improved_spear", (0, -90, 0), ("butt", 6.5)),
    "Knife": ("knife", (0, -90, 0), ("butt", 1)),
    "Pickaxe": ("pickaxe", (0, -90, 0), ("butt", 3)),
    "SharpBoneClub": ("sharp_bone_club", (0, 0, 0), ("butt", 6)),
    "Shovel": ("shovel", (0, 180, 0), ("butt", 3)),
    "Sickle": ("sickle", (0, -90, 0), ("butt", 2.5)),
    "SkullClub": ("skull_club", (0, -90, 0), ("butt", 3)),
    "Spear": ("spear", (0, -90, 0), ("butt", 5)),
    "Sword": ("sword", (0, -90, 0), ("butt", 2.5)),
    "Trident": ("trident", (0, -90, 0), ("butt", 5)),
}

# Types without a striking edge or side (round or four-sided clubs, the bow, the pointed
# improved spear): the geometric edge check is skipped, their facing is checked by eye.
EDGE_CHECK_SKIP = {"Bow", "BoneClub", "Club", "ImprovedSpear", "SharpBoneClub"}

GRIP_TOLERANCE = VOXEL / 4  # blocks
NEAREST = 9728
CLAMP_TO_EDGE = 33071


# --- glb reading ---------------------------------------------------------------------------

def read_glb(path):
    data = open(path, "rb").read()
    if data[:4] != b"glTF" or struct.unpack_from("<I", data, 4)[0] != 2:
        raise SystemExit(f"{path}: not a binary glTF 2.0")
    json_len, json_type = struct.unpack_from("<II", data, 12)
    if json_type != 0x4E4F534A:
        raise SystemExit(f"{path}: first chunk is not JSON")
    gltf = json.loads(data[20:20 + json_len])
    bin_len, bin_type = struct.unpack_from("<II", data, 20 + json_len)
    if bin_type != 0x004E4942:
        raise SystemExit(f"{path}: second chunk is not BIN")
    start = 20 + json_len + 8
    return gltf, data[start:start + bin_len]


COMPONENTS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}
FORMATS = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}


def accessor(gltf, blob, index):
    a = gltf["accessors"][index]
    view = gltf["bufferViews"][a["bufferView"]]
    n = COMPONENTS[a["type"]]
    fmt = FORMATS[a["componentType"]]
    size = struct.calcsize(fmt) * n
    stride = view.get("byteStride", size)
    base = view.get("byteOffset", 0) + a.get("byteOffset", 0)
    out = [struct.unpack_from("<" + fmt * n, blob, base + i * stride) for i in range(a["count"])]
    return [v[0] for v in out] if n == 1 else out


def image_bytes(gltf, blob, index):
    view = gltf["bufferViews"][gltf["images"][index]["bufferView"]]
    start = view.get("byteOffset", 0)
    return blob[start:start + view["byteLength"]]


# --- exact rotations -----------------------------------------------------------------------

def matmul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(3)) for j in range(3)] for i in range(3)]


def apply(m, v):
    return tuple(m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2] for i in range(3))


def axis_rotation(axis, degrees):
    """Exact integer matrix of a multiple-of-90 rotation around X (0), Y (1) or Z (2)."""
    if degrees % 90:
        raise SystemExit(f"rotation {degrees} is not a multiple of 90")
    c, s = [(1, 0), (0, 1), (-1, 0), (0, -1)][(degrees // 90) % 4]
    if axis == 0:
        return [[1, 0, 0], [0, c, -s], [0, s, c]]
    if axis == 1:
        return [[c, 0, s], [0, 1, 0], [-s, 0, c]]
    return [[c, -s, 0], [s, c, 0], [0, 0, 1]]


def euler(r):
    """X, then Y, then Z (the matrix applied to column vectors is Z * Y * X)."""
    return matmul(axis_rotation(2, r[2]), matmul(axis_rotation(1, r[1]), axis_rotation(0, r[0])))


def quaternion_matrix(q):
    """The node rotation as an exact signed permutation (refuses anything else)."""
    x, y, z, w = q
    m = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    exact = [[round(v) for v in row] for row in m]
    if any(abs(m[i][j] - exact[i][j]) > 1e-6 for i in range(3) for j in range(3)):
        raise SystemExit(f"node rotation {q} is not a multiple of 90 degrees")
    return exact


# --- source -------------------------------------------------------------------------------

class Tool:
    """One source node, in its upright frame (node rotation and type rotation applied)."""

    def __init__(self, name, positions, normals, uvs, indices, material, image, image_name):
        self.name, self.material, self.image, self.image_name = name, material, image, image_name
        self.positions, self.normals, self.uvs, self.indices = positions, normals, uvs, indices


def split_name(name):
    material, _, kind = name.partition("_")
    if material not in MATERIALS or kind not in TYPES:
        raise SystemExit(f"source node {name!r}: unknown material or type")
    return MATERIALS[material] + "_" + TYPES[kind][0], kind


def load_source(path=SOURCE):
    """Every source node as (stem, kind, Tool), in the upright frame of its type, unscaled."""
    gltf, blob = read_glb(path)
    tools = []
    for node in gltf["nodes"]:
        stem, kind = split_name(node["name"])
        if "scale" in node or "matrix" in node or node.get("children"):
            raise SystemExit(f"{node['name']}: unexpected scale, matrix or children")
        prims = gltf["meshes"][node["mesh"]]["primitives"]
        if len(prims) != 1 or prims[0].get("mode", 4) != 4:
            raise SystemExit(f"{node['name']}: expected one triangle-list primitive")
        p = prims[0]
        rot = matmul(euler(TYPES[kind][1]), quaternion_matrix(node.get("rotation", (0, 0, 0, 1))))
        attrs = p["attributes"]
        material = gltf["materials"][p["material"]]
        tex = gltf["textures"][material["pbrMetallicRoughness"]["baseColorTexture"]["index"]]
        tools.append((stem, kind, Tool(
            name=node["name"],
            positions=[apply(rot, v) for v in accessor(gltf, blob, attrs["POSITION"])],
            normals=[apply(rot, v) for v in accessor(gltf, blob, attrs["NORMAL"])],
            uvs=accessor(gltf, blob, attrs["TEXCOORD_0"]),
            indices=accessor(gltf, blob, p["indices"]),
            material=material["name"],
            image=image_bytes(gltf, blob, tex["source"]),
            image_name=gltf["images"][tex["source"]]["name"],
        )))
    if len({stem for stem, _, _ in tools}) != len(tools) or len(tools) != len(MATERIALS) * len(TYPES):
        raise SystemExit(f"{path}: expected each of the {len(TYPES)} types once per material")
    for variant, (base, prefix) in DERIVED.items():
        png = os.path.join(os.path.dirname(path), variant + "Tools.png")
        if not os.path.exists(png):
            raise SystemExit(f"{png} missing: run tools/item_models/derive_textures.py")
        image = open(png, "rb").read()
        for stem, kind, t in list(tools):
            if t.name.startswith(base + "_"):
                tools.append((prefix + stem[len(MATERIALS[base]):], kind, Tool(
                    variant + t.name[len(base):], t.positions, t.normals, t.uvs, t.indices,
                    "PrimitiveTools" + variant, image, variant + "Tools")))
    return sorted(tools, key=lambda t: t[0])


# --- grip ---------------------------------------------------------------------------------

def triangles(tool):
    idx = tool.indices
    return [(tool.positions[idx[i]], tool.positions[idx[i + 1]], tool.positions[idx[i + 2]])
            for i in range(0, len(idx), 3)]


def clip(poly, axis, value, keep_above):
    """Sutherland-Hodgman clip of a polygon by the plane p[axis] = value."""
    out = []
    for i, a in enumerate(poly):
        b = poly[(i + 1) % len(poly)]
        ina = (a[axis] >= value) if keep_above else (a[axis] <= value)
        inb = (b[axis] >= value) if keep_above else (b[axis] <= value)
        if ina:
            out.append(a)
        if ina != inb:
            t = (value - a[axis]) / (b[axis] - a[axis])
            out.append(tuple(a[k] + t * (b[k] - a[k]) for k in range(3)))
    return out


def section(tris, y0, y1):
    """X/Z bounding box (x0, z0, x1, z1) of the geometry between heights y0 and y1."""
    box = None
    for tri in tris:
        if max(p[1] for p in tri) < y0 or min(p[1] for p in tri) > y1:
            continue
        poly = clip(clip(list(tri), 1, y0, True), 1, y1, False)
        for p in poly:
            box = (p[0], p[2], p[0], p[2]) if box is None else (
                min(box[0], p[0]), min(box[1], p[2]), max(box[2], p[0]), max(box[3], p[2]))
    return box


def bounds(points):
    return ([min(p[i] for p in points) for i in range(3)],
            [max(p[i] for p in points) for i in range(3)])


def grip_point(tool, rule):
    """The grip centre in the upright, unscaled frame (pack units)."""
    tris = triangles(tool)
    lo, hi = bounds(tool.positions)
    if rule[0] == "stave":
        y = (lo[1] + hi[1]) / 2
        points = [p for tri in tris
                  for p in clip(clip(list(tri), 1, y - PIXEL, True), 1, y + PIXEL, False)]
        points.sort(key=lambda p: p[2])
        stave = [points[0]]
        for p in points[1:]:
            if p[2] - stave[-1][2] > PIXEL:
                break
            stave.append(p)
        if len(stave) == len(points):
            raise SystemExit(f"{tool.name}: no gap between stave and string")
        return ((min(p[0] for p in stave) + max(p[0] for p in stave)) / 2, y,
                (min(p[2] for p in stave) + max(p[2] for p in stave)) / 2)
    if rule[0] != "butt":
        raise SystemExit(f"unknown grip rule {rule}")
    y = lo[1] + rule[1] * PIXEL
    # Centre of the handle: the thinnest section (smallest larger side, then smallest area)
    # in half-step slices within 1.5 steps of the grip height. Wraps are one step tall, so
    # the window always holds a bare slice of the handle.
    step = PIXEL / 2
    best = None
    h = max(y - 1.5 * PIXEL, lo[1])
    while h < min(y + 1.5 * PIXEL, hi[1]) - 1e-9:
        box = section(tris, h, h + step)
        if box:
            dx, dz = box[2] - box[0], box[3] - box[1]
            key = (round(max(dx, dz), 9), round(dx * dz, 9))
            if best is None or key < best[0]:
                best = (key, box)
        h += step
    if best is None:
        raise SystemExit(f"{tool.name}: nothing at the grip height")
    box = best[1]
    return ((box[0] + box[2]) / 2, y, (box[1] + box[3]) / 2)


# --- glb writing --------------------------------------------------------------------------

def pad(b, fill=b"\0"):
    return b + fill * (-len(b) % 4)


def to_f32(v):
    return struct.unpack("<f", struct.pack("<f", v))[0]


def build_glb(stem, tool, grip):
    pos = [tuple(to_f32((p[i] - grip[i]) * SCALE) for i in range(3)) for p in tool.positions]
    nrm = [tuple(to_f32(n[i]) for i in range(3)) for n in tool.normals]
    uvs = [tuple(to_f32(u) for u in uv) for uv in tool.uvs]
    index_fmt, index_type = ("H", 5123) if len(pos) < 65536 else ("I", 5125)
    chunks = [
        (b"".join(struct.pack("<3f", *p) for p in pos), 34962),
        (b"".join(struct.pack("<3f", *n) for n in nrm), 34962),
        (b"".join(struct.pack("<2f", *u) for u in uvs), 34962),
        (b"".join(struct.pack("<" + index_fmt, i) for i in tool.indices), 34963),
        (tool.image, None),
    ]
    blob, views = b"", []
    for data, target in chunks:
        view = {"buffer": 0, "byteOffset": len(blob), "byteLength": len(data)}
        if target:
            view["target"] = target
        views.append(view)
        blob = pad(blob + data)
    lo, hi = bounds(pos)
    gltf = {
        "asset": {"version": "2.0", "generator": "voxel-mmo tools/item_models/split_glb.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": stem, "mesh": 0}],
        "meshes": [{"name": stem, "primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "indices": 3, "material": 0}]}],
        "materials": [{
            "name": tool.material,
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0},
                                     "metallicFactor": 0, "roughnessFactor": 1},
            "alphaMode": "MASK", "alphaCutoff": 0.5,
            "doubleSided": True}],
        "textures": [{"sampler": 0, "source": 0}],
        "samplers": [{"magFilter": NEAREST, "minFilter": NEAREST,
                      "wrapS": CLAMP_TO_EDGE, "wrapT": CLAMP_TO_EDGE}],
        "images": [{"name": tool.image_name, "mimeType": "image/png", "bufferView": 4}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": len(pos), "type": "VEC3",
             "min": lo, "max": hi},
            {"bufferView": 1, "componentType": 5126, "count": len(nrm), "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": len(uvs), "type": "VEC2"},
            {"bufferView": 3, "componentType": index_type, "count": len(tool.indices),
             "type": "SCALAR"},
        ],
        "bufferViews": views,
        "buffers": [{"byteLength": len(blob)}],
    }
    text = pad(json.dumps(gltf, separators=(",", ":"), sort_keys=True).encode(), b" ")
    body = (struct.pack("<II", len(text), 0x4E4F534A) + text
            + struct.pack("<II", len(blob), 0x004E4942) + blob)
    return struct.pack("<III", 0x46546C67, 2, 12 + len(body)) + body


def write():
    os.makedirs(OUT, exist_ok=True)
    written = 0
    for stem, kind, tool in load_source():
        if any(not (0 <= c <= 1) for uv in tool.uvs for c in uv):
            raise SystemExit(f"{tool.name}: UVs outside [0, 1], the clamped sampler would show it")
        data = build_glb(stem, tool, grip_point(tool, TYPES[kind][2]))
        path = os.path.join(OUT, stem + ".glb")
        if not os.path.exists(path) or open(path, "rb").read() != data:
            with open(path, "wb") as f:
                f.write(data)
            written += 1
    print(f"{written} file(s) written to {os.path.relpath(OUT, REPO)}")


# --- check --------------------------------------------------------------------------------

def load_output(stem):
    gltf, blob = read_glb(os.path.join(OUT, stem + ".glb"))
    p = gltf["meshes"][0]["primitives"][0]
    positions = accessor(gltf, blob, p["attributes"]["POSITION"])
    tool = Tool(stem, positions, accessor(gltf, blob, p["attributes"]["NORMAL"]),
                accessor(gltf, blob, p["attributes"]["TEXCOORD_0"]),
                accessor(gltf, blob, p["indices"]), gltf["materials"][0]["name"],
                image_bytes(gltf, blob, 0), gltf["images"][0]["name"])
    return gltf, tool


def check():
    failed = 0
    for stem, kind, source in load_source():
        problems = []
        if not os.path.exists(os.path.join(OUT, stem + ".glb")):
            print(f"FAIL {stem}: missing, run the script without --check")
            failed += 1
            continue
        gltf, tool = load_output(stem)
        expected = build_glb(stem, source, grip_point(source, TYPES[kind][2]))
        if open(os.path.join(OUT, stem + ".glb"), "rb").read() != expected:
            problems.append("stale: differs from what the source gives, run the script")
        if len(gltf["nodes"]) != 1 or set(gltf["nodes"][0]) != {"name", "mesh"}:
            problems.append("expected one node without a transform")
        if len(gltf["meshes"]) != 1 or len(gltf["materials"]) != 1 or len(gltf["images"]) != 1:
            problems.append("expected one mesh, one material, one image")
        for s in gltf.get("samplers", []):
            if s.get("magFilter") != NEAREST or s.get("minFilter") != NEAREST:
                problems.append(f"sampler is not NEAREST: {s}")
        if tool.image != source.image:
            problems.append("embedded texture differs from the source's")
        if len(tool.indices) != len(source.indices):
            problems.append(f"{len(tool.indices) // 3} triangles, source has {len(source.indices) // 3}")
        lo, hi = bounds(tool.positions)
        size = [hi[i] - lo[i] for i in range(3)]
        if size[1] < max(size):
            problems.append("the long axis is not Y")
        # Grip: found again on the output by the same rule, it must be at the origin, and
        # the origin must be inside the geometry's section at its height.
        unscaled = Tool(stem, [tuple(c / SCALE for c in p) for p in tool.positions],
                        tool.normals, tool.uvs, tool.indices, tool.material, tool.image,
                        tool.image_name)
        grip = grip_point(unscaled, TYPES[kind][2])
        if max(abs(c) for c in grip) * SCALE > GRIP_TOLERANCE:
            problems.append("grip centre at (" + ", ".join(
                f"{c * SCALE / VOXEL:.2f}" for c in grip) + ") voxels, expected the origin")
        box = section(triangles(tool), -VOXEL / 2, VOXEL / 2)
        if box is None or not (box[0] <= 0 <= box[2] and box[1] <= 0 <= box[3]):
            problems.append("the origin is outside the handle")
        if hi[1] + VOXEL < -lo[1]:
            problems.append("head is not toward +Y")
        top = [p for p in tool.positions if p[1] > lo[1] + 2 * (hi[1] - lo[1]) / 3]
        if kind not in EDGE_CHECK_SKIP and top and -min(p[2] for p in top) + VOXEL < max(p[2] for p in top):
            problems.append("head reaches further toward +Z than -Z")
        size = [round((hi[i] - lo[i]) / VOXEL, 1) for i in range(3)]
        print(f"{'FAIL' if problems else 'ok  '} {stem:26} {len(tool.indices) // 3:4} tris  "
              f"size {size} voxels  y {lo[1] / VOXEL:.1f}..{hi[1] / VOXEL:.1f}"
              + "".join(f"\n     - {p}" for p in problems))
        failed += bool(problems)
    sys.exit(1 if failed else 0)


# --- preview ------------------------------------------------------------------------------

def project(p, yaw, pitch):
    """View space of a camera turned by yaw around Y then pitch around X: x right, y up,
    larger z nearer the camera."""
    cy, sy = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    cp, sp = math.cos(math.radians(pitch)), math.sin(math.radians(pitch))
    x, y, z = p
    x, z = x * cy + z * sy, -x * sy + z * cy
    y, z = y * cp - z * sp, y * sp + z * cp
    return x, y, z


def render(tool, yaw, pitch, scale, w, h):
    """Orthographic textured render with a depth buffer: every pixel samples the texture
    (nearest, texels under alpha 128 cut out, as the MASK material does), shaded by the
    face's view-space normal."""
    tex = Image.open(io.BytesIO(tool.image)).convert("RGBA")
    tw, th = tex.size
    texels = tex.load()
    view = [project(tuple(c / VOXEL for c in p), yaw, pitch) for p in tool.positions]
    cx = (min(v[0] for v in view) + max(v[0] for v in view)) / 2
    cy = (min(v[1] for v in view) + max(v[1] for v in view)) / 2
    scr = [(w / 2 + (v[0] - cx) * scale, h / 2 - (v[1] - cy) * scale, v[2]) for v in view]
    depth = [[-1e9] * w for _ in range(h)]
    img = Image.new("RGB", (w, h), (40, 44, 52))
    px = img.load()
    idx = tool.indices
    for i in range(0, len(idx), 3):
        ia, ib, ic = idx[i:i + 3]
        (ax, ay, az), (bx, by, bz), (qx, qy, qz) = scr[ia], scr[ib], scr[ic]
        det = (bx - ax) * (qy - ay) - (qx - ax) * (by - ay)
        if abs(det) < 1e-9:
            continue
        va, vb, vc = view[ia], view[ib], view[ic]
        n = ((vb[1] - va[1]) * (vc[2] - va[2]) - (vb[2] - va[2]) * (vc[1] - va[1]),
             (vb[2] - va[2]) * (vc[0] - va[0]) - (vb[0] - va[0]) * (vc[2] - va[2]),
             (vb[0] - va[0]) * (vc[1] - va[1]) - (vb[1] - va[1]) * (vc[0] - va[0]))
        length = math.sqrt(sum(k * k for k in n)) or 1
        shade = 0.5 + 0.35 * abs(n[2]) / length + 0.15 * abs(n[1]) / length
        (ua, wa), (ub, wb), (uc, wc) = tool.uvs[ia], tool.uvs[ib], tool.uvs[ic]
        for y in range(max(int(min(ay, by, qy)), 0), min(int(max(ay, by, qy)) + 1, h)):
            for x in range(max(int(min(ax, bx, qx)), 0), min(int(max(ax, bx, qx)) + 1, w)):
                sx, sy = x + 0.5, y + 0.5
                l1 = ((bx - sx) * (qy - sy) - (qx - sx) * (by - sy)) / det
                l2 = ((qx - sx) * (ay - sy) - (ax - sx) * (qy - sy)) / det
                l3 = 1 - l1 - l2
                if min(l1, l2, l3) < -1e-6:
                    continue
                z = l1 * az + l2 * bz + l3 * qz
                if z <= depth[y][x]:
                    continue
                u, v = l1 * ua + l2 * ub + l3 * uc, l1 * wa + l2 * wb + l3 * wc
                col = texels[min(max(int(u * tw), 0), tw - 1), min(max(int(v * th), 0), th - 1)]
                if col[3] < 128:
                    continue
                depth[y][x] = z
                px[x, y] = tuple(int(col[k] * shade) for k in range(3))
    o = project((0, 0, 0), yaw, pitch)
    ox, oy = w / 2 + (o[0] - cx) * scale, h / 2 - (o[1] - cy) * scale
    ImageDraw.Draw(img).ellipse((ox - 4, oy - 4, ox + 4, oy + 4), outline=(255, 60, 60), width=2)
    return img


def preview(out, needle=""):
    # Front (camera on -Z looking +Z: the edge faces the viewer), side (camera on -X: -Z is
    # on the left), 3/4. One cell per tool, all at the same scale (sizes compare).
    views = [(180, 0), (90, 0), (145, 20)]
    # One row per tool type, one column per material.
    families = list(MATERIALS) + list(DERIVED)
    order = sorted(load_source(), key=lambda t: (t[1], families.index(t[2].name.split("_")[0])))
    tools = [(stem, load_output(stem)[1]) for stem, _, _ in order if needle in stem]
    if not tools:
        raise SystemExit(f"no output matches {needle!r}")
    cell_w, cell_h, label, columns = 180, 300, 14, min(len(families), len(tools))
    extent = max(max(hi[i] - lo[i] for i in range(3))
                 for lo, hi in (bounds(t.positions) for _, t in tools)) / VOXEL
    scale = (cell_h - 16) / extent
    width = cell_w * len(views)
    rows = -(-len(tools) // columns)
    sheet = Image.new("RGB", (width * columns + 4 * (columns - 1), (cell_h + label) * rows), (20, 20, 20))
    draw = ImageDraw.Draw(sheet)
    for i, (stem, tool) in enumerate(tools):
        x0, y0 = (i % columns) * (width + 4), (i // columns) * (cell_h + label)
        for col, (yaw, pitch) in enumerate(views):
            sheet.paste(render(tool, yaw, pitch, scale, cell_w, cell_h), (x0 + col * cell_w, y0 + label))
        draw.text((x0 + 3, y0 + 1), f"{stem}: front (-Z) / side (-Z left) / 3-4", fill=(230, 230, 230))
    sheet.save(out)
    print(f"preview: {out} (red ring = grip origin)")


def main():
    args = sys.argv[1:]
    if args == ["--check"]:
        check()
    elif len(args) in (2, 3) and args[0] == "--preview":
        preview(*args[1:])
    elif not args:
        write()
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
