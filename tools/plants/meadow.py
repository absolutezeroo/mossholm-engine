"""Plants standing on grass, drawn from the models of `flora.py` as the game shows them: seen from both sides, never shaded, tinted as `to_pack.TINT` says. A simulation, for review.

Usage: python tools/plants/meadow.py OUT.png NAME...      each alone, from two sides, and its images
       python tools/plants/meadow.py --field OUT.png NAME...   a field where they are strewn
"""
import math, os, random, sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "..", "character_models")]
import render as R  # noqa: E402
import flora  # noqa: E402

GROUND = os.path.join(HERE, "..", "..", "content", "mossholm_survival", "assets", "textures", "blocks", "grass_block_top.png")
GREEN = {"grass": (0x8C, 0xB9, 0x50), "foliage": (0x7A, 0xAE, 0x4C)}
SKY = (150, 190, 225)


def tinted(image, tint):
    at = np.asarray(image.convert("RGBA")).astype(float)
    at[..., :3] *= np.array(tint) / 255
    return Image.fromarray(at.clip(0, 255).astype(np.uint8))


class Stage:
    """Triangles with their place on one sheet, as `render.render` takes them."""

    def __init__(self):
        self.P, self.UV, self.flat, self.sheets, self.high = [], [], [], {}, 0

    def sheet(self, key, image):
        if key not in self.sheets:
            self.sheets[key] = (self.high, image)
            self.high += image.height
        return self.sheets[key][0]

    def quad(self, corners, uv, flat):
        """Corners from the low left, round; both sides if `flat`, for a plant has no back."""
        u0, v0, u1, v1 = uv
        at = [(u0, v1), (u1, v1), (u1, v0), (u0, v0)]
        for ways in ((0, 1, 2), (0, 2, 3)) + (((0, 2, 1), (0, 3, 2)) if flat else ()):
            self.P.append([[c * 16 for c in corners[k]] for k in ways])
            self.UV.append([at[k] for k in ways])
            self.flat.append(flat)

    def ground(self, near, far):
        y = self.sheet("ground", tinted(Image.open(GROUND).crop((0, 0, 32, 32)), GREEN["grass"]))
        for x in range(near[0], far[0]):
            for z in range(near[1], far[1]):
                self.quad([(x, 0, z + 1), (x + 1, 0, z + 1), (x + 1, 0, z), (x, 0, z)], (0, y, 32, y + 32), False)

    def plant(self, model, at, turn=0.0):
        c, s = math.cos(turn), math.sin(turn)
        place = lambda p: (p[0] * c + p[2] * s + at[0], p[1], p[2] * c - p[0] * s + at[1])
        rows = {tint: self.sheet((id(model), tint), tinted(model.a.im, GREEN[tint]) if tint else model.a.im) for tint in {q["tint"] for q in model.cut} | {b["tint"] for b in getattr(model, "boxes", [])}}
        for q in model.cut:
            u0, v0, u1, v1 = q["uv"]
            self.quad([place(p) for p in q["p"]], (u0, v0 + rows[q["tint"]], u1, v1 + rows[q["tint"]]), True)
        for b in getattr(model, "boxes", []):
            (x0, y0, z0), (x1, y1, z1), y = b["from"], b["to"], rows[b["tint"]]
            shift = lambda uv: (uv[0], uv[1] + y, uv[2], uv[3] + y)
            for ring in (((x0, z1), (x1, z1)), ((x1, z1), (x1, z0)), ((x1, z0), (x0, z0)), ((x0, z0), (x0, z1))):
                (ax, az), (bx, bz) = ring
                self.quad([place(p) for p in ((ax, y0, az), (bx, y0, bz), (bx, y1, bz), (ax, y1, az))], shift(b["side"]), False)
            self.quad([place(p) for p in ((x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0))], shift(b["top"]), False)

    def seen(self, size, **view):
        whole = Image.new("RGBA", (max(image.width for _, image in self.sheets.values()), self.high))
        for y, image in self.sheets.values():
            whole.paste(image, (0, y))
        model = {"P": np.array(self.P, float), "UV": np.array(self.UV, float), "tex": np.asarray(whole), "flat": self.flat}
        return R.render(model, *size, bg=SKY, ss=2, **view)


def grown(name):
    model = flora.SPECIES[name]()
    model.cut = model.trimmed()
    return model


def alone(name):
    model = grown(name)
    seen = []
    for yaw, pitch in ((20, 14), (75, 30)):
        stage = Stage()
        stage.ground((-1, -1), (1, 1))
        stage.plant(model, (0, 0))
        seen.append(stage.seen((300, 300), yaw=yaw, pitch=pitch, dist=75, target=(0, 7.5, 0)))
    sheet = Image.new("RGB", (model.a.w, model.a.h), (70, 74, 82))
    for tint in (None, "foliage", "grass"):
        for q in model.cut:
            if q["tint"] == tint:
                part = (tinted(model.a.im, GREEN[tint]) if tint else model.a.im).crop(q["uv"])
                sheet.paste(part, tuple(q["uv"][:2]), part)
    k = min(600 // sheet.width, 300 // sheet.height)
    seen.append(sheet.resize((sheet.width * k, sheet.height * k), Image.NEAREST))
    return R.row([R.label(seen[0], name), *seen[1:]])


def field(names, size=(1100, 620), seed=5, thick=0.62):
    stage, dice, models = Stage(), random.Random(seed), {name: grown(name) for name in names}
    stage.ground((-7, -5), (7, 8))
    for z in range(-4, 7):
        for x in range(-6, 6):
            if dice.random() < thick:
                name = names[min(int(dice.random() ** 1.6 * len(names)), len(names) - 1)]
                stage.plant(models[name], (x + 0.5 + dice.uniform(-0.19, 0.19), z + 0.5 + dice.uniform(-0.19, 0.19)), dice.choice((0, 1, 2, 3)) * math.pi / 2)
    return stage.seen(size, yaw=0, pitch=17, dist=118, fov=40, target=(0, 4, 20))


def main():
    strewn = sys.argv[1] == "--field"
    out, names = sys.argv[1 + strewn], sys.argv[2 + strewn:]
    (field(names) if strewn else R.column([alone(name) for name in names])).save(out)
    print(out)


if __name__ == "__main__":
    main()
