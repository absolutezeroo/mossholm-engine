"""Builds the animals of the game pack: `content/mossholm_survival/assets/models/creatures/<name>.glb`, each with its boxes
painted on one texture, legs of one piece that bend, and its clips; and beside it `<name>_<coat>.png`, that texture in
the other colours its kind comes in.

Run, it draws for review only, in `target/creature_models/` (git-ignored): the models, and a sheet of all of them, of their
clips and of their coats. What goes into the packs goes through `gallery.py`, once it was looked at.

What each is made of is in `beasts.py`, `wilds.py`, `waters.py`, `climbers.py` and `fliers.py`, whose wings are in `flight.py`, and the other sex and the young of some in `families.py` and `litters.py`, those whose wool is cut in `shorn.py`, those of the example packs, which go to their own folders, in `packed.py`; how those that strike do in `blows.py`. What covers them, hair, wool, feathers or scales, is laid by `covering.py`. The renderer and the glb writer are the player character's.

Usage: python tools/creature_models/creatures.py [name...]   (names: these alone, and no sheet)
"""
import io, math, os, sys
from dataclasses import dataclass
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path[:0] = [HERE, os.path.join(os.path.dirname(HERE), "character_models"), os.path.join(os.path.dirname(HERE), "pixel_art"), os.path.dirname(HERE)]
import anatomy  # noqa: E402
import blocky  # noqa: E402
import covering  # noqa: E402
import play  # noqa: E402
import sculpt  # noqa: E402
import render as R  # noqa: E402
from animation import clips as motion  # noqa: E402
from animation import clearance, skeleton  # noqa: E402
from beasts import COATS, FINE, PLAIN, Box, all_beasts  # noqa: E402
from blows import blows  # noqa: E402
from climbers import all_climbers, spider_ways, squirrel_ways, treads  # noqa: E402
from families import all_families  # noqa: E402
from fliers import all_fliers  # noqa: E402
from flight import flights, perched  # noqa: E402
from gltf import glb_bytes  # noqa: E402
from litters import all_litters  # noqa: E402
from monsters import WAITING, all_monsters  # noqa: E402
from packed import all_packed  # noqa: E402
from shorn import all_shorn  # noqa: E402
from waters import WAYS, all_waters, legged_swims, own_ways  # noqa: E402
from wilds import all_wilds  # noqa: E402

WAYS["spider"] = spider_ways
TRUNK = ("body", "pelvis")
# The clips written by hand whose body moves over its feet, and the legs that leave the ground in each.
STANDS = {"ram": (), "volley": (), "bellow": (), "graze": (), "flick": (), "load": (), "maul": ("front_r",), "stomp": ("front_r", "front_l"), "rear": ("front_r", "front_l")}
OUT = os.path.join(REPO, "content", "mossholm_survival", "assets", "models", "creatures")
SHEETS = os.path.join(REPO, "target", "creature_models")


class Texel:
    """A texel of a face. `col`, `row`, `w`, `h` and `front` count in the units of the boxes, 16 a block, for what is as
    large as one; `fcol`, `frow`, `fw`, `fh` and `ffront` in texels, `FINE` for each unit, for what is drawn finer."""

    def __init__(self, box, face, col, row, w, h, place):
        self.box, self.face, self.fcol, self.frow, self.fw, self.fh = box, face, col, row, w, h
        self.col, self.row, self.w, self.h = col // FINE, row // FINE, w // FINE, h // FINE
        self.x, self.y, self.z = place
        # On a side, the column counted from the front of the animal.
        self.ffront = w - 1 - col if face == "east" else col
        self.front = self.ffront // FINE


def unfolded(b):
    w, d = round(FINE * b.w), round(FINE * b.d)
    return {"up": (d, 0), "down": (d + w, 0), "east": (0, d), "north": (d, d), "west": (d + w, d), "south": (2 * d + w, d)}


def face_size(b, f):
    w, h, d = (round(FINE * side) for side in (b.w, b.h, b.d))
    return {"up": (w, d), "down": (w, d), "east": (d, h), "west": (d, h)}.get(f, (w, h))


def turned(p, b, joint):
    """The point `p` of the box `b` as its tilt puts it: around X, then Y, then Z."""
    about = b.about or joint
    v = np.array(p, float) - about
    for axis, deg in enumerate(b.tilt):
        c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
        i, j = [(1, 2), (2, 0), (0, 1)][axis]
        v[i], v[j] = c * v[i] - s * v[j], s * v[i] + c * v[j]
    return v + about


def corners(b, f, grow=0.0):
    """The face's corners and the directions of its texture."""
    n, u, v, sel = blocky.FACES[f]
    at = dict(zip(("x0", "x1", "y0", "y1", "z0", "z1"), b.b))
    for k in at:
        at[k] += -grow if k.endswith("0") else grow
    o = np.array([at[s] for s in sel], float)
    size = np.array([at["x1"] - at["x0"], at["y1"] - at["y0"], at["z1"] - at["z0"]])
    return o, np.array(u, float), np.array(v, float), abs(np.array(u)) @ size, abs(np.array(v)) @ size


def quads(b, place, joint):
    """The faces of a box where they stand: [(corners, places on the picture, face, the way it looks)]."""
    U, V = place[b.name]
    return [one for f, at in unfolded(b).items() for one in cut(b, f, (U + at[0], V + at[1]), face_size(b, f), joint)]


def cut(b, f, at, size, joint):
    """A face of a box, whose picture is `size` large at `at`. Of one that is carved (`sculpt.py`), in as many as it takes, each with its own part of the same picture."""
    carve, out = getattr(b, "carve", None), []
    o, u, v, gw, gh = corners(b, f, b.grow)

    def there(s, t):
        p = o + u * gw * s + v * gh * t
        if not carve:
            return turned(p, b, joint)
        p = carve.before(p)
        return carve.after(p if carve.level else turned(p, b, joint))
    across, down = (_cuts(carve, way) for way in (u, v))
    for s0, s1 in zip(across, across[1:]):
        for t0, t1 in zip(down, down[1:]):
            shares = ((s0, t0), (s0, t1), (s1, t1), (s1, t0))
            ps = [np.round(there(*share), 4) for share in shares]
            out.append(([list(p) for p in ps], [(at[0] + s * size[0], at[1] + t * size[1]) for s, t in shares], f, looks_to(ps)))
    return out


