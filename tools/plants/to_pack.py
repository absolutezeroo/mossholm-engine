"""Writes the plant models of `flora.py` as blocks of the game pack: their images packed on shared sheets, the
appearance of each (`model: elements(..)`, ADR 0076) and its block file. Where they grow is in `worldgen.ron`, by hand.

Usage: python tools/plants/to_pack.py            (writes `content/mossholm_survival/`)
       python tools/plants/to_pack.py --check    (says what differs, writes nothing)

A plant more: a line of `PLANTS` below, then run it again, then a scatter of `worldgen.ron`. What is higher than a block
and a half does not fit one block (`MODEL_RANGE`): it waits for plants of two.

Sheets rather than an image a plant: the game may have 256 block images in all, and a plant fills a third of one.
"""
import math, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from PIL import Image

import flora

PACK = os.path.join(flora.REPO, "content", "mossholm_survival")
SIZE = 32          # texels a side of a block image
GUTTER = 1         # empty texels between two images: at a distance the smaller images would mix them
ASIDE = 3          # sixteenths of a block a plant may stand from the middle of its cell
UNTIL = 6          # chunks away a plant is still drawn
TINT = {"grass": "#8cb950", "foliage": "#7aae4c"}   # as the ground of `grass_block`, until the biomes tint
SOIL, SAND, SNOW = "#mossholm_survival:soil", "#mossholm_survival:sand", "mossholm_survival:snow_block"

# name: (what it stands on, the colour of a map, what else it is)
#   thin: another block placed there takes its place, and it gives seeds now and then
PLANTS = {
    # Everywhere green.
    "short_grass": ([SOIL], (120, 170, 70), "thin"),
    "tall_grass": ([SOIL], (112, 162, 66), "thin"),
    "fern": ([SOIL], (96, 146, 62), "thin"),
    # Meadows.
    "daisy": ([SOIL], (236, 236, 220), ""),
    "poppy": ([SOIL], (200, 50, 40), ""),
    "cornflower": ([SOIL], (70, 100, 210), ""),
    "dandelion": ([SOIL], (240, 200, 50), ""),
    "buttercup": ([SOIL], (245, 215, 60), ""),
    "yarrow": ([SOIL], (230, 226, 214), ""),
    "red_clover": ([SOIL], (190, 80, 130), ""),
    "white_clover": ([SOIL], (226, 226, 216), ""),
    "plantain": ([SOIL], (110, 140, 70), ""),
    "thistle": ([SOIL], (150, 80, 170), ""),
    # Under the trees.
    "bluebell": ([SOIL], (90, 90, 200), ""),
    "wood_anemone": ([SOIL], (236, 234, 240), ""),
    "violet": ([SOIL], (110, 70, 170), ""),
    "wild_strawberry": ([SOIL], (200, 60, 60), ""),
    "wood_sorrel": ([SOIL], (150, 180, 100), ""),
    "foxglove": ([SOIL], (190, 80, 150), ""),
    "lily_of_the_valley": ([SOIL], (230, 236, 224), ""),
    "bellflower": ([SOIL], (120, 110, 210), ""),
    # Cold woods.
    "fireweed": ([SOIL], (200, 70, 150), ""),
    "heather": ([SOIL], (160, 90, 150), ""),
    # High meadows.
    "tulip": ([SOIL], (220, 70, 60), ""),
    "gentian": ([SOIL], (50, 70, 190), ""),
    "edelweiss": ([SOIL], (228, 228, 214), ""),
    # Snow.
    "arctic_poppy": ([SOIL, SNOW], (240, 220, 120), ""),
    "mountain_avens": ([SOIL, SNOW], (240, 238, 220), ""),
    "purple_saxifrage": ([SOIL, SNOW], (170, 70, 160), ""),
    # Dry land.
    "lavender": ([SOIL], (140, 110, 190), ""),
    "aloe_vera": ([SOIL, SAND], (110, 150, 100), ""),
    "agave": ([SOIL, SAND], (120, 150, 130), ""),
    "desert_marigold": ([SOIL, SAND], (240, 200, 60), ""),
    "tumbleweed": ([SOIL, SAND], (170, 140, 90), ""),
    "yucca": ([SOIL, SAND], (120, 150, 90), ""),
    "prickly_pear": ([SOIL, SAND], (100, 150, 80), ""),
    "barrel_cactus": ([SOIL, SAND], (90, 140, 70), ""),
    # Jungle.
    "monstera": ([SOIL], (60, 130, 50), ""),
    "elephant_ear": ([SOIL], (70, 140, 60), ""),
    "bird_of_paradise": ([SOIL], (230, 130, 40), ""),
    "heliconia": ([SOIL], (220, 60, 40), ""),
    "bromeliad": ([SOIL], (210, 60, 80), ""),
    "orchid": ([SOIL], (210, 110, 190), ""),
    # Shores.
    "marram_grass": ([SOIL, SAND], (170, 180, 110), "thin"),
    "sea_thrift": ([SOIL, SAND], (220, 130, 170), ""),
    "sea_holly": ([SOIL, SAND], (110, 140, 180), ""),
}


