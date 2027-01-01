"""The small life that only makes a place alive: butterfly, ladybird, firefly, glow-worm. Each is a few boxes and plates
painted by hand, letter by letter, and its clips. Units, sides and the writer are those of `creatures.py`; as they are
seen from near and never larger than a flower, they have no skinned legs and no gait.

A plate is a box as thin as a sheet, seen from both sides: its picture has holes, which give a wing its outline.
A box painted in the letters of `GLOWS` glows: it is drawn as bright in the dark, and `<name>_glow.png` is what glows
alone, on black, for the review pictures.

Usage: python tools/creature_models/insects.py [--sheet-only]
Writes the models and the pictures of the coats to the pack's `assets/models/creatures/`; `--sheet-only`: each coat as a model of
its own, to `target/creature_models/`, for review.
"""
import io, math, os, sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(os.path.dirname(HERE), "character_models")]
import blocky  # noqa: E402
from beasts import FINE, chance  # noqa: E402
from creatures import OUT, SHEETS, corners, turned, wave  # noqa: E402
from gltf import glb_bytes  # noqa: E402


def tone(ramp, shade):
    """The colour of a ramp at `shade`, 0 to 1, by thirds of the step between two of its colours."""
    at = min(max(round(shade * 7 * 3) / 3, 0.0), 7.0)
    low = min(int(at), 6)
    return tuple(round(a + (b - a) * (at - low)) for a, b in zip(ramp[low], ramp[low + 1]))

THIN = 0.04
GLOWS = "gG"


class Part:
    """A box on a bone, as those of `beasts.py`, that may be thinner than a texel. `paint` says the letter of each texel
    from its face, column and row, counted from the middle of the animal outwards and from its front to its rear."""

    def __init__(self, name, bone, b, paint, tilt=(0, 0, 0), about=None):
        self.name, self.bone, self.b, self.paint, self.tilt, self.about, self.grow = name, bone, b, paint, tilt, about, 0.0
        self.w, self.h, self.d = (max(0.5, round(FINE * (b[k + 1] - b[k])) / FINE) for k in (0, 2, 4))


class Insect:
    def __init__(self, name, coats, clips, scale=1.0):
        """`coats`: the colours of the letters by the name of the coat, the first with none; `scale`: how large it is in
        the game, beside how it is drawn here, so that a small one has texels enough."""
        self.name, self.coats, self.clips, self.scale = name, coats, clips, scale
        self.bones, self.parts = [("root", None, (0, 0, 0))], []

    def bone(self, name, parent, at):
        self.bones.append((name, parent, at))

    def part(self, *args, **more):
        self.parts.append(Part(*args, **more))

    def pair(self, name, bone, b, paint, tilt=(0, 0, 0), about=None):
        x0, x1, *rest = b
        for side, s in (("r", 1), ("l", -1)):
            on = f"{bone[:-2]}_{side}" if bone.endswith("_r") else bone
            self.part(f"{name}_{side}", on, (x0, x1, *rest) if s > 0 else (-x1, -x0, *rest), paint,
                      (tilt[0], s * tilt[1], s * tilt[2]), about and (s * about[0], *about[1:]))


def drawn(rows):
    """A painter that reads a picture seen from above: a line from the front to the rear, a letter from the middle outwards.
    The sides take the letter of the edge they are under; a sheet has none."""
    def paint(face, out, down, back, part):
        if face not in ("up", "down") and part.h <= 0.5 and part.b[3] - part.b[2] < 0.1:
            return "."
        row = rows[min(back, len(rows) - 1)]
        return row[min(out, len(row) - 1)]
    return paint


def said(**faces):
    """A painter of lines for each face: `up` and `down` from the front to the rear, the others from the top down;
    `side` for both flanks, its letters from the front to the rear. A face that is not named takes `rest`."""
    def paint(face, out, down, back, part):
        rows = faces.get("side" if face in ("east", "west") else face, faces["rest"])
        line = rows[min(back if face in ("up", "down") else down, len(rows) - 1)]
        return line[min(back if face in ("east", "west") else out, len(line) - 1)]
    return paint


def size(part, face):
    w, h, d = (round(FINE * n) for n in (part.w, part.h, part.d))
    return {"up": (w, d), "down": (w, d), "east": (d, h), "west": (d, h)}.get(face, (w, h))