def _cuts(carve, way):
    """Where a side of a face is cut, from 0 to 1 the way it goes."""
    if not carve:
        return [0, 1]
    axis = int(np.argmax(np.abs(way)))
    at = [t if way[axis] > 0 else 1 - t for t in carve.cut.get(axis, ())]
    return sorted({0, 1, *(t for t in at if 1e-6 < t < 1 - 1e-6)})


def looks_to(ps):
    """The way four corners look, as one."""
    n = np.cross(np.subtract(ps[2], ps[0]), np.subtract(ps[3], ps[1]))
    return tuple(map(float, n / max(np.linalg.norm(n), 1e-9)))


def limb_quads(limb, place, sole, parent):
    """The leg's skin, from its thigh to its sole: [(corners, places on the picture, what holds each, the way it looks)]. The ring at its knee is held by the bone that turns half as much, those
    of its ankle, `sole[1]` high, and of its sole by its foot, `sole[0]`: it goes as one, and its edge never into the ground. The rings between, and how wide each is, are of `sculpt.LEGS`; the
    picture goes down it as it always did. Its haunch goes over the flank, and wears the picture of the flank."""
    b, high, bend, low, knee = limb
    foot, ankle = sole
    x0, x1, bottom, top, z0, z1 = b.b
    middle, deep = np.array(((x0 + x1) / 2, (z0 + z1) / 2)), z1 - z0
    places = {"thigh": (knee, top, high), "joint": (knee, knee, bend), "shank": (ankle, knee, low), "ankle": (ankle, ankle, foot)}
    half, side, at = (x1 - x0) / 2, 1 if middle[0] > 0 else -1, abs(middle[0])
    # It comes out of the body by a little, never as a shelf under it: how far from the middle its top may go, how high, and how long it is there.
    most, rises, reach = None, 0.0, 9e9
    if b.line:
        under, over, *_ = b.line.section(middle[1])
        within, stands = (0.3, 0.1) if b.haunch else (0.06, -0.14)
        ends = b.rings[0][3] * deep / 2
        most = min(b.line.half(under + within * (over - under), middle[1] + end * ends) for end in (-1, 0, 1)) + stands
        if not b.haunch:
            rises = max(under + 0.1 * (over - under) - top, 0.0)
            reach = max(min(middle[1] - b.line.front, b.line.rear - middle[1]) - 0.15, 0.3 * deep)
    # Its top is in the body: it goes with the body more than with the thigh.
    held = {parent: 0.6, high: 0.4} if b.line and not b.haunch else None
    rings = []
    for part, share, wide, long, back in b.rings:
        y0, y1, bone = places[part]
        y = y0 + share * (y1 - y0)
        outer, inner = at + half * wide, at - half * wide
        if most is not None:
            outer = max(min(outer, most + max(at + half - most, 0.0) * (top - y) / (top - bottom)), inner + half)
        first = not rings
        if first and most is not None:
            inner = min(inner, most - 0.4)    # one that stands at the side of a body reaches into it
        rings.append((y + rises * first, (outer - inner) / 2 / half, min(long, 2 * reach / deep) if first else long, back * deep, held if first and held else bone, side * ((outer + inner) / 2 - at), y))
    rings.append((bottom, 1.0, 1.0, 0.0, foot, 0.0, bottom))
    U, V = place[b.name]
    out = []

    def skin(ps, uv, holds):
        ps = [[round(float(c), 4) for c in p] for p in ps]
        out.append((ps, uv, holds, looks_to(ps)))
    there = lambda p, ring: (middle[0] + (p[0] - middle[0]) * ring[1] + ring[5], ring[0], middle[1] + (p[2] - middle[1]) * ring[2] + ring[3])
    for f, (fu, fv) in unfolded(b).items():
        o, u, v, gw, gh = corners(b, f)
        tw, th = face_size(b, f)
        if f in ("up", "down"):
            ring = rings[0] if f == "up" else rings[-1]
            skin([there(p, ring) for p in (o, o + v * gh, o + u * gw + v * gh, o + u * gw)], [(U + fu, V + fv), (U + fu, V + fv + th), (U + fu + tw, V + fv + th), (U + fu + tw, V + fv)], [ring[4]] * 4)
            continue
        row = lambda y: V + fv + th * (top - y) / (top - bottom)
        for one, two in zip(rings, rings[1:]):
            skin([there(o, one), there(o, two), there(o + u * gw, two), there(o + u * gw, one)],
                 [(U + fu, row(one[6])), (U + fu, row(two[6])), (U + fu + tw, row(two[6])), (U + fu + tw, row(one[6]))], [one[4], two[4], two[4], one[4]])
    if b.haunch:
        for ps, uv, holds in haunch(b, rings[0], place, middle, deep, high, parent):
            skin(ps, uv, holds)
    return out


LIES = 0.42    # how high on the flank a haunch is the widest, a share of its height


def haunch(b, ring, place, middle, deep, high, parent):
    """What of a thigh goes up over the flank. Under the belly it wears the picture of the leg, seen in a mirror from its top; from there on that of the flank behind it, each colour at its
    own height, so that none stops there."""
    line, out = b.haunch, 1 if middle[0] > 0 else -1
    half, z = deep / 2 * ring[2], middle[1] + ring[3]
    low, top, *_ = line.section(z)
    wide, at = (b.b[1] - b.b[0]) / 2 * ring[1], abs(middle[0] + ring[5])
    inner = at - wide
    sections = [(ring[0], at + wide, inner, half, high)]
    for y, stands, long, hold in ((low + 0.02, 0.16, 1.03, {parent: 0.6, high: 0.4}), (low + LIES * (top - low), 0.16, 1.06, {parent: 0.8, high: 0.2}), (low + 0.76 * (top - low), -0.2, 0.72, {parent: 1.0})):
        if y > sections[-1][0] + 0.2:
            x = min(line.half(y, end) for end in (z - half * long, z + half * long)) + stands
            sections.append((y, x, min(x - 1.0, inner), half * long, hold))
    beside = ("east", "west") if out > 0 else ("west", "east")
    for one, two in zip(sections, sections[1:]):
        under = two[0] <= low + 0.05
        # Its outer side, what one sees of it from ahead and from behind, and, under the belly, its inner side: no light comes between a leg and the body.
        for face, ends, way in ((beside[0], ((1, -1), (1, 1)), (out, 0, 0)), ("north", ((0, -1), (1, -1)), (0, 0, -1)), ("south", ((1, 1), (0, 1)), (0, 0, 1)), (beside[1], ((0, 1), (0, -1)), (-out, 0, 0)))[:4 if under else 3]:
            who = [(two, *ends[1]), (one, *ends[1]), (one, *ends[0]), (two, *ends[0])]
            ps = [(out * (s[1] if side else s[2]), s[0], z + end * s[3]) for s, side, end in who]
            # Seen from outside, whichever side of the animal it is on.
            if np.cross(np.subtract(ps[2], ps[0]), np.subtract(ps[3], ps[1])) @ np.array(way) < 0:
                who, ps = who[::-1], ps[::-1]
            uv = mirrored_uv(b, place, face, [(side, end, s[0]) for s, side, end in who], out) if under else flank_uv(line, place, ps, beside[0])
            yield ps, uv, [s[4] for s, _, _ in who]


