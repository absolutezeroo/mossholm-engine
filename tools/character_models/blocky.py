"""Builds the blocky player character of ADR 0043 (plan `docs/specs/characters.md`, step CH2).

Outputs (under <repo>/content/mossholm_survival/):
  player/characters/player.ron                 shapes, channels, fixed ramps, palettes, categories, layers, defaults
  assets/animations/player.ron          the clip of each movement, the gaits' strides, when the arm touches
  assets/skins/slim/<category>/<name>.png      skin layers, encoded: R shade, G channel code, B 0, A coverage
  assets/models/player/slim.bbmodel            the boxes on the bones, UVs on the skin layout, the default look
  assets/models/player/slim.glb                the same for the game, each limb one mesh that bends
and, for review only (git-ignored), target/character_models/:
  looks/<look>.bbmodel                  assembled looks with their composited skin
  looks.png                             contact sheet: looks from the front, at 3/4 and from the back

Units are texels at 16 per block (1 texel = 1 Blockbench unit). The character faces -Z, its right
side is +X, feet at y = 0. Every box face has a fixed rectangle in one skin layout (a box unfolded
as top and bottom above east, north, west and south), so every layer of the shape paints the same
texels. Overlay boxes are inflated; their texture keeps the size of the box before inflation.

Usage: python tools/character_models/blocky.py
"""
import base64, io, json, math, os, sys, uuid
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
PACK = os.path.join(REPO, "content", "mossholm_survival")
SCRATCH = os.path.join(REPO, "target", "character_models")
sys.path.insert(0, HERE)  # -I drops the script dir
import render as R  # noqa: E402
import clips  # noqa: E402
import gait  # noqa: E402
from gltf import glb_bytes, quat, read_glb  # noqa: E402

NS = uuid.UUID("5b0e2f7c-43a1-4f0e-9d2b-000000000043")
uid = lambda s: str(uuid.uuid5(NS, s))
hx = lambda c: tuple(int(c[i:i + 2], 16) for i in (1, 3, 5))
to_hex = lambda c: "#%02x%02x%02x" % c
RAMP_LEN = 8
BASE_INDEX = 4  # a ramp's base colour, where a shade of 0.5 lands

# ------------------------------------------------------------------ skeleton (texels)
# A humanoid's: what motion capture moves, less what a body of boxes has no use for (fingers, toes, a neck
# of its own). `hips` carries the trunk and the legs; `root` stays on the ground between the feet.
BONES = [("root", None, (0, 0, 0)), ("hips", "root", (0, 11, 0)), ("body", "hips", (0, 11, 0)),
         ("chest", "body", (0, 15.5, 0)), ("head", "chest", (0, 21, 0)),
         ("head_slot", "head", (0, 29, 0)), ("back_slot", "chest", (0, 19, 2)), ("hair_tail", "head", (0, 27, 4))]
for s, x in (("r", 1), ("l", -1)):
    BONES += [(f"shoulder_{s}", "chest", (1.5 * x, 19.5, 0)), (f"arm_{s}", f"shoulder_{s}", (5.5 * x, 20, 0)),
              (f"forearm_{s}", f"arm_{s}", (5.5 * x, 16.5, 0)), (f"hand_{s}", f"forearm_{s}", (5.5 * x, 13, 0)),
              (f"item_{s}", f"hand_{s}", (5.5 * x, 11.5, -0.5)),
              (f"leg_{s}", "hips", (2 * x, 11, 0)), (f"shin_{s}", f"leg_{s}", (2 * x, 5.5, 0)),
              (f"foot_{s}", f"shin_{s}", (2 * x, 2, 0))]
CLIP_BONES = ["root", "hips", "body", "chest", "head"] + [
    f"{bone}_{s}" for s in "rl" for bone in ("shoulder", "arm", "forearm", "hand", "leg", "shin", "foot")]
clips.complete(clips.ANIMS, CLIP_BONES)
SECONDARY = ["hair_tail"]
ATTACH = ["head_slot", "back_slot", "item_r", "item_l"]
PIVOT = {b: p for b, _, p in BONES}
PARENT = {b: p for b, p, _ in BONES}
# What bends in one piece (ADR 0043): the boxes from the top down, the bones that hold its top and its
# bottom edge, and the joints between them. At a joint `<below>_mid`, which the game turns by half of what
# the bone below turns (`character/animation.rs`), holds the edge the two parts share.
CHAINS = [("torso", ["torso"], "chest", ["chest"], "hips")]
CHAINS += [(f"{name}_{s}", [f"{b}_{s}" for b in bxs], f"{top}_{s}", [f"{j}_{s}" for j in joints], f"{joints[-1]}_{s}")
           for s in "rl" for name, bxs, top, joints in
           (("arm_limb", ("upper_arm", "lower_arm"), "arm", ("forearm", "hand")),
            ("leg_limb", ("thigh", "calf"), "leg", ("shin", "foot")))]
MID = "_mid"
MIDS = [(j + MID, PARENT[j], PIVOT[j]) for _, _, _, joints, _ in CHAINS for j in joints]

