"""What the pack `examples_worn` shows of the things it has worn: a straw hat, a part hung over the head, work gloves, a
layer over the skin, and wings, a part that moves.

Outputs (under <repo>/content/examples_worn/):
  assets/models/straw_hat.glb                  boxes, their origin on `head_slot`
  assets/models/wings.glb                      the same on `back_slot`, with the clips `fold`, `spread` and `flap`
  assets/skins/gloves.png                      a layer of the shape `slim`, its code 0 the colour of the gloves
  assets/textures/items/*.png           their pictures, 16 x 16
  assets/textures/gui/slot_*.png        the same in one dark shade: what their slots show while empty
and, for review only (git-ignored), target/character_models/examples_worn.png: hat and gloves worn, from three sides, and
examples_wings.png: the wings in the first pose of each clip, from the back and from the side.

Ours, drawn from the rules below; nothing is copied. Prints the ramp of the gloves, for `player/wardrobes/player.ron`.
Usage: python tools/character_models/examples_worn.py
"""
import json, os

from PIL import Image

import blocky as B
import render as R
from gltf import glb_bytes, quat

OUT = os.path.join(B.REPO, "content", "examples_worn")
STRAW, BAND, HIDE, FEATHER = "#d9b660", "#8a4a32", "#9c7442", "#cfd4cf"
HEAD_TOP = B.PIVOT["head_slot"][1]


# ------------------------------------------------------------------ the gloves
def gloves(x):
    """The hands and a cuff, on the arm and on the box over it, so that they stand out of a sleeve."""
    if x.box.kind != "lower_arm":
        return None
    if x.face == "up" or (x.r >= 4 and x.face != "down"):
        return None
    t = x.base_t()
    if x.r == 3 and x.face != "down":
        return "hide", t + 0.14  # the hem
    if x.face == "north" and x.r in (0, 1):
        t -= 0.08  # the fingers, folded
    return "hide", t


# ------------------------------------------------------------------ the hat
# (x0, x1, y0, y1, z0, z1) in texels from the feet, as the body's boxes, and what it is of. The crown goes round the
# hair, whose box is half a texel over the head's.
HAT = [((-7, 7, 26.75, 27.75, -7, 7), "brim"),
       ((-4.75, 4.75, 27.5, 29, -4.75, 4.75), "band"),
       ((-4.75, 4.75, 29, 31.5, -4.75, 4.75), "crown")]
SHEET = (64, 64)


def straw(of, face, i, j):
    """The shade of a texel of the hat: straw laid in rows, darker below."""
    t = {"up": 0.62, "down": 0.3}.get(face, 0.5)
    ramp = B.ramp(BAND if of == "band" and face not in ("up", "down") else STRAW, 0.55, 1.2)
    if of == "brim" and face == "up":
        ring = max(abs(2 * i - 13), abs(2 * j - 13)) // 2  # rings of straw, from the middle
        t += 0.07 if ring % 2 else -0.05
    elif of == "crown":
        t += 0.05 if j % 2 else -0.04
    return ramp[B.shade_index(int(round(min(max(t, 0), 1) * 255)))]


def painted(boxes, size, shade, pivot):
    """([(name, bone, quads)], the sheet they are painted on), each face with a rectangle of its own. `boxes`: (box, what
    it is of, its bone); `pivot`: where each bone is."""
    sheet = Image.new("RGBA", size, (0, 0, 0, 0))
    meshes, at, row = [], [0, 0], 0
    for b, of, bone in boxes:
        g = dict(zip(("x0", "x1", "y0", "y1", "z0", "z1"), b))
        quads = []
        for face, (_, u, v, corner) in B.FACES.items():
            o = [g[s] for s in corner]
            sides = [g["x1"] - g["x0"], g["y1"] - g["y0"], g["z1"] - g["z0"]]
            width, height = (sides[[abs(c) for c in way].index(1)] for way in (u, v))
            w, h = max(round(width), 1), max(round(height), 1)
            if at[0] + w > size[0]:
                at, row = [0, at[1] + row], 0
            row = max(row, h)
            assert at[1] + h <= size[1], "the sheet is too small"
            for j in range(h):
                for i in range(w):
                    sheet.putpixel((at[0] + i, at[1] + j), (*shade(of, face, i, j), 255))
            points = [[o[k] + u[k] * width * a + v[k] * height * c - pivot[bone][k] for k in range(3)]
                      for a, c in ((0, 0), (0, 1), (1, 1), (1, 0))]
            uvs = [(at[0] + w * a, at[1] + h * c) for a, c in ((0, 0), (0, 1), (1, 1), (1, 0))]
            quads.append((points, uvs))
            at[0] += w
        meshes.append((of, bone, quads))
    return meshes, sheet


