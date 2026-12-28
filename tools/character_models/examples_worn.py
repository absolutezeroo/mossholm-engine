"""What the pack `examples_worn` shows of the things it has worn: a straw hat, a part hung over the head, and work
gloves, a layer over the skin.

Outputs (under <repo>/content/examples_worn/):
  models/straw_hat.glb                  boxes, their origin on `head_slot`
  skins/gloves.png                      a layer of the shape `slim`, its code 0 the colour of the gloves
  assets/textures/items/*.png           their pictures, 16 x 16
  assets/textures/gui/slot_*.png        the same in one dark shade: what their slots show while empty
and, for review only (git-ignored), target/character_models/examples_worn.png: both worn, from three sides.

Ours, drawn from the rules below; nothing is copied. Prints the ramp of the gloves, for `wardrobes/player.ron`.
Usage: python tools/character_models/examples_worn.py
"""
import json, os

from PIL import Image

import blocky as B
import render as R
from gltf import glb_bytes

OUT = os.path.join(B.REPO, "content", "examples_worn")
STRAW, BAND, HIDE = "#d9b660", "#8a4a32", "#9c7442"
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


def hat():
    """([(name, bone, quads)], the sheet they are painted on), each face with a rectangle of its own."""
    sheet = Image.new("RGBA", SHEET, (0, 0, 0, 0))
    meshes, at, row = [], [0, 0], 0
    for b, of in HAT:
        g = dict(zip(("x0", "x1", "y0", "y1", "z0", "z1"), b))
        quads = []
        for face, (_, u, v, corner) in B.FACES.items():
            o = [g[s] for s in corner]
            sides = [g["x1"] - g["x0"], g["y1"] - g["y0"], g["z1"] - g["z0"]]
            width, height = (sides[[abs(c) for c in way].index(1)] for way in (u, v))
            w, h = max(round(width), 1), max(round(height), 1)
            if at[0] + w > SHEET[0]:
                at, row = [0, at[1] + row], 0
            row = max(row, h)
            assert at[1] + h <= SHEET[1], "the sheet is too small"
            for j in range(h):
                for i in range(w):
                    sheet.putpixel((at[0] + i, at[1] + j), (*straw(of, face, i, j), 255))
            points = [[o[k] + u[k] * width * a + v[k] * height * c - (HEAD_TOP if k == 1 else 0) for k in range(3)]
                      for a, c in ((0, 0), (0, 1), (1, 1), (1, 0))]
            uvs = [(at[0] + w * a, at[1] + h * c) for a, c in ((0, 0), (0, 1), (1, 1), (1, 0))]
            quads.append((points, uvs))
            at[0] += w
        meshes.append((of, "hat", quads))
    return meshes, sheet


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
    save("skins/gloves.png", B.png_bytes(layer))
    meshes, sheet = hat()
    save("models/straw_hat.glb", glb_bytes([("hat", None, (0, 0, 0))], meshes, [], sheet, [], set()))
    for name, drawn in PICTURES.items():
        save(f"assets/textures/items/{name}.png", B.png_bytes(picture(*drawn)))
    for slot, name in (("head", "straw_hat"), ("hands", "gloves")):
        save(f"assets/textures/gui/slot_{slot}.png", B.png_bytes(empty(PICTURES[name][2])))
    hide = [B.to_hex(c) for c in B.ramp(HIDE, 0.55, 1.25)]
    print(json.dumps(hide))

    # Both worn, over the default look: the hat's sheet beside the skin's.
    layers, colors = B.LOOKS["default"]
    skin = B.composite([Image.open(os.path.join(B.PACK, "skins", "slim", layers[c] + ".png")) for c in B.CATEGORIES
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


if __name__ == "__main__":
    main()