def mirrored_uv(b, place, face, who, out):
    """Above the top of a leg, its picture again, from its top down."""
    (fu, fv), (tw, th), (U, V) = unfolded(b)[face], face_size(b, face), place[b.name]
    _, u, _, _, _ = corners(b, face)
    along = {"east": lambda side, end: end, "west": lambda side, end: end}.get(face, lambda side, end: out * (1 if side else -1))
    way = u[2] if face in ("east", "west") else u[0]
    return [(U + fu + tw * (along(side, end) * way + 1) / 2, V + fv + min(max(FINE * (y - b.b[3]), 0.0), th)) for side, end, y in who]


def flank_uv(line, place, ps, face):
    """Where the places of a haunch are on the picture of the flank behind them."""
    box = line.box_at(float(np.mean([p[2] for p in ps])))
    U, V = place[box.name]
    fu, fv = unfolded(box)[face]
    tw, th = face_size(box, face)
    y0, y1, z0, z1 = box.b[2:]
    out = []
    for _, y, z in ps:
        low, top, *_ = line.section(z)
        share = (y - low) / (top - low)
        along = (z1 - z) / (z1 - z0) if face == "east" else (z - z0) / (z1 - z0)
        out.append((U + fu + min(max(along, 0.002), 0.998) * tw, V + fv + min(max(1 - share, 0.002), 0.998) * th))
    return out


def rounded(said):
    """Rounds the corners of what a painter said by whole units: a texel in a corner between two alike takes theirs."""
    out = [list(line) for line in said]
    high, wide = len(said) // FINE, len(said[0]) // FINE
    whole = [[len({said[FINE * r + i][FINE * c + j][0] for i in range(FINE) for j in range(FINE)}) == 1 for c in range(wide)] for r in range(high)]
    for r in range(1, high - 1):
        for c in range(1, wide - 1):
            if not (whole[r][c] and whole[r - 1][c] and whole[r + 1][c] and whole[r][c - 1] and whole[r][c + 1]):
                continue
            up, down, left, right = (said[FINE * y][FINE * x] for y, x in ((r - 1, c), (r + 1, c), (r, c - 1), (r, c + 1)))
            here = said[FINE * r][FINE * c][0]
            if here in PLAIN:
                continue
            for i, j, one, other, far, away in ((0, 0, up, left, down, right), (0, 1, up, right, down, left),
                                                (1, 0, down, left, up, right), (1, 1, down, right, up, left)):
                if one[0] == other[0] != here and one[0] not in PLAIN and (far[0] == here or away[0] == here):
                    out[FINE * r + i][FINE * c + j] = one
    return out


def spread_out(beast, boxes, place, joint):
    """The animal as one surface: what each box says of its texels (`beasts.py`), and how light each is by its place: darker
    towards its belly and where two boxes meet, each box as if it were round."""
    out = anatomy.Surface()
    out.keeps, out.hidden = [], []
    limbs = {limb[0].name for limb in beast.limbs}
    lids = {lid.name for lid, *_ in beast.lids}
    others = [(b.name, cube(b, joint[b.bone])) for b in boxes if b.name not in lids]
    trunk = [b for b in beast.boxes if b.bone in TRUNK]
    low, high = min(b.b[2] for b in trunk), max(b.b[3] for b in trunk)
    for b in boxes:
        U, V = place[b.name]
        if b.name in lids:
            continue
        # Where it hung before its ears and its hips had bones of their own.
        bone, root = getattr(b, "was", (b.bone, joint[b.bone]))
        part = anatomy.region(b.name, bone, b.name in limbs)
        middle, axes, half = cube(b, joint[b.bone])
        # A crown stands on a head that is carved lower than it is said: nothing of it is buried there, nor in the shade.
        near = [] if getattr(beast, "shaped", {}).get(b.name) == "crown" else others
        for f, (fu, fv) in unfolded(b).items():
            tw, th = face_size(b, f)
            o, u, v, gw, gh = corners(b, f)
            normal = np.array(blocky.FACES[f][0], float) @ axes
            at = lambda col, row: o + u * gw * (col + 0.5) / tw + v * gh * (row + 0.5) / th
            said = rounded([[b.paint(Texel(b, f, col, row, tw, th, at(col, row))) for col in range(tw)] for row in range(th)])
            small = covering.details(said, part)
            flow = anatomy.lies(part, normal, middle, np.array(root, float))
            cells = [(row, col) for row in range(th) for col in range(tw) if said[row][col][0] != "gone"]
            if not cells:
                continue
            points = np.array([turned(at(col, row), b, joint[b.bone]) for row, col in cells])
            out.hidden += list(covering.buried(points, normal, b.name, near))
            shut = covering.shut_in(points, normal, b.name, near)
            for (row, col), p, dark in zip(cells, points, shut):
                ramp, shade = said[row][col]
                up = min(max((p[1] - low) / (high - low), 0.0), 1.0)
                round_ = anatomy.roundness(part, axes @ (p - middle) / half, axes, normal)
                out.place.append(p), out.normal.append(normal), out.flow.append(flow)
                out.light.append(covering.TURNS * round_ + covering.TALL * (up - 0.5) - covering.SHUT * dark)
                out.region.append(part), out.box.append(b.name), out.pixel.append((U + fu + col, V + fv + row))
                out.ramp.append(ramp), out.shade.append(shade), out.drawn.append(ramp in anatomy.DRAWN)
                out.keeps.append(bool(small[row, col]) or ramp in anatomy.DRAWN or ramp in anatomy.KEPT)
                out.face.append(f), out.texel.append((row, col))
    out.keeps, out.hidden = np.array(out.keeps, bool), np.array(out.hidden, bool)
    covering.finish(out, beast)
    return out