def letter(part, face, col, row):
    w, h = size(part, face)
    deep = round(FINE * part.d)
    if face in ("east", "west"):
        return part.paint(face, 0, row, col if face == "west" else w - 1 - col, part)
    # Where the column is, across the animal: the front is seen from before it.
    o, u, v, gw, gh = corners(part, face)
    at = o + u * gw * (col + 0.5) / w + v * gh * (row + 0.5) / h
    x0, x1 = part.b[0], part.b[1]
    if x0 < -0.01 and x1 > 0.01:
        out = abs(at[0] - (x0 + x1) / 2) * FINE
    else:
        out = (min(abs(x0), abs(x1)), abs(at[0]))
        out = (out[1] - out[0]) * FINE
    back = (at[2] - part.b[4]) / (part.b[5] - part.b[4]) * deep
    return part.paint(face, int(out), row, int(back), part)


def build(insect):
    """{coat: (glb, skin, glow)}."""
    place, x, y, tall, wide = {}, 0, 0, 0, 64
    faces = ("up", "down", "east", "west", "north", "south")
    for part in insect.parts:
        for face in faces:
            w, h = size(part, face)
            if x + w > wide:
                x, y, tall = 0, y + tall, 0
            place[part.name, face] = (x, y)
            x, tall = x + w, max(tall, h)
    canvas = (wide, 2 ** math.ceil(math.log2(y + tall)))
    joint = {b: np.array(p, float) for b, _, p in insect.bones}
    # A mesh for each bone, and another for what glows on it: a few to draw, not one a box.
    k, whole = insect.scale, {}
    for part in insect.parts:
        for face in faces:
            tw, th = size(part, face)
            letters = {letter(part, face, c, r) for c in range(tw) for r in range(th)}
            if letters == {"."}:
                continue
            glows = letters <= set(GLOWS)
            assert glows or not letters & set(GLOWS), f"{part.name}: one that glows does so on all of a face"
            U, V = place[part.name, face]
            o, u, v, gw, gh = corners(part, face)
            ps, uv = [o, o + u * gw, o + u * gw + v * gh, o + v * gh], [(0, 0), (tw, 0), (tw, th), (0, th)]
            name = part.bone + ("_glows" if glows else "_drawn")
            whole.setdefault((name, part.bone), []).append(
                ([list(np.round(k * (turned(ps[i], part, joint[part.bone]) - joint[part.bone]), 4)) for i in (0, 3, 2, 1)],
                 [(U + uv[i][0], V + uv[i][1]) for i in (0, 3, 2, 1)]))
    meshes = [(name, bone, quads) for (name, bone), quads in whole.items()]
    bright = {name for name, *_ in meshes if name.endswith("_glows")}
    bones = [(b, parent, tuple(k * c for c in p)) for b, parent, p in insect.bones]
    clips = [(name, long, loops, {bone: {way: [(t, tuple(k * c for c in v) if way == "position" else v) for t, v in keys]
                                         for way, keys in ways.items()} for bone, ways in tracks.items()})
             for name, long, loops, tracks in insect.clips]
    first, out = next(iter(insect.coats.values())), {}
    for coat, colors in insect.coats.items():
        ramps = {k: blocky.ramp(c, 0.42, 1.32) for k, c in {**first, **colors}.items()}
        skin, glow = Image.new("RGBA", canvas), Image.new("RGB", canvas)
        for part in insect.parts:
            for face in faces:
                (tw, th), (U, V) = size(part, face), place[part.name, face]
                for r in range(th):
                    for c in range(tw):
                        one = letter(part, face, c, r)
                        if one == ".":
                            continue
                        shade = 0.60 + {"up": 0.08, "down": 0.04 if part.b[3] - part.b[2] < 0.1 else -0.10}.get(face, -0.03) + 0.10 * (chance(U + c, V + r, 3) - 0.5)
                        color = tone(ramps[one], 0.72 if one in GLOWS else shade)
                        skin.putpixel((U + c, V + r), (*color, 255))
                        if one in GLOWS:
                            glow.putpixel((U + c, V + r), color)
        out[coat] = (glb_bytes(bones, meshes, [], skin, clips, set(), bright), skin, glow)
    return out


def still(*turn, length=1.0):
    return [(0, turn), (length, turn)]


