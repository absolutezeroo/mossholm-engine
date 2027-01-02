"""What the sheets that give a code do not show: one picture at every size, its palette, where its faults are, held in a hand, as cubes, its frames one over the other.
Drawn in Python, to work by: none of it is the game, and none of it lets a picture in."""
import numpy as np
from PIL import Image, ImageDraw

import materials
import voxels
from clusters import doubled_corners, lone_pixels
from craft import tones
from drawing.face import Face, patches, picture
from drawing.shape import Shape
from palette import to_oklch
from preview import BACK, DARK, PALE, _font, enlarge, frame

MIDDLE = (120, 120, 126, 255)
# What is pointed at, and the colour that points at it.
POINTS = {"alone in its tone": (255, 60, 200, 255), "a patch of two": (255, 190, 0, 255), "only filling a corner": (0, 230, 255, 255)}


def board(tiles, wide=1560):
    """[(title, picture)] laid in lines, none over `wide`."""
    places, x, y, row = [], 12, 12, 0
    for title, image in tiles:
        need = max(image.width, 8 * len(title) if title else 0)
        if x + need > wide and x > 12:
            x, y, row = 12, y + row + 34, 0
        places.append((title, image, x, y))
        x, row = x + need + 16, max(row, image.height)
    out = Image.new("RGBA", (wide, y + row + 34), BACK)
    pen = ImageDraw.Draw(out)
    for title, image, x, y in places:
        pen.text((x, y), title, fill="white", font=_font(14))
        out.alpha_composite(image.convert("RGBA"), (x, y + 20))
    return out.convert("RGB")


def on(image, ground):
    out = Image.new("RGBA", image.size, ground)
    out.alpha_composite(image)
    return out


def palette(image):
    """Its tones from the darkest to the lightest, each as wide as it is used, with how light it is from 0 to 100."""
    counted = sorted((to_oklch("#%02x%02x%02x" % tone[:3])[0], tone, many) for many, tone in image.getcolors(1 << 16) if tone[3])
    total = sum(many for *_, many in counted)
    wides = [max(26, round(460 * many / total)) for *_, many in counted]
    out = Image.new("RGBA", (sum(wides), 76), DARK)
    pen, x = ImageDraw.Draw(out), 0
    for (light, tone, _), wide in zip(counted, wides):
        pen.rectangle((x, 0, x + wide - 1, 55), fill=tone)
        pen.text((x + 3, 58), f"{100 * light:.0f}", fill="white", font=_font(12))
        x += wide
    return out