def lidded(beast, place, skins):
    """Paints the eyelids, in each coat: as the face is above the eye, with the line of the lashes under it."""
    for lid, box, face, (top, left) in beast.lids:
        u, v = unfolded(lid)[face]
        x, y = place[lid.name][0] + u, place[lid.name][1] + v
        fu, fv = unfolded(box)[face]
        bx, by = place[box.name][0] + fu, place[box.name][1] + fv
        wide, high = face_size(lid, face)
        tw, th = face_size(box, face)
        for skin in skins.values():
            said = [[said_eye(box, face, c, r, tw, th) for c in range(tw)] for r in range(th)]
            around = [(c, r) for r in range(max(0, top - 3), min(th, top + high + 2)) for c in range(max(0, left - 2), min(tw, left + wide + 2))
                      if said[r][c] not in PLAIN and said[r][c] != "dark"]
            seen = [skin.getpixel((bx + c, by + r)) for c, r in around] or [skin.getpixel((bx, by))]
            usual = max(set(seen), key=seen.count)
            line = tuple(round(0.5 * c) for c in usual[:3]) + (255,)
            tw_, th_ = round(FINE * 2 * (lid.w + lid.d)), round(FINE * (lid.d + lid.h))
            for r in range(th_):
                for c in range(tw_):
                    skin.putpixel((place[lid.name][0] + c, place[lid.name][1] + r), usual)
            for c in range(wide):
                skin.putpixel((x + c, y + high - 1), line)


def said_eye(box, face, col, row, tw, th):
    """The colour its painter says of a texel of a face."""
    o, u, v, gw, gh = corners(box, face)
    return box.paint(Texel(box, face, col, row, tw, th, o + u * gw * (col + 0.5) / tw + v * gh * (row + 0.5) / th))[0]


def painted(box, face):
    """What the painter of a box says of each texel of a face."""
    tw, th = face_size(box, face)
    o, u, v, gw, gh = corners(box, face)
    return [[box.paint(Texel(box, face, c, r, tw, th, o + u * gw * (c + 0.5) / tw + v * gh * (r + 0.5) / th)) for c in range(tw)] for r in range(th)]


# ------------------------------------------------------------------ clips
def wave(length, fn, steps=16):
    return [(round(length * k / steps, 5), fn(2 * math.pi * k / steps)) for k in range(steps + 1)]


def clips(beast):
    """[(name, seconds, loops, tracks)], and the blocks a cycle of each gait goes."""
    g, names = beast.gait, {b for b, *_ in beast.bones}
    out, strides = [], {}
    if ways := own_ways(beast, wave):
        return [(name, length, True, tracks) for name, length, tracks in ways[0]], {"walk": 0.5, "run": 0.8}

    def leg_tracks(length, swing, run):
        tracks = {}
        for name, top, knee, back in beast.legs:
            for side in "rl":
                # A walk puts the feet down one after the other; a run throws the two pairs in turn.
                if g.get("hops"):
                    phase = 0.0 if not back else math.pi * 0.85
                elif g.get("biped"):
                    phase = 0.0 if side == "r" else math.pi
                elif run:
                    phase = (0.0 if side == "r" else 0.5) + (math.pi if back else 0.0)
                else:
                    phase = {("r", False): 0.0, ("l", False): math.pi, ("r", True): -math.pi / 2, ("l", True): math.pi / 2}[side, back]
                # The foot is on the ground while the leg goes back, lifted by its knee while it comes forward.
                turn = lambda a, p=phase: (swing * math.cos(a + p), 0, 0)
                lift = lambda a, p=phase, b=back: ((1 if b else -1) * -swing * 1.5 * max(0.0, -math.sin(a + p)), 0, 0)
                half = lambda a, l=lift: (l(a)[0] / 2, 0, 0)
                tracks[f"{name}_{side}"] = {"rotation": wave(length, turn)}
                tracks[f"{name}_low_{side}"] = {"rotation": wave(length, lift)}
                tracks[f"{name}_bend_{side}"] = {"rotation": wave(length, half)}
        return tracks

    def crab_tracks(length, swing):
        tracks = {}
        for k in range(3):
            for side, sign in (("r", 1), ("l", -1)):
                phase = math.pi * ((k + (side == "l")) % 2) + 0.3 * k
                tracks[f"step{k}_{side}"] = {"rotation": wave(length, lambda a, p=phase, s=sign: (0, swing * treads(a + p)[0], s * swing * 0.8 * treads(a + p)[1]), 30)}
        for side, sign in (("r", 1), ("l", -1)):
            tracks[f"arm_{side}"] = {"rotation": wave(length, lambda a, s=sign: (4 * math.sin(a), 5 * s, 0))}
        return tracks

    for clip, swing, length in (("walk", g["walk"], 0.9), ("run", g["run"], 0.5)):
        run = clip == "run"
        tracks = crab_tracks(length, swing) if g.get("crab") else leg_tracks(length, swing, run)
        bob, twice = g["bob"] * (2 if run else 1), 1 if run or g.get("hops") else 2
        if g.get("hops"):
            tracks["body"] = {"position": wave(length, lambda a: (0, 2 * bob * max(0.0, math.sin(a)), 0)),
                              "rotation": wave(length, lambda a: (8 * math.cos(a), 0, 0))}
        else:
            tracks["body"] = {"position": wave(length, lambda a: (0, bob * math.cos(twice * a), 0)),
                              "rotation": wave(length, lambda a: ((5 * math.sin(a) if run and not g.get("crab") else 0), 0, 0))}
        nod = "neck" if "neck" in names else "head"
        if nod in names:
            deep = 14 if g.get("biped") else 5
            tracks[nod] = {"rotation": wave(length, lambda a: ((-6 if run else 0) + deep * 0.5 * math.sin(twice * a), 0, 0))}
        if "tail" in names:
            tracks["tail"] = {"rotation": wave(length, lambda a: ((14 if run else 0), 7 * math.sin(a), 0))}
        out.append((clip, length, True, tracks))
        tall = beast.legs[0][1] if beast.legs else 4
        strides[clip] = round(4 * tall * math.sin(math.radians(swing)) / 16, 2)

    rest = {"body": {"position": wave(4.0, lambda a: (0, 0.12 * math.sin(2 * a), 0))}}
    if "head" in names:
        rest["head"] = {"rotation": [(0, (0, 0, 0)), (0.9, (0, 0, 0)), (1.3, (3, 16, 0)), (2.1, (3, 16, 0)), (2.5, (0, -10, 0)),
                                     (3.2, (0, -10, 0)), (3.6, (0, 0, 0)), (4.0, (0, 0, 0))]}
    if "tail" in names:
        rest["tail"] = {"rotation": wave(4.0, lambda a: (0, 10 * math.sin(2 * a) * max(0.0, math.sin(a)), 0))}
    if g.get("crab"):
        for side, sign in (("r", 1), ("l", -1)):
            rest[f"pinch_{side}"] = {"rotation": wave(4.0, lambda a, s=sign: (0, -s * 14 * max(0.0, math.sin(2 * a + s)), 0))}
    out.insert(0, ("idle", 4.0, True, rest))
    if g.get("flight"):
        out += flights(beast, wave)
    elif "wing_r" in names:
        flap = {}
        for side, sign in (("r", 1), ("l", -1)):
            flap[f"wing_{side}"] = {"rotation": wave(0.3, lambda a, s=sign: (0, 0, s * (55 + 45 * math.sin(a))))}
        flap["body"] = {"position": wave(0.3, lambda a: (0, -0.4 * math.sin(a), 0))}
        out.append(("fly", 0.3, True, flap))
    if g.get("swims") or g.get("floats") or g.get("frog"):
        out += legged_swims(beast, wave)
    return out, strides