# ------------------------------------------------------------------ butterfly
# The right wing from above, the body at the left, the head at the top: `e` its edge, `m` what fills it, `v` its veins,
# `d` what is dotted on its edge, `s` and `t` an eye on it.
VEINED = drawn([
    "......eee.",
    "...eeemmde",
    ".eemmvmmed",
    "emmmmvmmme",
    "emmmvmmmed",
    "eemvmmmmee",
    ".eevvvvee.",
    "emmmmmmme.",
    "emmmvmmmde",
    "emmmmvmmee",
    ".emmmmvde.",
    "..eemmee..",
    "....ee....",
])
EYED = drawn([
    "......eee.",
    "...eeemdee",
    ".emmmmtsde",
    "mmmmmestde",
    "mmmmmmeedm",
    "mmmmmmmmdm",
    ".mmmmmmmm.",
    "emmmmmmmm.",
    "eemmmedddm",
    "eemmmdstdm",
    ".eemmdtsm.",
    "..emmmddm.",
    "....mm....",
])


def butterfly():
    def wing(face, out, down, back, part):
        one = (EYED if part.name.startswith("eyed") else VEINED)(face, out, down, back, part)
        # Its underside is duller, and has no eye on it.
        return {"m": "u", "s": "u", "t": "u", "d": "u"}.get(one, one) if face == "down" and one != "." else one
    beats = lambda s: {"rotation": wave(0.36, lambda a: (0, 0, s * (26 + 52 * math.cos(a))), 12)}
    opens = lambda s: {"rotation": [(t, (0, 0, s * v)) for t, v in ((0, 74), (0.9, 78), (1.7, 24), (2.2, 18), (2.7, 24), (3.4, 74), (4.0, 74))]}
    a = Insect("butterfly", {
        "": {"m": "#e8822a", "u": "#e2a468", "e": "#2a2020", "v": "#3a2622", "d": "#f3ead8", "s": "#2a2020", "t": "#2a2020", "b": "#2c2422", "h": "#40332e", "l": "#2c2422"},
        "blue": {"m": "#3f8fe0", "u": "#a39684", "e": "#1d2338", "v": "#57a6ee", "d": "#cfe6f7"},
        "yellow": {"m": "#f0dc52", "u": "#f2e88a", "e": "#d9bd3c", "v": "#f0dc52", "d": "#e08a34", "b": "#6b6138", "h": "#83784a"},
        "white": {"m": "#f0ece2", "u": "#f2f3d6", "e": "#cfcabd", "v": "#f0ece2", "d": "#4c4744", "b": "#57524c", "h": "#77706a"},
    }, [
        ("fly", 0.36, True, {"wing_r": beats(1), "wing_l": beats(-1), "body": {"rotation": still(-14, 0, 0, length=0.36), "position": wave(0.36, lambda a: (0, -0.55 * math.cos(a), 0), 12)}}),
        ("rest", 4.0, True, {"wing_r": opens(1), "wing_l": opens(-1), "head": {"rotation": wave(4.0, lambda a: (4 * math.sin(3 * a), 0, 0))}}),
    ], 0.75)
    shape(a, "wing", wing)
    return a


def shape(a, name, wing):
    a.bone("body", "root", (0, 1.2, 0)), a.bone("head", "body", (0, 1.4, -1.6))
    a.bone("wing_r", "body", (0.3, 1.75, 0)), a.bone("wing_l", "body", (-0.3, 1.75, 0))
    a.part("thorax", "body", (-0.5, 0.5, 0.8, 1.8, -1.6, 0.4), said(rest=["hh", "bb"]))
    a.part("abdomen", "body", (-0.4, 0.4, 0.8, 1.5, 0.4, 3.4), said(rest=["bbbbbb"], side=["bhbhbb", "bbbbbb"], up=["b", "h", "b", "h", "b", "b"]))
    a.part("skull", "head", (-0.5, 0.5, 0.9, 1.7, -2.5, -1.6), said(rest=["hh", "hh"], side=["be", "bb"]))
    feelers(a, (0.25, 1.6, -2.3), 2.4, (34, -24), knob=0.17)
    a.pair(name, "wing_r", (0.3, 5.3, 1.75, 1.75 + THIN, -3.4, 3.1), wing)