# ------------------------------------------------------------------ boxes
# name, bone, (x0, x1, y0, y1, z0, z1), geometry inset (overlap cores) or overlay inflation
FACES = {  # normal, u, v, origin corner of the texture's top-left
    "north": ((0, 0, -1), (-1, 0, 0), (0, -1, 0), ("x1", "y1", "z0")),
    "south": ((0, 0, 1), (1, 0, 0), (0, -1, 0), ("x0", "y1", "z1")),
    "east": ((1, 0, 0), (0, 0, -1), (0, -1, 0), ("x1", "y1", "z1")),
    "west": ((-1, 0, 0), (0, 0, 1), (0, -1, 0), ("x0", "y1", "z0")),
    "up": ((0, 1, 0), (1, 0, 0), (0, 0, 1), ("x0", "y1", "z0")),
    "down": ((0, -1, 0), (1, 0, 0), (0, 0, -1), ("x0", "y0", "z1")),
}


class Box:
    def __init__(self, name, bone, kind, b, grow=0.0, overlay=False):
        self.name, self.bone, self.kind, self.grow, self.overlay = name, bone, kind, grow, overlay
        self.b = dict(zip(("x0", "x1", "y0", "y1", "z0", "z1"), b))
        self.w, self.h, self.d = (round(b[1] - b[0]), round(b[3] - b[2]), round(b[5] - b[4]))

    def geometry(self):
        g, b = self.grow, self.b
        return {"x0": b["x0"] - g, "x1": b["x1"] + g, "y0": b["y0"] - g, "y1": b["y1"] + g,
                "z0": b["z0"] - g, "z1": b["z1"] + g}

    def face_size(self, f):
        return {"north": (self.w, self.h), "south": (self.w, self.h), "east": (self.d, self.h),
                "west": (self.d, self.h), "up": (self.w, self.d), "down": (self.w, self.d)}[f]

    def unfolded(self):
        """Face -> (u, v) of its rectangle inside the box's region (2(w+d) x (d+h))."""
        w, h, d = self.w, self.h, self.d
        return {"up": (d, 0), "down": (d + w, 0), "east": (0, d), "north": (d, d), "west": (d + w, d),
                "south": (2 * d + w, d)}

    def region(self):
        return 2 * (self.w + self.d), self.d + self.h


def boxes():
    out = []

    def add(name, bone, kind, b, grow=0.0, overlay=False, mirror=False):
        out.append(Box(name, bone, kind, b, grow, overlay))
        if mirror:
            x0, x1, y0, y1, z0, z1 = b
            out.append(Box(name[:-2] + "_l", bone[:-2] + "_l", kind, (-x1, -x0, y0, y1, z0, z1), grow, overlay))

    add("face", "head", "head", (-4, 4, 21, 29, -4, 4))  # named apart from its bone
    add("torso", "body", "torso", (-4, 4, 11, 21, -2, 2))
    add("upper_arm_r", "arm_r", "upper_arm", (4, 7, 16, 21, -2, 2), mirror=True)
    add("lower_arm_r", "forearm_r", "lower_arm", (4, 7, 11, 17, -2, 2), mirror=True)  # one row more than shows
    add("thigh_r", "leg_r", "thigh", (0, 4, 5, 11, -2, 2), mirror=True)
    add("calf_r", "shin_r", "shin", (0, 4, 0, 6, -2, 2), mirror=True)
    add("head_overlay", "head", "head", (-4, 4, 21, 29, -4, 4), grow=0.5, overlay=True)
    add("torso_overlay", "body", "torso", (-4, 4, 11, 21, -2, 2), grow=0.25, overlay=True)
    add("upper_arm_overlay_r", "arm_r", "upper_arm", (4, 7, 16, 21, -2, 2), grow=0.25, overlay=True, mirror=True)
    add("lower_arm_overlay_r", "forearm_r", "lower_arm", (4, 7, 11, 17, -2, 2), grow=0.25, overlay=True, mirror=True)
    add("thigh_overlay_r", "leg_r", "thigh", (0, 4, 5, 11, -2, 2), grow=0.25, overlay=True, mirror=True)
    add("calf_overlay_r", "shin_r", "shin", (0, 4, 0, 6, -2, 2), grow=0.25, overlay=True, mirror=True)
    return out


SIDES = ("east", "north", "west", "south")


def chains(bxs):
    """[(mesh name, its boxes from the top down, top bone, joints, bottom bone)], the overlays' too."""
    named = {b.name: b for b in bxs}
    out = []
    for overlay in (False, True):
        for name, parts, top, joints, bottom in CHAINS:
            over = (lambda n: n[:-2] + "_overlay" + n[-2:] if n[-2:] in ("_r", "_l") else n + "_overlay") if overlay else str
            out.append((over(name), [named[over(p)] for p in parts], top, joints, bottom))
    return out


def rigid_boxes(bxs):
    bent = {b.name for _, parts, *_ in chains(bxs) for b in parts}
    return [b for b in bxs if b.name not in bent]


def layout(bxs, width=128):
    """Shelf packing of the boxes' regions, tallest first, in a fixed order: the layout every
    layer is painted on. Returns ({box name: (u, v)}, (width, height))."""
    order = sorted(bxs, key=lambda b: (-b.region()[1], -b.region()[0], b.name))
    place, x, y, row = {}, 0, 0, 0
    for b in order:
        w, h = b.region()
        if x + w > width:
            x, y, row = 0, y + row, 0
        place[b.name] = (x, y)
        x += w
        row = max(row, h)
    height = 1
    while height < y + row:
        height *= 2
    return place, (width, height)