# Those that bloom: what gathers goes from one to the next (the tag `flowers`).
FLOWERS = {
    "daisy", "poppy", "cornflower", "dandelion", "buttercup", "yarrow", "red_clover", "white_clover", "thistle", "bluebell",
    "wood_anemone", "violet", "wild_strawberry", "wood_sorrel", "foxglove", "lily_of_the_valley", "bellflower", "fireweed",
    "heather", "tulip", "gentian", "edelweiss", "arctic_poppy", "mountain_avens", "purple_saxifrage", "lavender",
    "desert_marigold", "bird_of_paradise", "heliconia", "bromeliad", "orchid", "sea_thrift", "sea_holly",
}
assert FLOWERS <= PLANTS.keys(), FLOWERS - PLANTS.keys()


def number(value):
    """As a file writes it: three decimals at most, none that says nothing."""
    text = f"{value:.3f}".rstrip("0").rstrip(".")
    return "0" if text in ("-0", "") else text


def triple(values):
    return "(" + ", ".join(number(value) for value in values) + ")"


def halves(quad):
    """The quad cut in parts whose image is at most `SIZE` texels high, one that spans two images."""
    u0, v0, u1, v1 = quad["uv"]
    if v1 - v0 <= SIZE:
        return [quad]
    parts, bottom = [], v1
    p0, p1, p2, p3 = quad["p"]
    while bottom > v0:
        top = max(v0, bottom - SIZE)
        at = [(v1 - edge) / (v1 - v0) for edge in (bottom, top)]
        side = lambda low, high, t: [low[k] + (high[k] - low[k]) * t for k in range(3)]
        parts.append({
            "p": [side(p0, p3, at[0]), side(p1, p2, at[0]), side(p1, p2, at[1]), side(p0, p3, at[1])],
            "uv": [u0, top, u1, bottom], "tint": quad["tint"],
        })
        bottom = top
    return parts


class Sheets:
    """Images laid on as few sheets as a simple search finds: the free rectangles of each, the tightest first."""

    def __init__(self):
        self.free, self.placed = [], {}

    def add(self, image):
        w, h = image.width + GUTTER, image.height + GUTTER
        best = None
        for sheet, free in enumerate(self.free):
            for x, y, fw, fh in free:
                if w <= fw and h <= fh:
                    score = (sheet, min(fw - w, fh - h), max(fw - w, fh - h), y, x)
                    if best is None or score < best[0]:
                        best = (score, sheet, x, y)
        if best is None:
            # One texel over the edge: the gutter of what lies along it.
            self.free.append([(0, 0, SIZE + GUTTER, SIZE + GUTTER)])
            best = (None, len(self.free) - 1, 0, 0)
        _, sheet, x, y = best
        self.take(sheet, x, y, w, h)
        return sheet, x, y

    def take(self, sheet, x, y, w, h):
        found = []
        for fx, fy, fw, fh in self.free[sheet]:
            if x >= fx + fw or x + w <= fx or y >= fy + fh or y + h <= fy:
                found.append((fx, fy, fw, fh))
                continue
            found += [(fx, fy, x - fx, fh), (x + w, fy, fx + fw - x - w, fh),
                      (fx, fy, fw, y - fy), (fx, y + h, fw, fy + fh - y - h)]
        found = [one for one in set(found) if one[2] > 0 and one[3] > 0]
        within = lambda a, b: a != b and a[0] >= b[0] and a[1] >= b[1] and a[0] + a[2] <= b[0] + b[2] and a[1] + a[3] <= b[1] + b[3]
        self.free[sheet] = sorted(one for one in found if not any(within(one, other) for other in found))