def peacock():
    """The butterfly with eyes on its wings: the same boxes, another picture of the wings."""
    a = butterfly()
    b = Insect("butterfly_eyed", {"": {"m": "#b8432c", "u": "#6e5347", "e": "#2f2323", "v": "#2f2323", "d": "#e6c873", "s": "#3f6fc4", "t": "#221c26", "b": "#3a2a26", "h": "#5a3f35", "l": "#3a2a26"}}, a.clips, a.scale)
    shape(b, "eyed", lambda face, out, down, back, part: {"m": "u", "s": "u", "t": "u", "d": "u"}.get(EYED(face, out, down, back, part), EYED(face, out, down, back, part)) if face == "down" else EYED(face, out, down, back, part))
    return b


# ------------------------------------------------------------------ those with hard wings over their thin ones
def hovering(length, lift, tilt, cover=(-38, 52), thin=70):
    """Its covers held up and out, the thin wings beating under them."""
    out = {"body": {"rotation": still(tilt, 0, 0, length=length), "position": wave(length, lambda a: (0, 0.12 * math.sin(a), 0), 8)}}
    for side, s in (("r", 1), ("l", -1)):
        out[f"cover_{side}"] = {"rotation": still(cover[0], s * cover[1], s * lift, length=length)}
        out[f"wing_{side}"] = {"rotation": wave(length, lambda a, s=s: (0, s * thin, s * (12 + 42 * math.cos(a))), 8)}
    return out


def steps(length, far):
    return {f"legs{k}": {"rotation": wave(length, lambda a, k=k: (0, far * math.sin(a + math.pi * (k % 2)), 0), 8)} for k in range(3)}


def ladybird():
    a = Insect("ladybird", {
        "": {"m": "#d63325", "o": "#b3281c", "p": "#231d20", "k": "#231d20", "w": "#f3eee2", "f": "#8f8a86", "l": "#2b2526"},
        "orange": {"m": "#e58a2c", "o": "#c06f20"},
        "yellow": {"m": "#ecc842", "o": "#c6a22e"},
        "black": {"m": "#2e282e", "o": "#211c21", "p": "#d23a28"},
    }, [
        ("fly", 0.12, True, hovering(0.12, 14, -20)),
        ("walk", 0.4, True, {**steps(0.4, 22), "body": {"rotation": wave(0.4, lambda a: (0, 2 * math.sin(a), 0), 8)}}),
        ("rest", 4.0, True, {"head": {"rotation": wave(4.0, lambda a: (3 * math.sin(2 * a), 9 * math.sin(a), 0))}}),
    ], 0.6)
    a.bone("body", "root", (0, 1, 0)), a.bone("head", "body", (0, 1.2, -1.5))
    for side, s in (("r", 1), ("l", -1)):
        a.bone(f"cover_{side}", "body", (s * 0.4, 2.0, -1.5)), a.bone(f"wing_{side}", "body", (s * 0.5, 1.7, -1.3))
    a.part("belly", "body", (-1.5, 1.5, 0.6, 1.2, -1.4, 2.1), said(rest=["lll"]))
    # The covers, a dome of three steps with its corners cut: a dot in front, two behind, one across the seam.
    a.pair("low", "cover_r", (0, 2.0, 1.0, 1.9, -1.0, 1.6), said(rest=["mmmm", "oooo"], up=["mmmm"], side=["mppmm", "omppo"]))
    a.pair("ends", "cover_r", (0, 1.5, 1.0, 1.9, -1.5, 2.1), said(rest=["mmm", "ooo"], up=["mmm"], side=["mmmmmmm", "ooooooo"]))
    a.pair("mid", "cover_r", (0, 1.6, 1.9, 2.5, -1.2, 1.7), said(rest=["mmm"], up=["pmm", "mmp", "mmp", "mmm", "mpm", "mmm"], side=["mppmmm"], north=["pmm"], south=["mmm"]))
    a.pair("top", "cover_r", (0, 1.0, 2.5, 2.9, -0.7, 1.2), said(rest=["mm"], up=["mm", "mm", "mp", "mm"], side=["mmpm"]))
    a.part("shoulders", "head", (-1.2, 1.2, 0.9, 2.0, -2.2, -1.5), said(rest=["kkk", "kkk"], up=["kkw", "kkk"], north=["kkw", "kkw"], side=["wk", "wk"]))
    a.part("skull", "head", (-0.8, 0.8, 0.8, 1.6, -2.9, -2.2), said(rest=["kk"], north=["kw", "kk"]))
    feelers(a, (0.4, 1.3, -2.8), 0.9, (12, -38))
    a.pair("sheet", "wing_r", (0.1, 1.6, 1.72, 1.72 + THIN, -1.3, 1.9), drawn(["ff.", "fff", "fff", "fff", "fff", ".f."]))
    legs(a, 1.4, (-1.0, 0.2, 1.4), 0.9)
    return a