# ------------------------------------------------------------------ colours
def hsv(c):
    r, g, b = [x / 255 for x in c]
    mx, mn = max(r, g, b), min(r, g, b)
    d = mx - mn
    h = 0 if d == 0 else (((g - b) / d) % 6 if mx == r else (b - r) / d + 2 if mx == g else (r - g) / d + 4) * 60
    return h, (0 if mx == 0 else d / mx), mx


def rgb(h, s, v):
    h %= 360
    c = v * s
    x = c * (1 - abs((h / 60) % 2 - 1))
    m = v - c
    r, g, b = [(c, x, 0), (x, c, 0), (0, c, x), (0, x, c), (x, 0, c), (c, 0, x)][int(h // 60) % 6]
    return tuple(int(round((q + m) * 255)) for q in (r, g, b))


def toward(h, target, k):
    return h + (((target - h + 180) % 360) - 180) * k


def ramp(base, lo=0.5, hi=1.28):
    """RAMP_LEN colours, the base at BASE_INDEX: shadows cooler and a little more saturated,
    lights warmer and a little desaturated (the approved soft painting)."""
    h, s, v = hsv(hx(base))
    out = []
    for i in range(RAMP_LEN):
        if i <= BASE_INDEX:
            k = (BASE_INDEX - i) / BASE_INDEX
            vv, hh, ss = v * (1 - (1 - lo) * k), toward(h, 255, 0.2 * k), min(1, s * (1 + 0.15 * k))
        else:
            k = (i - BASE_INDEX) / (RAMP_LEN - 1 - BASE_INDEX)
            vv, hh, ss = min(v * (1 + (hi - 1) * k), 0.92), toward(h, 50, 0.1 * k), s * (1 - 0.22 * k)
        out.append(rgb(hh, ss, max(vv, 0.08)))
    return out


CHANNELS = ["skin", "hair", "eyes", "cloth_a", "cloth_b", "leather", "accent"]
PALETTES = {
    "skin": ["#e2b294", "#f0c8ae", "#c98e62", "#a96f47", "#7d4f32", "#5a3825"],
    "hair": ["#6b4428", "#2a1e18", "#8a5a32", "#c89a5a", "#d8c088", "#9a3a22", "#b6bce0", "#6e6e6e"],
    "eyes": ["#4f8a5a", "#3f6f8f", "#5a4030", "#4a6ad0", "#7a5aa0", "#3a3a3a"],
    "cloth_a": ["#d7cdb5", "#5f7d5c", "#7a3b32", "#3e5a7a", "#3a3c44", "#8a7a52", "#a0643a", "#5a4a6a"],
    "cloth_b": ["#4d5468", "#5e5246", "#3e4656", "#2e2e30", "#5a6048", "#7a6a5a"],
    "leather": ["#7a5238", "#5c3e2c", "#3e2a1e", "#8a6a48"],
    "accent": ["#5aa0b8", "#5ab4e0", "#c0504a", "#d8b04a", "#6aa060"],
}
DARK = {"hair", "cloth_b", "leather"}
FIXED = {"blush": "#e09088", "eye_white": "#e6e0d8", "lash": "#4a2a2a", "metal": "#b0a490",
         "mouth": "#b86a64", "sole": "#4a3a32"}
CODES = {name: i for i, name in enumerate(CHANNELS + sorted(FIXED))}
CATEGORIES = ["base", "face", "legs", "feet", "torso", "hair"]
# The body every look on the shape wears: no look changes or removes it, no part hides it (the
# owner, 2026-12-21: the base is the player's body, as a Minecraft skin's model; ADR 0043).
BODY = ["base"]


def ramps_of(channel, entry):
    if channel in FIXED:
        return ramp(FIXED[channel], 0.55, 1.15)
    base = PALETTES[channel][entry]
    return ramp(base, *((0.45, 1.35) if channel in DARK else (0.55, 1.25)))


# ------------------------------------------------------------------ painting
def noise(i, j, k, seed):
    h = (i * 374761393 + j * 668265263 + k * 2147483647 + seed * 144269504) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((h ^ (h >> 16)) & 0xFFFF) / 65535.0 * 2 - 1


class Texel:
    """One texel of one box face: grid cell (i, j) from the face's top-left, its mirrored column
    distance from the centre line `ci`, its row from the bottom `r`, the world point `p`."""

    def __init__(self, box, face, i, j):
        self.box, self.face, self.i, self.j = box, face, i, j
        w, h = box.face_size(face)
        self.w, self.h = w, h
        self.ci = (i - w // 2) if i >= w // 2 else (w // 2 - 1 - i)
        self.r = h - 1 - j
        n, u, v, sel = FACES[face]
        o = [box.b[s] for s in sel]
        self.p = tuple(o[k] + u[k] * (i + 0.5) + v[k] * (j + 0.5) for k in range(3))
        self.front, self.back = face == "north", face == "south"
        self.side = face in ("east", "west")

    def base_t(self):
        t = 0.5 + (0.07 if self.face == "up" else (-0.14 if self.face == "down" else 0))
        if self.face not in ("up", "down"):
            t += 0.08 * ((self.r + 0.5) / self.h - 0.5)
        return t

    def jitter(self, amount, seed):
        x, y, z = (math.floor(c) for c in self.p)
        return amount * noise(x, y, z, seed)


C = lambda channel, t: (channel, t)


def layer_base(x):
    """Skin over every inner box: the bare body, faces of every look start from it."""
    b = x.box
    if b.overlay:
        return None
    t = x.base_t()
    if b.kind == "head" and x.front and x.r >= 6:
        t -= 0.06  # forehead under any fringe
    if b.kind == "torso" and x.r < 2:
        return C("cloth_b", 0.35)  # underwear, darkest trousers ramp
    if b.kind == "thigh" and x.r >= 4:
        return C("cloth_b", 0.35)
    if b.kind == "lower_arm" and x.r < 2 and x.front:
        t += 0.05 if x.r == 1 else -0.03  # knuckles, fingers
    return C("skin", t)


def layer_face(x):
    b = x.box
    if b.overlay or b.kind != "head" or not x.front:
        return None
    feats = {(0, 1): C("mouth", 0.6), (3, 2): C("blush", 0.55),
             (1, 3): C("eyes", 0.2), (1, 2): C("eyes", 0.62),
             (2, 2): C("eye_white", 0.7), (2, 3): C("eye_white", 0.45),
             (1, 4): C("lash", 0.45), (2, 4): C("lash", 0.45), (3, 3): C("lash", 0.62),
             (1, 5): C("hair", 0.22), (2, 5): C("hair", 0.22)}
    return feats.get((x.ci, x.r))


def layer_trousers(x):
    b = x.box
    if b.overlay:
        return None
    t = x.base_t()
    if b.kind == "torso" and x.r < 2 and x.face != "up":
        if x.r == 1:
            if x.front and x.ci == 0:
                return C("metal", 0.6)
            return C("leather", 0.5)
        return C("cloth_b", t - 0.08)
    if b.kind == "thigh":  # every face: its top shows at the hip when the leg swings
        if x.front and x.ci == 1 and x.r >= 4:
            t -= 0.08  # pocket seam
        return C("cloth_b", t)
    if b.kind == "shin" and (x.face == "up" or (x.r >= 3 and x.face != "down")):  # up: the knee core
        return C("cloth_b", t - (0.06 if x.r == 4 else 0))
    return None


def layer_boots(x):
    b = x.box
    if b.overlay or b.kind != "shin" or (x.r >= 3 and x.face != "down"):
        return None
    t = x.base_t()
    if x.face == "down" or x.r == 0:
        return C("sole", 0.5)
    if x.r == 2 and not x.front:
        return C("accent", 0.55)
    if x.front and x.ci == 0 and x.r == 1:
        t -= 0.08  # tongue seam
    return C("leather", t + (0.08 if x.r == 2 else 0))


def neck(x):
    """The skin between the shoulders, seen when the head and the chest part."""
    return x.face == "up" and x.ci < 3


def layer_shirt(x):
    b = x.box
    if b.overlay:
        return None
    t = x.base_t()
    if b.kind == "torso" and neck(x):
        return None
    if b.kind == "torso" and x.r >= 2:
        if x.front and x.r >= 8 and ((x.r == 9 and x.ci < 2) or x.ci < 1):
            return None  # V neck: the skin below shows
        if x.front and x.r >= 8 and x.ci < 3:
            t -= 0.1
        if x.front and x.r == 5:
            t -= 0.05  # under the chest
        return C("cloth_a", t)
    if b.kind == "upper_arm":
        return C("cloth_a", t + (0.08 if x.r == 0 and x.face != "down" else 0))
    return None


def layer_tunic(x):
    """A longer, belted tunic: the torso, the sleeves down to the elbow, a skirt on the thighs'
    overlay."""
    b = x.box
    t = x.base_t()
    if not b.overlay:
        if b.kind == "torso" and x.face != "down":
            if neck(x) or (x.front and x.r >= 8 and x.ci < 1):
                return None
            if x.r == 2:
                return C("metal", 0.6) if x.front and x.ci == 0 else C("leather", 0.5)
            return C("cloth_a", t)
        if b.kind == "upper_arm":
            return C("cloth_a", t)
        return None
    if b.kind == "thigh" and x.face not in ("up", "down") and x.r >= 3:
        return C("cloth_a", t - 0.04 - (0.08 if x.r == 3 else 0))
    return None


def layer_hair(long):
    def paint(x):
        b, r, h = x.box, x.r, x.h
        across = x.p[0] if x.face in ("north", "south", "up") else x.p[2]
        t = 0.5 + 0.1 * noise(math.floor(across), 0, 0, 7) + x.jitter(0.03, 8)
        if b.kind == "head" and not b.overlay:
            covered = (x.face == "up" or (x.side and r >= 6) or (x.back and r >= 2) or (x.front and r == 7))
            return C("hair", t - 0.08) if covered else None
        if b.kind == "head" and b.overlay:
            if x.face == "down":
                return None
            zf = (x.p[2] - b.b["z0"]) / (b.b["z1"] - b.b["z0"])
            if x.front:
                tips = {3, 0}
                if not (r >= h - 2 or (r >= h - 3 and x.ci in tips) or (r >= h - 4 and x.ci == 3)):
                    return None
            elif x.side:
                if not (r >= h - 4 or (zf < 0.26 and r >= 1) or (zf > 0.45 and r >= (0 if long else 2))):
                    return None
            elif x.back and not long and r < 1 and math.floor(x.p[0]) % 2 == 0:
                return None
            if x.face != "up" and h - 2 <= r < h - 1:
                t += 0.24  # highlight band
            return C("hair", t + (0.05 if x.face == "up" else 0))
        if long and b.kind == "torso" and b.overlay and x.back and r >= h - 4:
            if r == h - 4 and math.floor(x.p[0]) % 2 == 0:
                return None
            return C("hair", t - 0.06)
        return None
    return paint


LAYERS = {  # id: (category, painter)
    "base/default": ("base", layer_base),
    "face/default": ("face", layer_face),
    "legs/trousers": ("legs", layer_trousers),
    "feet/boots": ("feet", layer_boots),
    "torso/shirt": ("torso", layer_shirt),
    "torso/tunic": ("torso", layer_tunic),
    "hair/short": ("hair", layer_hair(False)),
    "hair/long": ("hair", layer_hair(True)),
}
DEFAULTS = {"base": "base/default", "face": "face/default", "legs": "legs/trousers", "feet": "feet/boots",
            "torso": "torso/shirt", "hair": "hair/short"}


def encode(painter, bxs, place, size):
    """The layer image: R shade, G channel code, B 0, A 255 where the painter covers."""
    img = Image.new("RGBA", size, (0, 0, 0, 0))
    above = {}  # the box above the joint, of the box below
    for _, parts, *_ in chains(bxs):
        above.update((lower.name, upper) for upper, lower in zip(parts, parts[1:]))
    for b in bxs:
        U, V = place[b.name]
        for f, (fu, fv) in b.unfolded().items():
            w, h = b.face_size(f)
            for j in range(h):
                for i in range(w):
                    # The joint is in the middle of the row both boxes have: one paint for both.
                    shared = j == 0 and f in SIDES and b.name in above
                    over = above[b.name] if shared else b
                    res = painter(Texel(over, f, i, over.h - 1 if shared else j))
                    if res is None:
                        continue
                    channel, t = res
                    shade = int(round(min(max(t, 0.0), 1.0) * 255))
                    img.putpixel((U + fu + i, V + fv + j), (shade, CODES[channel], 0, 255))
    return img


def shade_index(shade):
    return (shade * (RAMP_LEN - 1) + 127) // 255  # game_content::skins::composite::shade_index


def composite(layer_imgs, colors):
    """The look's skin, as `composite_texel` computes it: top covered texel on its ramp."""
    ramps = [ramps_of(c, colors.get(c, 0)) for c in CHANNELS] + [ramps_of(f, 0) for f in sorted(FIXED)]
    w, h = layer_imgs[0].size
    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    px = [im.load() for im in layer_imgs]
    for y in range(h):
        for x in range(w):
            for p in reversed(px):
                r, g, _, a = p[x, y]
                if a:
                    out.putpixel((x, y), (*ramps[g][shade_index(r)], 255))
                    break
    return out


# ------------------------------------------------------------------ Blockbench model and glb
def box_quads(b, place):
    """The box's faces: (4 corners relative to its bone's pivot, 4 uv in texels), counter-clockwise
    seen from outside, the texture of each face on its rectangle of the layout."""
    g = b.geometry()
    piv = PIVOT[b.bone]
    U, V = place[b.name]
    quads = []
    for f, (fu, fv) in b.unfolded().items():
        n, u, v, sel = FACES[f]
        o = [g[s] for s in sel]
        ext = {"x": g["x1"] - g["x0"], "y": g["y1"] - g["y0"], "z": g["z1"] - g["z0"]}
        gw = ext["xyz"[[abs(c) for c in u].index(1)]]
        gh = ext["xyz"[[abs(c) for c in v].index(1)]]
        tw, th = b.face_size(f)
        corners = [o, [o[k] + u[k] * gw for k in range(3)],
                   [o[k] + u[k] * gw + v[k] * gh for k in range(3)], [o[k] + v[k] * gh for k in range(3)]]
        uvs = [(0, 0), (tw, 0), (tw, th), (0, th)]
        quads.append(([[round(corners[k][c] - piv[c], 4) for c in range(3)] for k in (0, 3, 2, 1)],
                      [(U + fu + uvs[k][0], V + fv + uvs[k][1]) for k in (0, 3, 2, 1)]))
    return quads


def chain_pieces(parts, top, joints, bottom, place):
    """What bends, cut at its joints: [(the bone a piece is on, its quads)] from the top down. A quad: the
    corners from the model's origin, the texture, and the bone that holds each corner."""
    first, last = parts[0], parts[-1]
    cuts = [(first.geometry()["y1"], first.b["y1"], top)]
    cuts += [(PIVOT[j][1], PIVOT[j][1], j + MID) for j in joints]
    cuts += [(last.geometry()["y0"], last.b["y0"], bottom)]
    # The trunk's lower part is on the bone between the hips and the chest.
    on = [top, *joints] if bottom == joints[-1] else [top, PARENT[joints[0]]]
    pieces = []
    for k, ((y1, t1, high), (y0, t0, low)) in enumerate(zip(cuts, cuts[1:])):
        # The box that shows there: the lowest whose top is above the piece.
        b = [p for p in parts if p.b["y0"] <= t0 + 1e-6 and p.b["y1"] >= t1 - 1e-6][-1]
        (_, V), piv, quads = place[b.name], PIVOT[b.bone], []
        for (corners, uvs), f in zip(box_quads(b, place), b.unfolded()):
            at = [[round(c + p, 4) for c, p in zip(corner, piv)] for corner in corners]
            if f in SIDES:
                high_up = [abs(c[1] - b.geometry()["y1"]) < 1e-3 for c in at]
                quads.append(([[c[0], y1 if h else y0, c[2]] for c, h in zip(at, high_up)],
                              [(u, V + b.d + b.b["y1"] - (t1 if h else t0)) for (u, _), h in zip(uvs, high_up)],
                              [high if h else low for h in high_up]))
            elif (f == "up" and k == 0) or (f == "down" and k == len(cuts) - 2):
                quads.append((at, uvs, [top if f == "up" else bottom] * 4))
        pieces.append((on[k], quads))
    return pieces


def model_doc(name, bxs, place, size, skin):
    buf = io.BytesIO()
    skin.save(buf, "PNG")
    # An editor moves each piece with its bone, whole: what bends is cut at its joints.
    shown = [(b.name, b.bone, box_quads(b, place)) for b in rigid_boxes(bxs)]
    for mesh, *chain in chains(bxs):
        shown += [(f"{mesh}_{k}", bone, [([[c - p for c, p in zip(corner, PIVOT[bone])] for corner in q[0]], q[1])
                                         for q in quads]) for k, (bone, quads) in enumerate(chain_pieces(*chain, place))]
    elements = []
    for mesh, bone, quads in shown:
        piv = PIVOT[bone]
        verts, faces = {}, {}
        for corners, uvs in quads:
            keys, uvmap = [], {}
            for c, t in zip(corners, uvs):
                key = f"v{len(verts)}"
                verts[key] = c
                uvmap[key] = list(t)
                keys.append(key)
            faces[f"f{len(faces)}"] = {"uv": uvmap, "vertices": keys, "texture": 0}
        elements.append({"name": mesh, "color": 0, "origin": list(piv), "rotation": [0, 0, 0], "shading": "flat",
                         "export": True, "visibility": True, "locked": False, "render_order": "default",
                         "allow_mirror_modeling": False, "vertices": verts, "faces": faces, "type": "mesh",
                         "uuid": uid(f"mesh:{name}:{mesh}")})

    def node(bone):
        kids = [node(c) for c, p, _ in BONES if p == bone]
        kids += [e["uuid"] for e, (_, on, _) in zip(elements, shown) if on == bone]
        return {"name": bone, "uuid": uid(f"group:{bone}"), "origin": list(PIVOT[bone]), "rotation": [0, 0, 0],
                "export": True, "isOpen": bone in ("root", "hips", "body", "chest"), "children": kids}

    w, h = size
    return {
        "meta": {"format_version": "5.0", "model_format": "free", "box_uv": False},
        "name": name, "resolution": {"width": w, "height": h}, "elements": elements,
        "groups": [{"name": b, "uuid": uid(f"group:{b}"), "origin": list(p), "rotation": [0, 0, 0], "export": True}
                   for b, _, p in BONES],
        "outliner": [node("root")],
        "textures": [{"name": f"{name}.png", "uuid": uid(f"tex:{name}"), "internal": True, "width": w, "height": h,
                      "uv_width": w, "uv_height": h,
                      "source": "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()}],
        "animations": [],
    }


def write_if_changed(path, data):
    """Rewrites only on change, so file dates tell whether an export is stale."""
    if os.path.exists(path) and open(path, "rb").read() == data:
        return
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as fh:
        fh.write(data)


def png_bytes(img):
    buf = io.BytesIO()
    img.save(buf, "PNG", optimize=True)
    return buf.getvalue()


# ------------------------------------------------------------------ the character file
def ron_ramp(colors, indent):
    return "[" + ", ".join(f'"{to_hex(c)}"' for c in colors) + "]"


# What each bone is for, as the game reads it (`Anatomy`).
ANATOMY = ('anatomy: (core: ["root", "hips", "body", "chest", "head"], torso: "body", head: "head", '
           'right_arm: ["arm_r", "forearm_r", "hand_r"], left_arm: ["arm_l", "forearm_l", "hand_l"], hand: "item_r"),')


def player_ron(size):
    w, h = size
    bxs = boxes()
    overlays = [b.name for b in rigid_boxes(bxs) if b.overlay]
    overlays += [name for name, parts, *_ in chains(bxs) if parts[0].overlay]
    lines = ["// Generated by tools/character_models/blocky.py: edit the generator, never this file.",
             "// The blocky player character (ADR 0043, docs/specs/characters.md).", "("]
    lines.append("    bones: [" + ", ".join(f'"{b}"' for b in CLIP_BONES) + "],")
    lines.append("    secondary_bones: [" + ", ".join(f'"{b}"' for b in SECONDARY) + "],")
    lines.append("    attach_points: [" + ", ".join(f'"{b}"' for b in ATTACH) + "],")
    lines.append("    " + ANATOMY)
    lines.append("    shapes: {")
    lines.append(f'        "slim": (model: "assets/models/player/slim.glb", layout: ({w}, {h}), overlays: [')
    lines += [f'            "{o}",' for o in overlays]
    lines.append("        ], body: {" + ", ".join(f'"{c}": "{DEFAULTS[c]}"' for c in BODY) + "}),")
    lines.append("    },")
    lines.append("    channels: [" + ", ".join(f'"{c}"' for c in CHANNELS) + "],")
    lines.append("    fixed: {")
    lines += [f'        "{f}": {ron_ramp(ramps_of(f, 0), 8)},' for f in sorted(FIXED)]
    lines.append("    },")
    lines.append("    palettes: {")
    for c in CHANNELS:
        lines.append(f'        "{c}": [')
        lines += [f"            {ron_ramp(ramps_of(c, i), 12)}," for i in range(len(PALETTES[c]))]
        lines.append("        ],")
    lines.append("    },")
    lines.append("    categories: [" + ", ".join(f'"{c}"' for c in CATEGORIES) + "],")
    lines.append("    layers: {")
    for lid, (cat, _) in sorted(LAYERS.items()):
        lines.append(f'        "{lid}": (category: "{cat}", shape: "slim", image: "assets/skins/slim/{lid}.png"),')
    lines.append("    },")
    lines.append("    parts: {},")
    lines.append("    defaults: (")
    lines.append('        shape: "slim",')
    lines.append("        layers: {" + ", ".join(f'"{c}": "{DEFAULTS[c]}"' for c in CATEGORIES) + "},")
    lines.append("        colors: {" + ", ".join(f'"{c}": 0' for c in CHANNELS) + "},")
    lines.append("    ),")
    lines.append(")")
    return "\n".join(lines) + "\n"


def animations_ron():
    """What the player plays (ADR 0074): its clips by slot, how far a cycle of each gait goes, when the
    arm that mines or places touches, how it carries an item, its emotes, and how it holds itself."""
    fills = [(slot, "jump_loop" if slot == "fall" else slot) for slot in
             ("idle", "walk", "run", "jump_start", "fall", "land", "swim", "tread", "sneak", "sneak_idle", "fly", "climb")]
    names = {a[0] for a in clips.ANIMS}
    assert {clip for _, clip in fills} | {"break", "place", "hold", *clips.BLOW_CLIPS, *clips.CONSUME_CLIPS, *clips.DRAW_CLIPS, *clips.FIRST_PERSON, *clips.EMOTES, *clips.STATUS_CLIPS} == names, names
    strides = {**clips.STRIDES, **{name: g.stride / 16 for name, g in gait.GAITS.items()}, "climb": clips.CLIMB_STRIDE}
    lines = ["// Generated by tools/character_models/blocky.py: edit the generator, never this file.",
             "// What the player plays, from its own model (ADR 0074, docs/specs/animations.md).", "(",
             '    character: "mossholm_survival:player",', "    body: {"]
    for slot, clip in fills:
        stride = f", stride: {round(strides[slot], 3)}" if strides.get(slot) else ""
        lines.append(f'        {slot}: (clip: "{clip}"{stride}),')
    blows = []
    for blow, (clip, contact) in clips.BLOWS.items():
        said = f'(clip: "{clip}", contact: {contact}, first_person: "{clip}_fp", blow: {blow}'
        blows += [f'        {said}, with: item("mossholm_survival:{name}")),' for name in clips.BLADES] if blow == 1 else [f"        {said}),"]
    lines += ["    },", f'    mine: [(clip: "break", contact: {clips.SWING_CONTACT}, first_person: "break_fp")],',
              "    strike: [", *blows, "    ],",
              f'    use: [(clip: "place", contact: {clips.PLACE_CONTACT}, first_person: "place_fp")],', '    hold: [(clip: "hold", first_person: "hold_fp")],', "    consume: ["]
    for name, said in clips.CONSUMED:
        lines.append(f"        ({said}" + (f', with: item("mossholm_survival:{name}")' if name else "") + "),")
    lines += ["    ],", "    draw: ["]
    for name, said in clips.DRAWN:
        lines.append(f"        ({said}" + (f', with: item("mossholm_survival:{name}")' if name else "") + "),")
    lines += ["    ],", "    emote: {"]
    lines += [f'        "mossholm_survival:{name}": (clip: "{name}"{how}),' for name, how in sorted(clips.EMOTES.items())]
    lines += ["    },", "    // How it bears its statuses, over whatever plays.", "    status: {"]
    lines += [f'        "mossholm_survival:{name}": ({said}),' for name, said in sorted(clips.STATUSES.items())]
    lines += ["    },", "    // How it holds itself, whatever plays: what each number is, docs/specs/animations.md.", "    poise: {"]
    lines += [f"        {name}: {value}," for name, value in clips.POISE.items()]
    lines += ["    },", ")"]
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------ review looks
LOOKS = {
    "default": (DEFAULTS, {}),
    "tunic_long": ({**DEFAULTS, "torso": "torso/tunic", "hair": "hair/long"},
                   {"hair": 3, "cloth_a": 1, "cloth_b": 1, "skin": 2, "eyes": 1, "accent": 2}),
    "dark": ({**DEFAULTS, "hair": "hair/long"},
             {"hair": 6, "cloth_a": 4, "cloth_b": 2, "skin": 1, "eyes": 3, "leather": 1, "accent": 1}),
    "warm": ({**DEFAULTS, "torso": "torso/tunic"},
             {"hair": 5, "cloth_a": 2, "cloth_b": 5, "skin": 4, "eyes": 2, "leather": 0, "accent": 3}),
}


def triangles(bxs):
    return 12 * len(rigid_boxes(bxs)) + sum(8 * (len(joints) + 1) + 4 for _, _, _, joints, _ in chains(bxs))


def check_glb(glb, bxs):
    """What the client relies on: every bone and mesh named once, each rigid box under its bone, the
    limbs held by their two bones and the one between, the clips by name with equal first and last
    keys when they loop, the NEAREST sampler, the triangle count; and the rotation convention measured on the voxel humanoid's Blockbench export."""
    js, _ = read_glb(glb)
    names = [n["name"] for n in js["nodes"]]
    assert len(names) == len(set(names)), "a node name is used twice"
    index = {n: i for i, n in enumerate(names)}
    for b in rigid_boxes(bxs):
        assert index[b.name] in js["nodes"][index[b.bone]].get("children", []), f"{b.name} not under {b.bone}"
    for name, _, top, joints, bottom in chains(bxs):
        held = js["skins"][js["nodes"][index[name]]["skin"]]["joints"]
        assert [names[j] for j in held] == [top, *(j + MID for j in joints), bottom], name
        for joint in joints:
            mid, below = (js["nodes"][index[bone]] for bone in (joint + MID, joint))
            assert mid["translation"] == below["translation"], name
            assert {index[joint + MID], index[joint]} <= set(js["nodes"][index[PARENT[joint]]]["children"])
    assert [a["name"] for a in js["animations"]] == [a[0] for a in clips.ANIMS]
    assert js["samplers"] == [{"magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071}]
    tris = sum(js["accessors"][p["indices"]]["count"] // 3 for m in js["meshes"] for p in m["primitives"])
    assert tris == triangles(bxs), tris
    # (150, 8, 0) was exported by Blockbench as this quaternion
    assert all(abs(a - b) < 1e-3 for a, b in zip(quat(150, 8, 0), (0.9636, 0.0181, -0.0674, 0.2582)))
    for name, length, loop, tracks in clips.ANIMS:
        if loop == "loop":
            for bone, chans in tracks.items():
                for chan, keys in chans.items():
                    keys = sorted(keys)
                    assert keys[0][1] == keys[-1][1] and abs(keys[-1][0] - length) < 1e-6, (name, bone, chan)


def main():
    bxs = boxes()
    place, size = layout(bxs)
    imgs = {lid: encode(painter, bxs, place, size) for lid, (cat, painter) in LAYERS.items()}
    for lid, img in imgs.items():
        write_if_changed(os.path.join(PACK, "assets", "skins", "slim", lid + ".png"), png_bytes(img))
    write_if_changed(os.path.join(PACK, "player", "characters", "player.ron"), player_ron(size).encode())
    write_if_changed(os.path.join(PACK, "assets", "animations", "player.ron"), animations_ron().encode())

    def look_skin(layers, colors):
        order = [imgs[layers[c]] for c in CATEGORIES if c in layers]
        return composite(order, colors)

    default_skin = look_skin(*LOOKS["default"])
    doc = model_doc("slim", bxs, place, size, default_skin)
    write_if_changed(os.path.join(PACK, "assets", "models", "player", "slim.bbmodel"),
                     (json.dumps(doc, indent=1) + "\n").encode())

    limbs = [(name, [top, *(j + MID for j in joints), bottom],
              [q for _, quads in chain_pieces(parts, top, joints, bottom, place) for q in quads])
             for name, parts, top, joints, bottom in chains(bxs)]
    glb = glb_bytes(BONES + MIDS, [(b.name, b.bone, box_quads(b, place)) for b in rigid_boxes(bxs)], limbs,
                    default_skin, clips.ANIMS, clips.SMOOTH_CLIPS)
    check_glb(glb, bxs)
    write_if_changed(os.path.join(PACK, "assets", "models", "player", "slim.glb"), glb)

    os.makedirs(os.path.join(SCRATCH, "looks"), exist_ok=True)
    bg = (30, 33, 46)
    rows = []
    for look, (layers, colors) in LOOKS.items():
        path = os.path.join(SCRATCH, "looks", look + ".bbmodel")
        with open(path, "w", encoding="utf-8") as fh:
            json.dump(model_doc(look, bxs, place, size, look_skin(layers, colors)), fh)
        m = R.load(path)
        rows.append(R.row([R.label(R.render(m, 240, 380, yaw=y, target=(0, 14.5, 0), 
                                            bg=bg, ss=2), f"{look} {n}")
                           for n, y in (("front", 0), ("3/4", 30), ("back", 160))]))
    R.column(rows).save(os.path.join(SCRATCH, "looks.png"))
    big = default_skin.resize((size[0] * 4, size[1] * 4), Image.NEAREST)
    big.save(os.path.join(SCRATCH, "default_skin_x4.png"))
    tris = triangles(bxs)
    print(f"clips {len(clips.ANIMS)}, boxes {len(bxs)} ({sum(b.overlay for b in bxs)} overlays), triangles {tris}, layout {size[0]}x{size[1]}, "
          f"layers {len(LAYERS)}")


if __name__ == "__main__":
    main()