def turned(quad):
    """The sheet the quad is: its middle, its width and height, and the turns that take it there from upright, facing
    the back (about z, then x, then y: `ModelElement::turn`)."""
    p = [[corner[0] * 16 + 8, corner[1] * 16, corner[2] * 16 + 8] for corner in quad["p"]]
    right = [p[1][k] - p[0][k] for k in range(3)]
    up = [p[3][k] - p[0][k] for k in range(3)]
    width, height = math.hypot(*right), math.hypot(*up)
    right, up = [v / width for v in right], [v / height for v in up]
    # Of the few models whose sheets lean a little, the nearest one with square corners.
    lean = sum(a * b for a, b in zip(right, up))
    up = [b - lean * a for a, b in zip(right, up)]
    length = math.hypot(*up)
    up = [v / length for v in up]
    out = [right[1] * up[2] - right[2] * up[1], right[2] * up[0] - right[0] * up[2], right[0] * up[1] - right[1] * up[0]]
    x = math.asin(max(-1.0, min(1.0, -out[1])))
    if math.cos(x) > 1e-6:
        y, z = math.atan2(out[0], out[2]), math.atan2(right[1], up[1])
    else:
        # Lying flat: one turn about the vertical is enough.
        y, z = math.atan2(-right[2], right[0]), 0.0
    middle = [sum(corner[k] for corner in p) / 4 for k in range(3)]
    return middle, width, height, [math.degrees(a) for a in (x, y, z)]


def rebuilt(middle, width, height, turn):
    """The corners of that sheet as the game turns it, to be compared with the model's."""
    (sx, cx), (sy, cy), (sz, cz) = [(math.sin(math.radians(a)), math.cos(math.radians(a))) for a in turn]
    corners = []
    for right, up in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        x, y, z = right * width / 2, up * height / 2, 0.0
        x, y = x * cz - y * sz, x * sz + y * cz
        y, z = y * cx - z * sx, y * sx + z * cx
        x, z = x * cy + z * sy, z * cy - x * sy
        corners.append([middle[0] + x, middle[1] + y, middle[2] + z])
    return corners


def build():
    """Every file by its path in the pack: text, or an image."""
    models, images = {}, {}
    for name in PLANTS:
        model = flora.SPECIES[name]()
        quads = [part for quad in model.trimmed() for part in halves(quad)]
        boxes = getattr(model, "boxes", [])
        # The widest is a hair too wide for a block: made smaller, whole.
        widest = max(abs(corner[k]) for quad in quads for corner in quad["p"] for k in (0, 2))
        if widest > 0.99:
            for quad in quads:
                quad["p"] = [[at * 0.99 / widest for at in corner] for corner in quad["p"]]
        models[name] = (model.a.im, quads, boxes)
        for rect in {tuple(quad["uv"]) for quad in quads} | {tuple(box[side]) for box in boxes for side in ("side", "top")}:
            images[(name, rect)] = model.a.im.crop(rect)
    # Two alike are one.
    sheets, places, seen = Sheets(), {}, {}
    order = sorted(images, key=lambda key: (-max(images[key].size), -min(images[key].size), key))
    for key in order:
        image = images[key]
        same = (image.size, image.tobytes())
        if same not in seen:
            seen[same] = sheets.add(image)
        places[key] = seen[same]
    canvases = [Image.new("RGBA", (SIZE, SIZE)) for _ in sheets.free]
    for key, (sheet, x, y) in places.items():
        canvases[sheet].paste(images[key], (x, y))
    files = {f"assets/textures/blocks/{sheet_name(n)}.png": canvas for n, canvas in enumerate(canvases)}
    for name, (_, quads, boxes) in models.items():
        looks, block = written(name, quads, boxes, places)
        files[f"assets/blocks/{name}.ron"] = looks
        files[f"blocks/{name}.ron"] = block
    return files


def sheet_name(number):
    return f"plants_{number + 1:02}"