def hat():
    return painted([(b, of, "hat") for b, of in HAT], SHEET, straw, {"hat": (0, HEAD_TOP, 0)})


# ------------------------------------------------------------------ the wings
# From `back_slot`, spread: each wing is an arm and a tip, the tip turning at the end of the arm. Their front is
# towards -Z, as the body's.
WING_BONES = [("wings", None, (0, 0, 0))] + [
    bone for s, x in (("r", 1), ("l", -1)) for bone in ((f"wing_{s}", "wings", (1.5 * x, 0, 1)),
                                                        (f"tip_{s}", f"wing_{s}", (8.5 * x, 0, 1)))]
WING_SHEET = (64, 64)


def wing_boxes():
    boxes = []
    for s, x in (("r", 1), ("l", -1)):
        for of, bone, (near, far, low, high, z0, z1) in (
                ("spar", "wing", (1, 9, 4, 6, 0.4, 1.6)), ("feathers", "wing", (1.5, 9, -2, 4, 0.7, 1.3)),
                ("spar", "tip", (8.5, 14, 4, 5.5, 0.45, 1.55)), ("feathers", "tip", (9, 16, -1, 4, 0.75, 1.25))):
            sides = sorted((near * x, far * x))
            boxes.append(((*sides, low, high, z0, z1), of, f"{bone}_{s}"))
    return boxes


def feathered(of, face, i, j):
    t = {"up": 0.62, "down": 0.34}.get(face, 0.52)
    if of == "spar":
        return B.ramp(BAND, 0.55, 1.2)[B.shade_index(round(t * 255))]
    # Quills side by side, darker to their ends.
    t += (0.08 if i % 2 else -0.05) - (0.03 * j if face in ("north", "south") else 0)
    return B.ramp(FEATHER, 0.55, 1.2)[B.shade_index(round(min(max(t, 0), 1) * 255))]


def turned(at, wing, tip):
    """The keys at the time `at` of both wings, turned alike: (x, y, z) in degrees of the right one."""
    keys = {}
    for bone, (x, y, z) in (("wing", wing), ("tip", tip)):
        keys[f"{bone}_r"], keys[f"{bone}_l"] = (at, (x, y, z)), (at, (x, -y, -z))
    return keys


def clip(name, *poses):
    """A loop through `poses`, (time, wing, tip): the last is the first again."""
    tracks = {}
    for pose in poses:
        for bone, key in turned(*pose).items():
            tracks.setdefault(bone, {}).setdefault("rotation", []).append(key)
    return name, poses[-1][0], True, tracks


FOLDED = ((0, -22, -78), (0, 0, -8))
WING_CLIPS = [
    clip("fold", (0, *FOLDED), (1.5, (0, -25, -76), (0, 0, -9)), (3, *FOLDED)),
    clip("spread", (0, (0, -8, 8), (0, -4, -6)), (0.9, (0, -8, 11), (0, -4, -9)), (1.8, (0, -8, 8), (0, -4, -6))),
    clip("flap", (0, (0, -10, 30), (0, 0, 8)), (0.35, (0, -4, -22), (0, 0, -14)), (0.8, (0, -10, 30), (0, 0, 8))),
]


def wings():
    pivot = {name: at for name, _, at in WING_BONES}
    return painted(wing_boxes(), WING_SHEET, feathered, pivot)