def legs(a, wide, places_, long):
    """Three pairs, each of a thigh that goes out and a shin that comes down."""
    for k, z in enumerate(places_):
        a.bone(f"legs{k}", "body", (0, 0.8, z))
        turn = (26, 0, -26)[k]
        a.pair(f"thigh{k}", f"legs{k}", (wide - 0.4, wide + long, 0.55, 0.8, z, z + 0.28), said(rest=["l"]), tilt=(0, turn, 0), about=(wide, 0.6, z))
        a.pair(f"shin{k}", f"legs{k}", (wide + long - 0.25, wide + long, 0.0, 0.6, z, z + 0.28), said(rest=["l"]), tilt=(0, turn, 0), about=(wide, 0.6, z))


def feelers(a, at, long, turn, knob=0.0):
    """Two thin bars from its brow, up and apart."""
    x, y, z = at
    held = dict(tilt=(*turn, 0), about=at)
    a.pair("feeler", "head", (x - 0.09, x + 0.09, y - 0.09, y + 0.09, z - long, z), said(rest=["l"]), **held)
    if knob:
        a.pair("knob", "head", (x - knob, x + knob, y - knob, y + knob, z - long - 0.4, z - long), said(rest=["l"]), **held)


def again(tracks, times, length):
    """A short clip gone through `times` times, for one that is long for the sake of something else."""
    return {bone: {way: [(round(t + n * length, 5), v) for n in range(times) for t, v in keys[n > 0:]] for way, keys in ways.items()}
            for bone, ways in tracks.items()}


def lit(length, on, off, far=-2.55):
    """What glows is drawn into the chest while it is out: a clip moves, it colours nothing."""
    return [(0, (0, 0, far)), (on, (0, 0, far)), (on + 0.04, (0, 0, 0)), (off, (0, 0, 0)), (off + 0.04, (0, 0, far)), (length, (0, 0, far))]


def firefly():
    a = Insect("firefly", {
        "": {"m": "#3a302c", "o": "#c9a24a", "r": "#cf6a3c", "k": "#231d1c", "f": "#8a8078", "l": "#2c2422", "g": "#b4f03c", "G": "#e4ff7a", "s": "#5a4a40", "d": "#8f8a4e"},
    }, [
        ("fly", 2.4, True, {**again(hovering(0.1, 12, 24, cover=(-30, 40), thin=76), 24, 0.1), "lantern": {"position": lit(2.4, 0.2, 1.2)}}),
        ("rest", 4.0, True, {"head": {"rotation": wave(4.0, lambda a: (3 * math.sin(2 * a), 0, 0))}, "body": {"position": wave(4.0, lambda a: (0, 0.05 * math.sin(a), 0))},
                             "lantern": {"position": lit(4.0, 0.6, 2.2)}}),
    ], 0.6)
    a.bone("body", "root", (0, 1, -0.6)), a.bone("head", "body", (0, 1.2, -1.6))
    for side, s in (("r", 1), ("l", -1)):
        a.bone(f"cover_{side}", "body", (s * 0.3, 1.8, -1.6)), a.bone(f"wing_{side}", "body", (s * 0.4, 1.6, -1.4))
    a.part("chest", "body", (-0.9, 0.9, 0.55, 1.35, -1.6, 1.0), said(rest=["ss"]))
    # The end of its belly, and over it, while it is lit, its light: a skin that comes out of the chest.
    a.bone("lantern", "body", (0, 0.95, 1.0))
    a.part("belly", "body", (-0.75, 0.75, 0.68, 1.22, 1.0, 3.4), said(rest=["dd"]))
    a.part("light", "lantern", (-0.82, 0.82, 0.62, 1.28, 1.02, 3.5), said(rest=["gG"], up=["gG", "Gg", "gG", "Gg", "gg"], down=["GG"], side=["gGgGg", "GGGGG"], south=["Gg"]))
    a.pair("cover", "cover_r", (0, 1.1, 1.3, 1.9, -1.6, 2.6), said(rest=["mm"], up=["mo", "mo", "mo", "mo", "mo", "mo", "mo", "oo"], side=["oooooooo"], south=["oo"]))
    a.part("shield", "head", (-0.9, 0.9, 1.0, 2.0, -2.7, -1.6), said(rest=["rr"], up=["ro", "kr", "kr"], north=["kr", "kr"], side=["oro", "rrr"]))
    a.part("skull", "head", (-0.6, 0.6, 0.7, 1.3, -3.1, -2.4), said(rest=["k"]))
    feelers(a, (0.35, 1.2, -3.0), 2.0, (20, -34))
    a.pair("sheet", "wing_r", (0.1, 1.1, 1.5, 1.5 + THIN, -1.4, 2.6), drawn(["f.", "ff", "ff", "ff", "ff", "ff", "ff", ".f"]))
    legs(a, 0.8, (-1.3, -0.4, 0.6), 0.9)
    return a