def written(name, quads, boxes, places):
    stands_on, color, kind = PLANTS[name]
    uses = {}
    for quad in quads:
        sheet, _, _ = places[(name, tuple(quad["uv"]))]
        uses[sheet] = uses.get(sheet, 0) + 1
    own = min(uses, key=lambda sheet: (-uses[sheet], sheet))
    tints = sorted({quad["tint"] for quad in quads if quad["tint"]} | {box["tint"] for box in boxes if box["tint"]})
    # One colour a block: where a model asks for both, its leaves' is as good for its grass.
    tint = TINT[tints[0]] if tints else None

    def face(rect, tinted):
        sheet, x, y = places[(name, tuple(rect))]
        u0, v0, u1, v1 = rect
        uv = ", ".join(number(at / 2) for at in (x, y, x + u1 - u0, y + v1 - v0))
        said = [] if sheet == own else [f'texture: "{sheet_name(sheet)}"']
        said.append(f"uv: ({uv})")
        if tint:
            said.append(f"tinted: {'true' if tinted else 'false'}")
        return "(" + ", ".join(said) + ")"

    elements, corners = [], []
    for quad in quads:
        middle, width, height, turn = turned(quad)
        for made, asked in zip(rebuilt(middle, width, height, turn), quad["p"]):
            asked = [asked[0] * 16 + 8, asked[1] * 16, asked[2] * 16 + 8]
            assert math.dist(made, asked) < 0.75, f"{name}: a corner at {made}, the model has it at {asked}"
            assert all(-8.0 <= at <= 24.0 for at in made), f"{name}: a corner at {made} is out of a block's reach"
            corners.append(made)
        low = [middle[0] - width / 2, middle[1] - height / 2, middle[2]]
        high = [middle[0] + width / 2, middle[1] + height / 2, middle[2]]
        elements.append(
            f"        (from: {triple(low)}, to: {triple(high)}, turn: {triple(turn)}, about: {triple(middle)}, "
            f"both_sides: true, shaded: false, faces: {{ back: {face(quad['uv'], quad['tint'])} }}),\n")
    for box in boxes:
        low, high = [[at[0] * 16 + 8, at[1] * 16, at[2] * 16 + 8] for at in (box["from"], box["to"])]
        corners += [low, high]
        side = face(box["side"], box["tint"])
        faces = ", ".join([f"{way}: {side}" for way in ("front", "back", "left", "right")] + [f"up: {face(box['top'], box['tint'])}"])
        elements.append(f"        (from: {triple(low)}, to: {triple(high)}, faces: {{ {faces} }}),\n")
    assert len(elements) <= 32, f"{name}: {len(elements)} elements"

    looks = (
        f"// Appearance of `mossholm_survival:{name}`, written by `tools/plants/to_pack.py` from the model of\n"
        "// `tools/plants/flora.py`: change them, not this file. Its images are on sheets that plants share.\n"
        "(\n"
        f'    textures: all("{sheet_name(own)}"),\n'
        + (f'    tint: (faces: [up, down, north, south, east, west], color: "{tint}"),\n' if tint else "")
        + f"    until: {UNTIL},\n"
        "    body: false,\n"
        "    // Not in rows: each a little aside, and turned.\n"
        f"    offset: (sideways: {ASIDE}, rotate: true),\n"
        "    model: elements([\n" + "".join(elements) + "    ]),\n"
        '    sounds: (set: "plant"),\n'
        ")\n")

    # What is aimed at: around it wherever `offset` puts it, within its cell.
    reach = max(max(abs(corner[0] - 8), abs(corner[2] - 8)) for corner in corners)
    side = min(7, math.ceil(reach * 0.8) + ASIDE - 1)
    top = max(2, min(16, round(max(corner[1] for corner in corners))))
    ground = ", ".join(f'"{one}"' for one in stands_on)
    thin = kind == "thin"
    block = (
        f"// Block `mossholm_survival:{name}`, written by `tools/plants/to_pack.py`: change it there. What it looks like\n"
        f"// is in assets/blocks/{name}.ron, where it grows in worldgen.ron.\n"
        "(\n"
        + ('    drops: table("mossholm_survival:wild_grass"),\n' if thin else "")
        + f"    color: {triple(color)},\n"
        + ('    tags: ["mossholm_survival:flowers"],\n' if name in FLOWERS else "")
        + "    solid: false,\n"
        "    opaque: false,\n"
        "    render: cutout,\n"
        "    components: [\n"
        f"        shape(collision: empty, selection: boxes([({8 - side}, 0, {8 - side}, {8 + side}, {top}, {8 + side})])),\n"
        f"        requires_support(side: below, on: [{ground}]),\n"
        + ("        // What is placed there takes its place.\n        replaceable,\n" if thin else "")
        + "        // Any fluid flowing in washes it away.\n"
        "        floodable(),\n"
        "        push(reaction: breaks),\n"
        "    ],\n"
        ")\n")
    return looks, block


def differs(path, wanted):
    if not os.path.exists(path):
        return True
    if isinstance(wanted, str):
        with open(path, encoding="utf-8") as file:
            return file.read() != wanted
    return Image.open(path).convert("RGBA").tobytes() != wanted.tobytes()


def main():
    files = build()
    wrong = [path for path, wanted in files.items() if differs(os.path.join(PACK, path), wanted)]
    if "--check" in sys.argv[1:]:
        for path in wrong:
            print("differs:", path)
        sys.exit(1 if wrong else 0)
    for path in wrong:
        full, wanted = os.path.join(PACK, path), files[path]
        if isinstance(wanted, str):
            with open(full, "w", encoding="utf-8", newline="\n") as file:
                file.write(wanted)
        else:
            wanted.save(full, optimize=True)
    sheets = sum(path.endswith(".png") for path in files)
    print(f"{len(PLANTS)} plants on {sheets} sheets, {len(wrong)} files written")


if __name__ == "__main__":
    main()