# How far below level a neck goes, and the face from where it looks at rest, in degrees: past these an animal folds under itself.
STOOPS, DIPS = 58, 42


def reach_down(beast, joint, face, lowered=0.0, slides=0.0, near=0.8, leans=0.0):
    """How the lowest of the head comes within `near` of the ground when the body is `lowered` and `leans` forward: the turn
    of the neck, the turn of the head on it, both in degrees, and how far the neck slides down. The neck slides `slides` of
    it before it turns; it turns no farther than `STOOPS` below level, the face no farther than `face`, and what is left
    comes from its base, that goes down the chest and never out of it."""
    names = {b for b, *_ in beast.bones}
    nod = "neck" if "neck" in names else "head"
    held = [b for b in beast.boxes if b.bone == "head" and not b.name.startswith(("ear", "horn", "beam", "tine", "branch", "crown", "tusk", "beard", "comb"))]
    points = [turned((x, y, z), b, joint[b.bone]) for b in held for x in b.b[0:2] for y in b.b[2:4] for z in b.b[4:6]]
    root, top, hips = joint[nod], joint["head"], joint["body"]

    def tip(y, z, deg):
        c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
        return y * c - z * s

    # A neck that rises has farther to go than one that is level.
    rises = math.degrees(math.atan2(top[1] - root[1], root[2] - top[2])) if nod == "neck" else 0.0
    most = face if nod == "head" else min(0.0, beast.gait.get("bows", -STOOPS - rises))

    def lowest(neck, down):
        head = max(neck, face)
        foot = tip(top[1] - root[1], top[2] - root[2], neck - leans)
        low = min(tip(p[1] - top[1], p[2] - top[2], head - leans) for p in points)
        return hips[1] + tip(root[1] - hips[1], root[2] - hips[2], -leans) + foot + low - down - lowered
    chest = min(b.b[2] for b in beast.boxes if b.bone in TRUNK and b.b[4] < root[2] + 3)
    # The head of a bird has no neck to hide how far it goes.
    room = min(3.0 if leans else 99.0, max(0.0, root[1] - chest - 2))
    slide = 0.0
    while slide < min(slides, room) and lowest(0.0, slide) > near:
        slide += 0.1
    neck = 0.0
    while neck > most and lowest(neck, slide) > near:
        neck -= 1.0
    while slide < room and lowest(neck, slide) > near:
        slide += 0.1
    return nod, neck, max(neck, face) - neck, slide