# ------------------------------------------------------------------ the pictures
PICTURES = {
    "straw_hat": (STRAW, BAND, [
        "................",
        "................",
        "................",
        "................",
        ".....llllll.....",
        "....lmmmmmmd....",
        "....lmmmmmmd....",
        "....mmmmmmdd....",
        "....bbbbbbbb....",
        "....bbbbbbbb....",
        ".llllmmmmmmmmdd.",
        "llmmmmmmmmmmmmdd",
        ".ddmmmmmmmmmddd.",
        "...dddddddddd...",
        "................",
        "................"]),
    "gloves": (HIDE, BAND, [
        "................",
        "...lm.lm........",
        "..lmmlmmd.......",
        "..lmmmmmd.lm....",
        "..lmmmmmdlmmd...",
        "..lmmmmmmmmd....",
        "...mmmmmmmd.lm..",
        "...lmmmmmd.lmmd.",
        "...bbbbbblmmmmd.",
        "...lmmmddlmmmmmm",
        "...lmmmmdlmmmmmm",
        ".......dmmmmmmd.",
        "........mmmmmd..",
        "........bbbbbb..",
        "........lmmmdd..",
        "........lmmmmd.."]),
    "wings": (FEATHER, BAND, [
        "................",
        ".bb..........bb.",
        "bbbbb......bbbbb",
        "lmlmbbb..bbbmlml",
        "lmlmlmbbbbmlmlml",
        "lmlmlmlbblmlmlml",
        "lmlmlmlbblmlmlml",
        "ldldlmlbblmldldl",
        ".dldldl..ldldld.",
        "..d.dld..dld.d..",
        ".....d....d.....",
        "................",
        "................",
        "................",
        "................",
        "................"]),
    "sky_feather": ("#8fc4e0", "#e9eef0", [
        "................",
        "............ll..",
        "..........llml..",
        ".........lmmbd..",
        "........lmmbmd..",
        ".......lmmbmd...",
        "......lmmbmmd...",
        ".....lmmbmmd....",
        "....lmmbmmd.....",
        "....lmbmmd......",
        "...lmbmmd.......",
        "...lbmdd........",
        "...bdd..........",
        "..b.............",
        ".b..............",
        "................"]),
}


def picture(base, band, rows):
    ramp, other = B.ramp(base, 0.55, 1.25), B.ramp(band, 0.55, 1.25)
    shades = {"l": ramp[6], "m": ramp[4], "d": ramp[2], "b": other[4]}
    image = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for y, row in enumerate(rows):
        assert len(row) == 16, row
        for x, pixel in enumerate(row):
            if pixel != ".":
                image.putpixel((x, y), (*shades[pixel], 255))
    return image


def empty(rows):
    """The outline of a picture, filled: seen on any slot, and never taken for a thing that is there."""
    image = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for y, row in enumerate(rows):
        for x, pixel in enumerate(row):
            if pixel != ".":
                image.putpixel((x, y), (150, 155, 150, 90 if pixel == "b" else 60))
    return image


def save(path, data):
    path = os.path.join(OUT, path)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    B.write_if_changed(path, data)


def main():
    bxs = B.boxes()
    place, size = B.layout(bxs)
    B.CODES["hide"] = 0  # what `codes` of the layer names first
    layer = B.encode(gloves, bxs, place, size)
    save("assets/skins/gloves.png", B.png_bytes(layer))
    meshes, sheet = hat()
    save("assets/models/straw_hat.glb", glb_bytes([("hat", None, (0, 0, 0))], meshes, [], sheet, [], set()))
    feathers, feather_sheet = wings()
    save("assets/models/wings.glb", glb_bytes(WING_BONES, feathers, [], feather_sheet, WING_CLIPS,
                                       {name for name, *_ in WING_CLIPS}))
    for name, drawn in PICTURES.items():
        save(f"assets/textures/items/{name}.png", B.png_bytes(picture(*drawn)))
    for slot, name in (("head", "straw_hat"), ("hands", "gloves"), ("back", "wings")):
        save(f"assets/textures/gui/slot_{slot}.png", B.png_bytes(empty(PICTURES[name][2])))
    hide = [B.to_hex(c) for c in B.ramp(HIDE, 0.55, 1.25)]
    print(json.dumps(hide))

    # Both worn, over the default look: the hat's sheet beside the skin's.
    layers, colors = B.LOOKS["default"]
    skin = B.composite([Image.open(os.path.join(B.PACK, "assets", "skins", "slim", layers[c] + ".png")) for c in B.CATEGORIES
                        if c in layers], colors)
    for y in range(size[1]):
        for x in range(size[0]):
            r, _, _, a = layer.getpixel((x, y))
            if a:
                skin.putpixel((x, y), (*B.ramp(HIDE, 0.55, 1.25)[B.shade_index(r)], 255))
    both = Image.new("RGBA", (size[0], size[1] + SHEET[1]), (0, 0, 0, 0))
    both.paste(skin, (0, 0))
    both.paste(sheet, (0, size[1]))
    doc = B.model_doc("worn", bxs, place, both.size, both)
    for of, _, quads in meshes:
        verts, faces = {}, {}
        for points, uvs in quads:
            keys = [f"v{len(verts) + k}" for k in range(4)]
            verts.update(zip(keys, points))
            faces[f"f{len(faces)}"] = {"uv": {k: [u, v + size[1]] for k, (u, v) in zip(keys, uvs)}, "vertices": keys,
                                       "texture": 0}
        element = {**doc["elements"][0], "name": of, "origin": list(B.PIVOT["head_slot"]), "vertices": verts,
                   "faces": faces, "uuid": B.uid(f"hat:{of}")}
        doc["elements"].append(element)
        doc["outliner"].append(element["uuid"])
    os.makedirs(B.SCRATCH, exist_ok=True)
    path = os.path.join(B.SCRATCH, "examples_worn.bbmodel")
    with open(path, "w", encoding="utf-8") as file:
        json.dump(doc, file)
    model = R.load(path)
    R.row([R.render(model, 300, 460, yaw=yaw, target=(0, 15, 0), ss=2)
           for yaw in (0, 35, 160)]).save(os.path.join(B.SCRATCH, "examples_worn.png"))
    draw_wings()