def glow_worm():
    """Under a roof of rock: it lies in its thread, its light at its end, and lets lines of beads down."""
    a = Insect("glow_worm", {
        "": {"m": "#8c7a5c", "o": "#6e5e46", "k": "#3c3228", "g": "#34cfd0", "G": "#8ff4ea", "t": "#9fd8d8", "n": "#5d6a70"},
        "green": {"g": "#4ccf74", "G": "#a4f7b4", "t": "#a4d8b0"},
    }, [
        ("rest", 6.0, True, {"body": {"rotation": wave(6.0, lambda a: (0, 5 * math.sin(a), 0))},
                             **{f"line{k}": {"rotation": wave(6.0, lambda a, k=k: (2.4 * math.sin(a + k), 0, 2.4 * math.cos(a + 2 * k)))} for k in range(6)}}),
    ], 0.85)
    a.bone("body", "root", (0, -0.5, 0))
    a.part("nest", "root", (-0.5, 0.5, -0.45, -0.4, -4.0, 4.0), drawn(["n.", "n", "n.", "n", "n.", "n", "n", "n."]))
    a.part("worm", "body", (-0.5, 0.5, -1.2, -0.3, -2.2, 1.6), said(rest=["mm"], side=["kmomomom", "ommmmmmm"], down=["k", "m", "o", "m", "o", "m", "o", "m"], north=["kk"]))
    a.part("lamp", "body", (-0.5, 0.5, -1.3, -0.3, 1.6, 3.2), said(rest=["Gg"], side=["gGg", "GGg"]))
    for k, (x, z, long) in enumerate(((0.9, -3.2, 5.0), (-0.7, -1.9, 8.5), (1.1, -0.4, 6.5), (-1.0, 0.8, 4.0), (0.8, 2.0, 9.5), (-0.6, 3.1, 6.0))):
        a.bone(f"line{k}", "root", (x, 0, z))
        a.part(f"thread{k}", f"line{k}", (x - 0.06, x + 0.06, -long, 0, z - 0.06, z + 0.06), said(rest=["t"]))
        for n in range(int(long // 1.6)):
            y = -long + 1.6 * n
            r = 0.26 if n == 0 else 0.17
            a.part(f"bead{k}_{n}", f"line{k}", (x - r, x + r, y - r, y + r, z - r, z + r), said(rest=["G" if n == 0 else "g"]))
    return a


def all_insects():
    return [butterfly(), peacock(), ladybird(), firefly(), glow_worm()]


def main():
    review = "--sheet-only" in sys.argv
    where = SHEETS if review else OUT
    os.makedirs(where, exist_ok=True)
    for insect in all_insects():
        for coat, (glb, skin, glow) in build(insect).items():
            name = insect.name + (f"_{coat}" if coat else "")
            # The one with eyes on its wings is a coat of the other: its boxes are the same.
            if review or not coat and insect.name != "butterfly_eyed":
                blocky.write_if_changed(os.path.join(where, f"{name}.glb"), glb)
                print(f"{name}: {len(glb) // 1024} KiB, {len(insect.parts)} boxes, texture {skin.size}")
            else:
                bytes_ = io.BytesIO()
                skin.save(bytes_, "PNG", optimize=True)
                blocky.write_if_changed(os.path.join(where, f"{name}.png"), bytes_.getvalue())
            if review and glow.getbbox():
                glow.save(os.path.join(where, f"{name}_glow.png"))


if __name__ == "__main__":
    main()