def acts(beast, joint):
    """What it does where it stands: `graze`, its mouth at the ground; `nibble`, at a hand; `fond`, its head leant; `refuse`, its head shaken; `lie`, its legs under it; `sleep`."""
    names = {b for b, *_ in beast.bones}
    if ways := own_ways(beast, wave):
        return ways[1]
    still = lambda turn, length=4.0: [(0, turn), (length, turn)]
    if beast.gait.get("crab"):
        eats, low = {}, {"body": {"position": wave(4.0, lambda a: (0, -1.6 + 0.08 * math.sin(a), 0))}}
        for side, sign in (("r", 1), ("l", -1)):
            # One claw after the other goes to the mouth.
            eats[f"arm_{side}"] = {"rotation": wave(1.6, lambda a, s=sign: (-10 + 14 * max(0.0, math.sin(a + (s < 0) * math.pi)),
                                                                            s * (12 + 30 * max(0.0, math.sin(a + (s < 0) * math.pi))), 0))}
            low[f"arm_{side}"] = {"rotation": still((6, sign * 26, 0))}
            for k in range(3):
                low[f"step{k}_{side}"] = {"rotation": still((0, 0, sign * 20))}
        return [("graze", 1.6, True, eats), ("lie", 4.0, True, low), ("sleep", 4.0, True, low)]

    bird = beast.gait.get("biped")
    # A bird tips over its legs to peck.
    leans = 24 if bird else 0
    nod, down, up, slide = reach_down(beast, joint, beast.gait.get("dips", -DIPS), leans=leans)
    if bird:
        # Down and up again, then a look: it begins and ends upright, or the loop would jolt.
        dip = lambda a: 0.5 - 0.5 * math.cos(2 * a) if a < math.pi else 0.0
        eats = {nod: {"rotation": wave(1.4, lambda a: (down * dip(a), 0, 0), 24), "position": wave(1.4, lambda a: (0, -slide * dip(a), 0), 24)},
                "body": {"rotation": wave(1.4, lambda a: (-leans * dip(a), 0, 0), 24)}}
        # The legs stay upright under a body that tips.
        for name, *_ in beast.legs:
            for side in "rl":
                eats[f"{name}_{side}"] = {"rotation": wave(1.4, lambda a: (leans * dip(a), 0, 0), 24)}
        graze = ("graze", 1.4, True, eats)
    else:
        # It chews, and moves along its tuft.
        eats = {nod: {"rotation": wave(3.0, lambda a: (down + 2.0 * math.sin(3 * a), 7 * math.sin(a), 0), 36), "position": still((0, -slide, 0), 3.0)}}
        if nod == "neck":
            eats["head"] = {"rotation": wave(3.0, lambda a: (up + 3 * math.sin(3 * a), 0, 0), 36)}
        if "tail" in names:
            eats["tail"] = {"rotation": wave(3.0, lambda a: (0, 14 * math.sin(2 * a), 0))}
        graze = ("graze", 3.0, True, eats)
    nibble = nibbles(beast, nod)
    # Its head up, leant to one side and then to the other.
    fond = ("fond", 1.6, True, {"head": {"rotation": wave(1.6, lambda a: (9 + 2 * math.sin(2 * a), 0, 9 * math.sin(a)), 24)}})
    # It shakes its head, twice.
    refuse = ("refuse", 0.9, True, {"head": {"rotation": wave(0.9, lambda a: (-4 * math.sin(a / 2), 20 * math.sin(2 * a) * math.sin(a / 2), 0), 24)}})

    # Down until its belly is on the ground, its legs folded under it.
    low = min(b.b[2] for b in beast.boxes if b.bone in TRUNK) - 0.1
    legs = {}
    for name, top, _, back in beast.legs:
        for side, sign in (("r", 1), ("l", -1)):
            legs[f"{name}_{side}"] = {"rotation": still((86, 0, 0 if bird else sign * 12))}
            # One that digs has its front claws before it, on the ground.
            fold = -88 if beast.gait.get("digs") and not back else -164
            legs[f"{name}_low_{side}"] = {"rotation": still((fold, 0, 0))}
            legs[f"{name}_bend_{side}"] = {"rotation": still((fold / 2, 0, 0))}
    breath = lambda deep: {"position": wave(4.0, lambda a: (0, -low + deep * math.sin(a), 0))}
    lies = {"body": breath(0.10), **legs}
    if nod in names:
        lies[nod] = {"rotation": [(0, (0, 0, 0)), (1.2, (0, 0, 0)), (1.7, (4, 14, 0)), (2.8, (4, 14, 0)), (3.3, (0, 0, 0)), (4.0, (0, 0, 0))]}
    _, down, up, slide = reach_down(beast, joint, -14, low, 2.5)
    sleeps = {"body": breath(0.18), **legs}
    # Its head on the ground, turned to its flank.
    sleeps[nod] = {"rotation": still((down, 0 if bird else 16 if nod == "neck" else 8, 0)), "position": still((0, -slide, 0))}
    if nod == "neck":
        sleeps["head"] = {"rotation": still((up, 10, 0))}
    own = []
    if deg := beast.gait.get("rears"):
        own.append(("rear", 4.0, True, rears(beast, joint, nod, deg)))
        if beast.gait.get("squirrel"):
            own += squirrel_ways(beast, wave, nod, own[0][3], sleeps)
    if beast.gait.get("curls"):
        # Its head and its legs in: only its back is left.
        ball = {"body": breath(0.06), nod: {"rotation": still((-14, 0, 0)), "position": still((0, 0.7, 3.9))}, **legs}
        own.append(("curl", 4.0, True, ball))
    if beast.gait.get("flight"):
        ways = {name: (length, tracks) for name, length, _, tracks in (graze, nibble, fond, refuse, ("lie", 4.0, True, lies), ("sleep", 4.0, True, sleeps))}
        return [(name, length, True, tracks) for name, (length, tracks) in {**ways, **perched(beast, wave)}.items()]
    return [graze, nibble, fond, refuse, ("lie", 4.0, True, lies), ("sleep", 4.0, True, sleeps), *own, *blows(beast, nod), *getattr(beast, "more", lambda *_: [])(beast, wave)]


def nibbles(beast, nod):
    """It eats from a hand: its muzzle held out, up for one that is small, and small bites."""
    small = max(b.b[3] for b in beast.boxes if b.bone in TRUNK) < 13
    if beast.gait.get("biped"):
        # Two quick pecks, and a look.
        peck = lambda a: max(0.0, math.sin(3 * a)) if a < 4 * math.pi / 3 else 0.0
        return ("nibble", 1.4, True, {nod: {"rotation": wave(1.4, lambda a: (8 - 30 * peck(a), 0, 0), 24)}})
    reach, face = (6, 10) if small else (-16, -8)
    bites = lambda a: 4 * math.sin(4 * a)
    if nod == "head":
        return ("nibble", 2.0, True, {nod: {"rotation": wave(2.0, lambda a: (face + bites(a), 3 * math.sin(a), 0), 32)}})
    return ("nibble", 2.0, True, {nod: {"rotation": wave(2.0, lambda a: (reach + math.sin(a), 0, 0), 32)},
                                  "head": {"rotation": wave(2.0, lambda a: (face - reach + bites(a), 3 * math.sin(a), 0), 32)}})


def rears(beast, joint, nod, deg):
    """It stands up on its hind legs, `deg` degrees from the ground, its hind feet where they were, and looks around."""
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    root = joint["body"]
    down = lambda y, z: (y - root[1]) * c - (z - root[2]) * s
    along = lambda y, z: (y - root[1]) * s + (z - root[2]) * c
    hip = next(joint[f"{name}_r"] for name, _, _, back in beast.legs if back)
    # Its hips stay as high as they are, unless its rump would go into the ground.
    low = min(down(y, z) for b in beast.boxes if b.bone in TRUNK for y in b.b[2:4] for z in b.b[4:6])
    up = max(hip[1] - root[1] - down(hip[1], hip[2]), 0.1 - root[1] - low)
    back = hip[2] - root[2] - along(hip[1], hip[2])
    out = {"body": {"rotation": wave(4.0, lambda a: (deg + 1.5 * math.sin(a), 0, 0)), "position": [(0, (0, up, back)), (4.0, (0, up, back))]},
           nod: {"rotation": [(0, (-0.8 * deg, 0, 0)), (0.8, (-0.8 * deg, 18, 0)), (1.9, (-0.8 * deg, 18, 0)), (2.5, (-0.8 * deg, -16, 0)),
                              (3.5, (-0.8 * deg, -16, 0)), (4.0, (-0.8 * deg, 0, 0))]}}
    for name, _, _, behind in beast.legs:
        for side in "rl":
            turn = -deg if behind else -0.35 * deg
            out[f"{name}_{side}"] = {"rotation": wave(4.0, lambda a, t=turn, b=behind: (t - 1.5 * math.sin(a) * b, 0, 0))}
            if not behind:
                out[f"{name}_low_{side}"] = {"rotation": [(0, (-46, 0, 0)), (4.0, (-46, 0, 0))]}
                out[f"{name}_bend_{side}"] = {"rotation": [(0, (-23, 0, 0)), (4.0, (-23, 0, 0))]}
    if "tail" in {b for b, *_ in beast.bones}:
        out["tail"] = {"rotation": [(0, (-0.9 * deg, 0, 0)), (4.0, (-0.9 * deg, 0, 0))]}
    return out