def draw_wings():
    """The wings in the first pose of each clip, on the body, for review."""
    skin = B.composite([Image.open(os.path.join(B.PACK, "assets", "skins", "slim", layer + ".png"))
                        for layer in B.LOOKS["default"][0].values()], B.LOOKS["default"][1])
    bxs = B.boxes()
    place, size = B.layout(bxs)
    both = Image.new("RGBA", (max(size[0], WING_SHEET[0]), size[1] + WING_SHEET[1]), (0, 0, 0, 0))
    both.paste(skin, (0, 0))
    meshes, sheet = wings()
    both.paste(sheet, (0, size[1]))
    parent, pivot = {b: p for b, p, _ in WING_BONES}, {b: at for b, _, at in WING_BONES}

    def around(q, p):
        x, y, z, w = q
        t = [2 * (y * p[2] - z * p[1]), 2 * (z * p[0] - x * p[2]), 2 * (x * p[1] - y * p[0])]
        return [p[0] + w * t[0] + y * t[2] - z * t[1], p[1] + w * t[1] + z * t[0] - x * t[2],
                p[2] + w * t[2] + x * t[1] - y * t[0]]

    images = []
    for _, _, _, tracks in WING_CLIPS:
        doc = B.model_doc("wings", bxs, place, both.size, both)
        for k, (of, bone, quads) in enumerate(meshes):
            faces, verts = {}, {}
            for points, uvs in quads:
                keys = [f"v{len(verts) + n}" for n in range(4)]
                for key, p in zip(keys, points):
                    on = bone
                    while on:  # up to the root, each bone turning what hangs from it
                        if on in tracks:
                            p = around(quat(*tracks[on]["rotation"][0][1]), p)
                        up = parent[on]
                        p = [p[n] + pivot[on][n] - (pivot[up][n] if up else 0) for n in range(3)]
                        on = up
                    verts[key] = p
                faces[f"f{len(faces)}"] = {"uv": {key: [u, v + size[1]] for key, (u, v) in zip(keys, uvs)},
                                           "vertices": keys, "texture": 0}
            element = {**doc["elements"][0], "name": of, "origin": list(B.PIVOT["back_slot"]), "vertices": verts,
                       "faces": faces, "uuid": B.uid(f"wings:{k}")}
            doc["elements"].append(element)
        path = os.path.join(B.SCRATCH, "examples_wings.bbmodel")
        with open(path, "w", encoding="utf-8") as file:
            json.dump(doc, file)
        model = R.load(path, center=False)
        images += [R.render(model, 360, 460, yaw=yaw, target=(0, 15, 0), ss=2) for yaw in (180, 130)]
    R.row(images).save(os.path.join(B.SCRATCH, "examples_wings.png"))


if __name__ == "__main__":
    main()