def faulty(image, kind):
    """(the picture, paled, its doubtful pixels in the colours of `POINTS`; how many of each). To be looked at, not to be emptied: an eye is a lone pixel too."""
    grid = tones(image)
    # A block goes round: a patch cut by its edge goes on past it.
    parts = patches(grid) if kind != "item" else [np.argwhere(part.mask) for tone in np.unique(grid[grid != -1]) for part in Shape(grid == tone).parts()]
    pairs = {(int(x), int(y)) for part in parts if len(part) == 2 for y, x in part}
    found = {"alone in its tone": set(map(tuple, lone_pixels(image, wrap=kind != "item"))), "a patch of two": pairs,
             "only filling a corner": set(map(tuple, doubled_corners(image))) if kind == "item" else set()}
    grey = image.convert("L").point(lambda v: 90 + v // 3)
    out = Image.merge("RGBA", (grey, grey, grey, image.getchannel("A")))
    for what, places in reversed(found.items()):
        for x, y in places:
            out.putpixel((int(x), int(y)), POINTS[what])
    return out, {what: len(places) for what, places in found.items()}


def held(image, size=(420, 420)):
    """An item as thick as one of its pixels, turned as a hand holds it: whether its shape says what it is from aside."""
    grid = np.asarray(image.convert("RGBA"))
    seen = sorted({tuple(p) for row in grid.tolist() for p in map(tuple, row) if p[3]})
    of = {tone: k for k, tone in enumerate(seen, 1)}
    cells = np.zeros((grid.shape[1], grid.shape[0], 1), int)
    for y, x in np.argwhere(grid[..., 3] > 0):
        cells[x, grid.shape[0] - 1 - y, 0] = of[tuple(grid[y, x].tolist())]
    blocks = [(dict.fromkeys(voxels.NAMES, Image.new("RGBA", (32, 32), tone)), ()) for tone in seen]
    return voxels.Scene(cells, blocks).look((38, 27, 34), (16, 15.5, 0.5), size, fov=46)


def cubes(worn, turned=(), size=(420, 420)):
    """One block, then eight, from a corner above."""
    out = []
    for many, eye in ((1, (2.5, 2.3, 2.9)), (2, (5, 4.6, 5.8))):
        out.append(voxels.Scene(np.ones((many,) * 3, int), [(worn, turned)]).look(eye, (many / 2, many / 2 - 0.05, many / 2), size, fov=36))
    return out


def onion(strip, most=8):
    """Each frame of a strip over the ghost of the one before: what moves, and how far."""
    side, many = strip.width, strip.height // strip.width
    frames = [strip.crop((0, side * k, side, side * (k + 1))) for k in range(many)]
    out = []
    for k in range(0, many, max(1, -(-many // most))):
        now, before = np.asarray(frames[k]).astype(int), np.asarray(frames[k - 1]).astype(int)
        moved = (now != before).any(-1)
        ghost = Image.blend(on(frames[k - 1], MIDDLE), on(frames[k], MIDDLE), 0.7)
        marked = np.asarray(ghost).copy()
        marked[moved] = (marked[moved] * 0.55 + np.array((255, 60, 200, 255)) * 0.45).astype(np.uint8)
        out.append((f"frame {k}: {moved.mean():.0%} moves", enlarge(Image.fromarray(marked), 6)))
    return out


def every(image, kind, worn=None, turned=()):
    """All of these for one picture, as tiles for `board`. `worn`: the six faces of a block."""
    one = frame(image.convert("RGBA"))
    tiles = [(f"x{times}", on(enlarge(one, times), MIDDLE)) for times in (1, 4, 8, 16)]
    tiles += [(name, on(enlarge(one, 8), ground)) for name, ground in (("dark", DARK), ("pale", PALE))]
    marked, many = faulty(one, kind)
    tiles.append(("; ".join(f"{count} {what}" for what, count in many.items() if count) or "no doubtful pixel", on(enlarge(marked, 12), DARK)))
    tiles.append(("its tones, as wide as they are used", palette(one)))
    if kind == "item":
        tiles.append(("held, simulated", held(one)))
    elif worn:
        tiles += zip(("a block, simulated", "eight"), cubes(worn, turned))
    return tiles + (onion(image) if image.height > image.width else [])


def catalogue(drawn):
    """What the workshop can do, in pictures: its matters, the bodies a face is made of, then all it drew, `drawn` a dict of module -> [(name, picture)]."""
    tiles = []
    for name, matter in materials.ALL.items():
        for what, line in (("", matter.tones), (" on a block", matter.calm(2, 2))):
            strip = Image.new("RGBA", (26 * len(line), 40))
            pen = ImageDraw.Draw(strip)
            for k, tone in enumerate(line):
                pen.rectangle((26 * k, 0, 26 * k + 25, 39), fill=tone)
            tiles.append((name + what, strip))
    grey = materials.STONE.calm(2, 2)
    for what in ("masses", "courses", "ridges", "beds"):
        at = getattr(Face(3), what)().rough().toned((12, 18, 32, 26, 12))
        tiles.append((f"Face.{what}", enlarge(picture(at, grey), 4)))
    tiles.append(("Face.masses, breaks", enlarge(picture(Face(3).masses().breaks().rough().toned((12, 18, 32, 26, 12)), grey), 4)))
    for module, all_ in drawn.items():
        for name, image in all_:
            tiles.append((f"{module}: {name}", on(enlarge(frame(image.convert("RGBA")), 3), MIDDLE)))
    return board(tiles, 2000)