def cube(b, joint):
    """A box as it stands: its middle, its three directions and half its size along each."""
    x0, x1, y0, y1, z0, z1 = b.b
    middle = turned([(x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2], b, joint)
    axes = np.array([turned(np.array([(x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2]) + e, b, joint) - middle for e in np.eye(3)])
    return middle, axes, np.array([x1 - x0, y1 - y0, z1 - z0]) / 2 + b.grow


def gap(a, b):
    """How far apart two boxes are, below 0 when they go into each other (separating axes)."""
    (ma, xa, ha), (mb, xb, hb) = a, b
    lines = list(xa) + list(xb) + [np.cross(u, v) for u in xa for v in xb]
    far = -np.inf
    for n in lines:
        size = np.linalg.norm(n)
        if size > 1e-6:
            n = n / size
            far = max(far, abs((mb - ma) @ n) - np.abs(xa @ n) @ ha - np.abs(xb @ n) @ hb)
    return far


def check(beast, boxes, joint):
    """No box floats, and no two faces that look the same way lie in one place: the card would draw either."""
    cubes = {b.name: cube(b, joint[b.bone]) for b in boxes}
    reached, left = {boxes[0].name}, {b.name for b in boxes[1:]}
    while near := {n for n in left if any(gap(cubes[n], cubes[r]) < 0.05 for r in reached)}:
        reached, left = reached | near, left - near
    problems = [f"{n} floats" for n in sorted(left)]
    flat = [b for b in boxes if b.tilt == (0, 0, 0)]
    for i, a in enumerate(flat):
        for b in flat[i + 1:]:
            if a.bone in beast.blinks and b.bone in beast.blinks:
                continue   # lids are of one colour, and inside the head
            (ma, _, ha), (mb, _, hb) = cubes[a.name], cubes[b.name]
            for axis in range(3):
                shared = [min(ma[k] + ha[k], mb[k] + hb[k]) - max(ma[k] - ha[k], mb[k] - hb[k]) for k in range(3) if k != axis]
                for way in (1, -1):
                    if min(shared) > 0.05 and abs(ma[axis] + way * ha[axis] - mb[axis] - way * hb[axis]) < 0.02:
                        problems.append(f"{a.name} and {b.name} show in the same place ({'+-'[way < 0]}{'xyz'[axis]})")
    assert not problems, f"{beast.name}: " + "; ".join(problems)


def build(beast, drawn_on=None):
    """(its models, its pictures, by coat; how far its gaits go; its surface). `drawn_on(surface, picture)`: what to mark on its pictures, to look at."""
    limbs = [l[0] for l in beast.limbs]
    boxes = beast.boxes + limbs
    order = sorted(boxes, key=lambda b: (-(b.d + b.h), -2 * (b.w + b.d), b.name))
    width = FINE * (64 if sum(2 * (b.w + b.d) * (b.d + b.h) for b in boxes) < 3000 else 128)
    place, x, y, row = {}, 0, 0, 0
    for b in order:
        w, h = round(FINE * 2 * (b.w + b.d)), round(FINE * (b.d + b.h))
        assert w <= width, b.name
        if x + w > width:
            x, y, row = 0, y + row, 0
        place[b.name] = (x, y)
        x, row = x + w, max(row, h)
    size = (width, 2 ** math.ceil(math.log2(y + row)))
    joint = {b: np.array(p, float) for b, _, p in beast.bones}
    check(beast, boxes, joint)
    meshes = [(b.name, b.bone, [([list(np.array(p) - joint[b.bone]) for p in ps], uv, None, n) for ps, uv, _, n in quads(b, place, joint[b.bone])])
              for b in beast.boxes]
    foot = {p: (b, at[1]) for b, p, at in beast.bones if b in beast.feet}
    above = {bone: parent for bone, parent, _ in beast.bones}
    skinned = []
    for limb in beast.limbs:
        b, high, bend, low, _ = limb
        # Where it goes into the body, it is held by what it hangs from too.
        skinned.append((b.name, [high, bend, low, foot[low][0]] + [above[high]] * bool(b.line), limb_quads(limb, place, foot[low], above[high])))
    names = [b for b, *_ in beast.bones] + [b.name for b in boxes]
    assert len(names) == len(set(names)), sorted(n for n in names if names.count(n) > 1)
    beast.moves = moves(beast, joint)
    surface = spread_out(beast, boxes, place, joint)
    skins = {coat: covering.colours(surface, {**beast.ramps, **ramps}, Image.new("RGBA", size, (0, 0, 0, 0)))
             for coat, ramps in {"": {}, **(getattr(beast, "coats", None) or COATS.get(beast.name, {}))}.items()}
    lidded(beast, place, skins)
    for skin in skins.values() if drawn_on else ():
        drawn_on(surface, skin)
    made, strides = beast.moves.clips, beast.moves.strides
    return {coat: glb_bytes(beast.bones, meshes, skinned, skin, made, set()) for coat, skin in skins.items()}, skins, strides, surface


@dataclass
class Moves:
    """All that an animal does: its clips, as `glb_bytes` takes them, how far each gait goes, what it does now and then, and its gaits."""
    clips: list
    strides: dict
    fidgets: dict
    gaits: dict

    @property
    def leaps(self):
        """Whether it has the clips of a leap (`animation/leaps.py`)."""
        return any(name == "jump_start" for name, *_ in self.clips)


def move(beast):
    """How it moves, without its coat being painted."""
    beast.moves = moves(beast, {name: np.array(at, float) for name, _, at in beast.bones})


def moves(beast, joint):
    before, strides = clips(beast)
    # What an animal has of its own comes before what every one does.
    before += [act for act in acts(beast, joint) if act[0] not in {name for name, *_ in before}]
    down = reach_down(beast, joint, beast.gait.get("dips", -DIPS)) if any(b == "head" for b, *_ in beast.bones) else None
    made, own, fidgets, used = motion.lively(beast, down, before)
    rig, out = skeleton.Rig(beast), []
    for name, length, loops, tracks in made:
        rests = name in ("lie", "sleep", "curl")
        # A bird that perches rests on its feet, its body let down between its knees.
        perches = rests and bool(beast.gait.get("flight")) and not beast.gait["flight"].get("hangs")
        if perches and used:
            tracks = clearance.perched(rig, tracks, length, name == "sleep")
        if (name in STANDS or perches) and used:
            tracks = motion.planted(rig, tracks, length, STANDS.get(name, ()))
        if rests and not perches and used and not beast.gait.get("frog"):
            tracks = motion.settled(rig, tracks, length, name == "sleep", next((t for n, _, _, t in made if n == "idle"), None))
        if (not used or beast.gait.get("frog")) and name not in used and not beast.gait.get("digs") and name not in ("hide", "fly", "swim", "tread", "dabble", "climb", "cling", "drum", "hang", "glide"):
            tracks = clearance.over(rig, tracks, length)
        if used and name in ("rear", "paw", "stretch", "sniff", "graze", "maul", "stomp", "volley", "flick") or name == "idle":
            tracks = clearance.tails(rig, tracks, length)
            if name in ("graze", "sniff", "volley", "maul"):
                tracks = clearance.heads(rig, tracks, length)
        if (beast.gait.get("spider") or beast.gait.get("turtle")) and name in ("idle", "walk", "run", "graze"):
            tracks = clearance.lowered(rig, tracks, length)
        if name == "sleep":
            tracks = {**tracks, **{b: {"position": [(0, at), (length, at)]} for b, at in beast.blinks.items()}}
        out.append((name, length, loops, motion.written(beast, tracks)))
    return Moves(out, {**strides, **own}, fidgets, used)




def shot(path, clip, t, yaw, size, dist, text="", pitch=10, target=None):
    model = play.Model(path)
    drawn = model.drawn(model.places(clip, t))
    P = drawn["P"].reshape(-1, 3)
    middle = target or (0, (P[:, 1].min() + P[:, 1].max()) / 2, (P[:, 2].min() + P[:, 2].max()) / 2)
    return R.label(R.render(drawn, *size, yaw=yaw, pitch=pitch, dist=dist, target=middle, bg=(150, 172, 150), ss=2,
                            light=(0.5, 0.75, -0.6)), text)


def every_beast():
    all_ = all_beasts() + all_families() + all_wilds() + all_litters() + all_fliers() + all_waters() + all_climbers() + all_shorn() + all_monsters() + all_packed()
    return [sculpt.carved(skeleton.articulated(beast, Box, painted, FINE)) for beast in all_]


def folder(beast):
    """Where the model of an animal goes."""
    if beast.name in WAITING:
        return SHEETS
    pack = getattr(beast, "pack", None)
    return os.path.join(REPO, "content", pack, "assets", "models", "creatures") if pack else OUT


def write(beast, glbs, skins, where=None):
    """Its model, and the picture of each of its other coats, in its pack or in `where`; the path of the model."""
    where = where or folder(beast)
    os.makedirs(where, exist_ok=True)
    path = os.path.join(where, f"{beast.name}.glb")
    blocky.write_if_changed(path, glbs[""])
    for coat, skin in skins.items():
        if coat:
            bytes_ = io.BytesIO()
            skin.save(bytes_, "PNG", optimize=True)
            blocky.write_if_changed(os.path.join(where, f"{beast.name}_{coat}.png"), bytes_.getvalue())
    return path


def made(name):
    """One animal for the sheets: what to print, its line, that of its clips and that of its coats."""
    beast = next(b for b in every_beast() if b.name == name)
    try:
        glbs, skins, strides, _ = build(beast)
    except AssertionError as problem:
        return str(problem), None, None, None
    path, glb = write(beast, glbs, skins, SHEETS), glbs[""]
    worn = [path]
    for coat in skins:
        if coat:
            # Only to be drawn on the sheet: the game lays the picture on the one model.
            worn.append(os.path.join(SHEETS, f"{name}_{coat}.glb"))
            blocky.write_if_changed(worn[-1], glbs[coat])
    tall = max(b.b[3] for b in beast.boxes)
    long = max(b.b[5] for b in beast.boxes) - min(b.b[4] for b in beast.boxes)
    dist = max(tall, long) * 3.4 + 12
    line = R.row([shot(path, None, 0, yaw, (250, 230), dist, f"{name} {tall / 16:.1f} b" if yaw == 38 else "") for yaw in (38, 90, 0)])
    length = {c: play.Model(path).clips[c][0] for c in ("walk", "run")}
    moves = R.row([shot(path, c, length[c] * k / 4, 90, (170, 150), dist, f"{name} {c}" if k == 0 else "")
                   for c in ("walk", "run") for k in range(4)]
                  # At 0.35 s, the beak of a bird that pecks is at the ground.
                  + [shot(path, c, 0.35, yaw, (170, 150), dist, f"{name} {c}" if yaw == 90 else "") for c in ("graze", "lie", "sleep") for yaw in (90, 35)])
    coats = R.row([shot(one, None, 0, 38, (250, 200), dist, os.path.basename(one)[:-4]) for one in worn])
    return f"{name}: {len(glb) // 1024} KiB, {tall / 16:.2f} blocks tall, {long / 16:.2f} long, strides {strides}", line, moves, coats


def main():
    os.makedirs(SHEETS, exist_ok=True)
    only = [name for name in sys.argv[1:] if not name.startswith("--")]
    names = [b.name for b in every_beast()]
    with ProcessPoolExecutor(6) as pool:
        told, lines, moves, coats = zip(*pool.map(made, [name for name in names if not only or name in only]))
    print("\n".join(told))
    assert all(lines), "an animal is not as it must be"
    if only:
        return
    half = (len(lines) + 1) // 2
    R.row([R.column(lines[:half]), R.column(lines[half:])]).save(os.path.join(SHEETS, "creatures.png"))
    R.column(moves).save(os.path.join(SHEETS, "moves.png"))
    R.column(coats).save(os.path.join(SHEETS, "coats.png"))
    print(os.path.join(SHEETS, "creatures.png"))


if __name__ == "__main__":
    main()
