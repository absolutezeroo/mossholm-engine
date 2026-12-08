"""Builds the modular humanoid of the core pack.

Outputs (under <repo>/content/core/):
  models/humanoid/body.bbmodel          skeleton, base body regions, animations
  models/humanoid/<category>/<part>.bbmodel   swappable parts (face, hair, shirt, pants, boots)
  characters/humanoid.ron               slots, key colours, palettes, parts, defaults
and target/voxel_models/humanoid_preview.bbmodel: several assembled, recoloured characters
for review in Blockbench. Export each .bbmodel to .glb from Blockbench afterwards.

Voxels are 1/32 block (0.5 Blockbench unit). Feet at y=0, the character faces -Z, its right
side is +X. A part replaces whole body regions (`hides`), so two surfaces never overlap.
Tintable texels use exact key colours: (slot, shade) pairs listed in humanoid.ron."""
import base64, io, json, math, os, random, sys, uuid
from PIL import Image

# Usage: python tools/voxel_models/humanoid.py   (from anywhere; writes into the repo)
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRATCH = os.path.join(REPO, "target", "voxel_models")  # review-only preview, git-ignored
os.makedirs(SCRATCH, exist_ok=True)
CONTENT = os.path.join(REPO, "content", "core")
def write_if_changed(path, text):
    """Writes only when the content differs, so file dates tell check_glb.py whether a .glb
    export is older than its source."""
    if os.path.exists(path) and open(path, encoding="utf-8").read() == text:
        return
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)


NS = uuid.UUID("7d3c1f0e-5a4b-4c2d-9e8f-000000000000")
uid = lambda s: str(uuid.uuid5(NS, s))
hx = lambda c: tuple(int(c[i:i + 2], 16) for i in (1, 3, 5))
to_hex = lambda c: "#%02x%02x%02x" % c
VOXEL = 0.5

# ------------------------------------------------------------------ colour slots
# RGB multipliers: shadows lean cool (blue), lights lean warm, so a tinted ramp keeps its hue
# shift whatever colour the player picks (workshop study: +10..20 deg on warm ramps, value
# contrast >= 0.5 per character).
SHADES = [(0.56, 0.58, 0.70), (0.75, 0.77, 0.86), (0.95, 0.95, 0.97),   # deep, dark, jitter-
          (1.0, 1.0, 1.0), (1.04, 1.03, 1.0), (1.15, 1.11, 1.0)]         # base, jitter+, light
DEEP, DARK, JLO, BASE, JHI, LIGHT = range(6)
PALETTES = {  # closed palettes, first entry = default look (and the key colours' base)
    "skin": ["#dba884", "#dbb495", "#c98e62", "#a96f47", "#7d4f32", "#5a3825"],
    "hair": ["#5a3a24", "#2a1e18", "#8a5a32", "#c89a5a", "#d8c088", "#9a3a22", "#6e6e6e", "#d2d2ca"],
    "eyes": ["#3d5a78", "#5a4030", "#4a7a4a", "#6a8aa8", "#3a3a3a", "#7a5aa0"],
    "shirt": ["#4f7259", "#7a3b32", "#3e5a7a", "#8a7a52", "#5a4a6a", "#d8ccaa", "#3a3a3a", "#a0643a"],
    "pants": ["#4c4640", "#3c4a5e", "#6a5a44", "#2e2e30", "#5a6048", "#7a6a5a"],
    "boots": ["#6e4a30", "#3e2a1e", "#8a6a48", "#2e2e2e", "#6a5a4a"],
}
SLOTS = list(PALETTES)
assert all(max(hx(c)) <= 219 for cols in PALETTES.values() for c in cols), "palette channel > 219"


def key(slot, shade):
    base = hx(PALETTES[slot][0])
    return tuple(min(255, round(c * k)) for c, k in zip(base, SHADES[shade]))


KEYS = {key(s, i): (s, i) for s in SLOTS for i in range(len(SHADES))}
assert len(KEYS) == len(SLOTS) * len(SHADES), "two key colours collide"

# fixed (never tinted) colours
WHITE, LINEN, LACE = hx("#ece6dc"), hx("#d8ccaa"), hx("#8c6a48")
BELT, BELT_D, BRASS, SOLE = hx("#3b2a20"), hx("#4f3421"), hx("#b89a5a"), hx("#2e231d")
LEATHER, LEATHER_D = hx("#7a5236"), hx("#5a3a26")
TIE = hx("#7a3b32")
for c in (WHITE, LINEN, LACE, BELT, BELT_D, BRASS, SOLE, LEATHER, LEATHER_D, TIE):
    assert c not in KEYS, "a fixed colour equals a key colour"

T = lambda slot, shade=BASE: ("T", slot, shade)            # tintable texel


def shade(col, i):
    """Fixed (non-tinted) colour at one of the SHADES roles, e.g. shade(STEEL, DARK) for a fuller."""
    return tuple(min(255, round(c * k)) for c, k in zip(col, SHADES[i]))


def jit(slot, rnd, p=0.2):
    r = rnd.random()
    return T(slot, JLO if r < p / 2 else JHI if r < p else BASE)


# ------------------------------------------------------------------ skeleton
BONES = [  # name, parent, pivot (voxels)
    ("root", None, (0, 0, 0)), ("body", "root", (0, 26, 0)), ("head", "body", (0, 43, 0)),
    ("head_slot", "head", (0, 55, 0)), ("back_slot", "body", (0, 41, 5)),
    ("hair_tail", "head", (0, 52, 6)),  # client-side spring, never animated by clips
]
for s, x in (("r", 1), ("l", -1)):
    BONES += [(f"arm_{s}", "body", (10 * x, 39, -1)), (f"forearm_{s}", f"arm_{s}", (10 * x, 31, -1)),
              (f"item_{s}", f"forearm_{s}", (10 * x, 19.5, -1.5)),
              (f"leg_{s}", "root", (4.5 * x, 26, 0)), (f"shin_{s}", f"leg_{s}", (4.5 * x, 15, 0))]
PIVOT = {b: p for b, _, p in BONES}
REGION_BONE = {"face": "head", "hair": "head", "hair_tail": "hair_tail", "torso": "body", "hips": "body"}
for s in "rl":
    REGION_BONE.update({f"upper_arm_{s}": f"arm_{s}", f"lower_arm_{s}": f"forearm_{s}",
                        f"thigh_{s}": f"leg_{s}", f"calf_{s}": f"shin_{s}", f"foot_{s}": f"shin_{s}"})


class Model:
    """Voxels of one file: (x, y, z) -> (colour or T(...), region)."""

    def __init__(self, name, category=None, hides=()):
        self.name, self.category, self.hides = name, category, list(hides)
        self.V = {}
        self.rnd = random.Random(name)

    def fill(self, region, x0, x1, y0, y1, z0, z1, col):
        assert region in REGION_BONE, region
        for x in range(x0, x1):
            for y in range(y0, y1):
                for z in range(z0, z1):
                    self.V[(x, y, z)] = (col(x, y, z) if callable(col) else col, region)

    def carve(self, x0, x1, y0, y1, z0, z1):
        for x in range(x0, x1):
            for y in range(y0, y1):
                for z in range(z0, z1):
                    self.V.pop((x, y, z), None)

    def paint(self, x, y, z, col, sym=False):
        for px in ((x, -1 - x) if sym else (x,)):
            if (px, y, z) in self.V:
                self.V[(px, y, z)] = (col, self.V[(px, y, z)][1])


def mirror(s):
    return (lambda a, b: (a, b)) if s == "r" else (lambda a, b: (-b, -a))


# ------------------------------------------------------------------ base body
def build_body():
    m = Model("body")
    skin = lambda x, y, z: jit("skin", m.rnd, 0.04)
    m.fill("torso", -6, 6, 30, 35, -4, 3, skin)
    m.fill("torso", -7, 7, 35, 42, -4, 3, skin)
    for x in (-7, 6):
        m.carve(x, x + 1, 41, 42, -4, 3)
    m.fill("torso", -2, 2, 41, 43, -2, 2, skin)                     # neck
    m.fill("hips", -6, 6, 26, 30, -3, 3, LINEN)                     # underwear
    for s in "rl":
        mm = mirror(s)
        m.fill(f"upper_arm_{s}", *mm(8, 12), 31, 41, -3, 1, skin)
        m.carve(*mm(8, 12), 40, 41, -3, -2)
        lower_arm(m, s)
        m.fill(f"thigh_{s}", *mm(2, 7), 15, 26, -3, 3, skin)
        calf(m, s, skin)
        m.fill(f"foot_{s}", *mm(2, 7), 2, 5, -3, 3, skin)          # ankle
        m.fill(f"foot_{s}", *mm(2, 7), 0, 2, -5, 3, skin)          # foot
        m.carve(*mm(2, 7), 1, 2, -5, -4)
    return m


def calf(m, s, col):
    mm = mirror(s)
    m.fill(f"calf_{s}", *mm(2, 7), 5, 15, -3, 3, col)
    m.fill(f"calf_{s}", *mm(3, 6), 15, 17, -2, 2, col)              # knee core, hidden in the thigh


def lower_arm(m, s):
    mm = mirror(s)
    r = f"lower_arm_{s}"
    m.fill(r, *mm(8, 12), 22, 31, -3, 1, lambda x, y, z: T("skin", LIGHT) if (y == 30 and z == -3) else jit("skin", m.rnd, 0.04))
    m.fill(r, *mm(9, 11), 31, 33, -2, 0, T("skin"))                 # elbow core, hidden in the upper arm
    m.fill(r, *mm(8, 12), 17, 22, -4, 1, T("skin"))
    m.carve(*mm(8, 12), 17, 18, -4, -3)                             # rounded fingertips
    m.carve(*mm(8, 12), 17, 18, 0, 1)
    m.fill(r, *mm(7, 8), 18, 21, -4, -2, T("skin"))                 # thumb, inner side
    for x in range(*mm(8, 12)):
        m.paint(x, 21, -4, T("skin", LIGHT))                        # knuckles
        for y in (18, 19, 20):
            m.paint(x, y, -4, T("skin", DARK) if (x % 2 == 0) == (s == "r") else T("skin"))


# ------------------------------------------------------------------ faces
def build_face(name, stubble):
    m = Model(name, "face")

    def skin(x, y, z):
        jaw = y <= 46 and not (y == 46 and abs(x + 0.5) < 2)
        if stubble and jaw and (z == -5 or abs(x + 0.5) >= 4.5) and z < 1:
            return T("skin", DARK)                                  # three-day beard
        return jit("skin", m.rnd, 0.04)

    m.fill("face", -5, 5, 44, 55, -5, 5, skin)
    m.fill("face", -4, 4, 43, 44, -4, 4, skin)                      # narrower chin
    for x in (-5, 4):
        for z in (-5, 4):
            m.carve(x, x + 1, 44, 55, z, z + 1)                     # chamfered edges
    m.paint(0, 45, -5, T("skin", DEEP), sym=True)                   # mouth
    m.paint(1, 45, -5, T("skin", DEEP), sym=True)
    for x in range(1, 4):                                           # eyes + lid line
        m.paint(x, 49, -5, T("eyes") if x == 2 else WHITE, sym=True)
        m.paint(x, 50, -5, T("eyes", DEEP) if x == 2 else WHITE, sym=True)
        m.paint(x, 51, -5, T("skin", DARK), sym=True)
    for x in range(0, 5):                                           # brows follow the hair colour
        m.paint(x, 52, -5, T("hair", DEEP), sym=True)
    m.paint(4, 51, -5, T("hair", DEEP), sym=True)
    m.paint(1, 48, -5, T("skin", LIGHT), sym=True)                  # cheekbones
    m.paint(3, 48, -5, T("skin", LIGHT), sym=True)
    m.fill("face", -1, 1, 47, 50, -6, -5, T("skin"))                # nose
    m.paint(-1, 47, -6, T("skin", DARK)); m.paint(0, 47, -6, T("skin", DARK))
    m.paint(-1, 49, -6, T("skin", LIGHT)); m.paint(0, 49, -6, T("skin", LIGHT))
    for ex in (5, -6):                                              # ears
        m.fill("face", ex, ex + 1, 47, 51, -1, 2, T("skin"))
        m.paint(ex, 48, 0, T("skin", DARK)); m.paint(ex, 49, 0, T("skin", DARK))
    return m


# ------------------------------------------------------------------ hairstyles
# Hair never enters the head volume x[-5,5) y[43,55) z[-5,5): it is a shell around it.
def hair_col(m, messy=True):
    """Strands, not speckles: the shade is constant along a column of hair (vertical on the
    sides and back, front-to-back on top), with a short break now and then."""
    strand = [T("hair", DARK), T("hair", JLO), T("hair"), T("hair", JHI), T("hair")]

    def f(x, y, z):
        c = (x * 7) % 5 if y >= 55 else (x * 7 + z * 13) % 5
        if (y + c * 3) % 11 == 0:
            c = 2                                                   # break in the strand
        if messy and y >= 57 and c == 3:
            return T("hair", LIGHT)
        return strand[c]
    return f


def build_hair_messy():
    m = Model("messy", "hair")
    h = hair_col(m)
    m.fill("hair", -6, 6, 55, 57, -6, 6, h)
    for x in (-6, 5):
        for z in (-6, 5):
            m.carve(x, x + 1, 56, 57, z, z + 1)
    for x, z, w, d in [(-4, -4, 3, 2), (0, -3, 3, 2), (-3, 0, 4, 2), (1, 1, 2, 2)]:
        m.fill("hair", x, x + w, 57, 58, z, z + d, h)
    m.fill("hair", -6, 6, 46, 55, 5, 6, h)                          # back
    for x in (-5, -1, 3):
        m.carve(x, x + 2, 46, 47, 5, 6)                             # ragged nape
    m.fill("hair", 5, 6, 51, 55, -5, 5, h)                          # sides
    m.fill("hair", -6, -5, 51, 55, -5, 5, h)
    m.fill("hair", 5, 6, 48, 51, -4, -2, h)                         # sideburns
    m.fill("hair", -6, -5, 48, 51, -4, -2, h)
    m.fill("hair", -6, 6, 54, 55, -6, -5, h)                        # fringe, swept to the left
    m.fill("hair", -6, -2, 53, 54, -6, -5, h)
    m.fill("hair", -6, -4, 52, 53, -6, -5, h)
    return m


def build_hair_buzz():
    m = Model("buzz", "hair")
    h = hair_col(m, messy=False)
    m.fill("hair", -6, 6, 55, 56, -6, 6, h)
    m.fill("hair", -6, 6, 49, 55, 5, 6, h)
    m.fill("hair", 5, 6, 51, 55, -3, 5, h)
    m.fill("hair", -6, -5, 51, 55, -3, 5, h)
    m.fill("hair", 5, 6, 49, 51, -3, -2, h)
    m.fill("hair", -6, -5, 49, 51, -3, -2, h)
    m.fill("hair", -5, 5, 54, 55, -6, -5, h)                        # hairline
    return m


def build_hair_long():
    m = Model("long", "hair")
    h = hair_col(m)
    m.fill("hair", -6, 6, 55, 57, -6, 6, h)
    for x in (-6, 5):
        for z in (-6, 5):
            m.carve(x, x + 1, 56, 57, z, z + 1)
    m.paint(0, 56, -6, T("hair", DEEP), sym=False); m.paint(-1, 56, -6, T("hair", DEEP))  # parting
    m.fill("hair", -6, 6, 46, 55, 5, 7, h)                          # back of the head
    m.fill("hair_tail", -6, 6, 40, 46, 5, 7, h)                     # down to the shoulders, on the spring bone
    m.carve(-6, -3, 40, 41, 5, 7); m.carve(3, 6, 40, 41, 5, 7)      # V-shaped ends
    m.carve(-6, -5, 41, 42, 5, 7); m.carve(5, 6, 41, 42, 5, 7)
    m.carve(-6, 6, 40, 43, 6, 7)                                    # thinner at the tips
    m.fill("hair", 5, 7, 44, 55, -4, 5, h)                          # sides over the ears
    m.fill("hair", -7, -5, 44, 55, -4, 5, h)
    m.carve(6, 7, 44, 46, -4, 5); m.carve(-7, -6, 44, 46, -4, 5)
    m.fill("hair", -6, -1, 53, 55, -6, -5, h)                       # curtain fringe, parted
    m.fill("hair", 1, 6, 53, 55, -6, -5, h)
    m.fill("hair", -6, -4, 49, 53, -6, -5, h)
    m.fill("hair", 4, 6, 49, 53, -6, -5, h)
    return m


def build_hair_ponytail():
    m = Model("ponytail", "hair")
    h = hair_col(m, messy=False)
    m.fill("hair", -6, 6, 55, 56, -6, 6, h)                         # slicked back
    m.fill("hair", -4, 4, 56, 57, -5, 5, h)
    m.fill("hair", -6, 6, 47, 55, 5, 6, h)
    m.fill("hair", 5, 6, 50, 55, -4, 5, h)
    m.fill("hair", -6, -5, 50, 55, -4, 5, h)
    m.fill("hair", -5, 5, 54, 55, -6, -5, h)
    m.fill("hair_tail", -1, 1, 51, 53, 6, 7, TIE)                   # tie
    m.fill("hair_tail", -2, 2, 47, 52, 7, 10, h)                    # tail, tapering down
    m.fill("hair_tail", -1, 1, 41, 47, 7, 9, h)
    m.carve(-2, 2, 51, 52, 9, 10)
    return m


# ------------------------------------------------------------------ clothes
def build_tunic():
    m = Model("tunic", "shirt", hides=["torso", "upper_arm_r", "upper_arm_l"])
    weave = cloth("shirt", m.rnd)

    def tunic(x, y, z):
        if y in (35, 36) and z == -4 and abs(x + 0.5) > 3:
            return T("shirt", DARK)                                 # fold under the chest
        if x in (-7, 6) and y % 3 == 0:
            return T("shirt", DARK)                                 # side seams
        if y == 41 and z in (-4, 2):
            return T("shirt", LIGHT)
        return weave(x, y, z)

    m.fill("torso", -6, 6, 30, 35, -4, 3, tunic)
    m.fill("torso", -7, 7, 35, 42, -4, 3, tunic)
    m.fill("torso", -5, 5, 37, 41, -5, -4, tunic)
    for x in (-7, 6):
        m.carve(x, x + 1, 41, 42, -4, 3)
        for z in (-4, 2):
            m.carve(x, x + 1, 35, 41, z, z + 1)
    for y in range(38, 42):                                         # laced V neck
        half = 1 + (y - 38) // 2
        for x in range(-half, half):
            for z in (-5, -4):
                m.paint(x, y, z, T("skin") if y > 38 else LINEN)
    for y in (38, 39, 40):
        m.paint(0 if y % 2 else 1, y, -5, LACE, sym=True)
    m.paint(1, 41, -4, LINEN, sym=True)
    m.paint(2, 41, -4, LINEN, sym=True)
    m.fill("torso", -2, 2, 41, 43, -2, 2, T("skin"))                # neck
    m.fill("torso", -7, 7, 24, 28, -5, 4,
           lambda x, y, z: T("shirt", DARK) if y in (24, 27) or (x % 3 == 0 and z == -5) else weave(x, y, z))  # 27: under the belt
    m.carve(-1, 1, 24, 26, -5, -3)                                  # front slit
    m.fill("torso", -7, 7, 28, 30, -5, 4, lambda x, y, z: BELT if (x + z) % 5 else BELT_D)
    # bevelled brass frame (workshop study): light top/left (viewer's left = +x), dark bottom/right
    m.fill("torso", -2, 2, 27, 31, -6, -5,
           lambda x, y, z: shade(BRASS, LIGHT) if (y == 30 or x == 1) and not (y == 27 or x == -2)
           else shade(BRASS, DARK) if (y == 27 or x == -2) else BRASS)
    m.carve(-1, 1, 28, 30, -6, -5)                                  # open buckle frame
    m.fill("torso", -7, -5, 29, 31, 4, 5, BELT_D)                   # belt end at the back
    for s in "rl":
        mm = mirror(s)
        r = f"upper_arm_{s}"
        m.fill(r, *mm(8, 13), 35, 41, -4, 2,
               lambda x, y, z: T("shirt", LIGHT) if y == 35 else (T("shirt", DARK) if (y == 38 and z == -4) else jit("shirt", m.rnd, 0.15)))
        m.carve(*mm(12, 13), 40, 41, -4, 2)
        m.carve(*mm(8, 13), 40, 41, -4, -3)
        m.fill(r, *mm(8, 12), 31, 35, -3, 1, lambda x, y, z: jit("skin", m.rnd, 0.04))
        m.fill(f"lower_arm_{s}", *mm(7, 13), 22, 25, -4, 2,          # wristband around the forearm
               lambda x, y, z: LEATHER_D if y == 22 else LEATHER)
    return m


def build_trousers():
    m = Model("trousers", "pants", hides=["hips", "thigh_r", "thigh_l", "calf_r", "calf_l"])
    twill = cloth("pants", m.rnd)

    def pants(x, y, z):
        if x in (6, -7) and z == 0:
            return T("pants", DARK)                                 # outer side seam
        return twill(x, y, z)

    m.fill("hips", -6, 6, 26, 30, -3, 3, pants)
    for s in "rl":
        mm = mirror(s)
        m.fill(f"thigh_{s}", *mm(2, 7), 15, 26, -3, 3, pants)
        calf(m, s, lambda x, y, z: T("pants", DARK) if y == 5 else pants(x, y, z))
    return m


def build_boots():
    m = Model("ankle", "boots", hides=["foot_r", "foot_l"])
    for s in "rl":
        mm = mirror(s)
        r = f"foot_{s}"
        m.fill(r, *mm(2, 7), 0, 1, -6, 3, SOLE)
        m.fill(r, *mm(2, 7), 1, 4, -6, 3, lambda x, y, z: jit("boots", m.rnd, 0.12))
        m.carve(*mm(2, 7), 3, 4, -6, -5)                            # rounded toe
        m.fill(r, *mm(1, 8), 4, 7, -4, 4,                           # cuff around the ankle and calf
               lambda x, y, z: T("boots", LIGHT) if y == 6 else T("boots", DARK if y == 4 else BASE))
        for z in (-5, -4):                                          # laces
            for x in range(*mm(4, 5)):
                m.paint(x, 3, z, LACE)
        m.paint(*((4,) if s == "r" else (-5,)), 4, -4, LACE)
        m.paint(*((4,) if s == "r" else (-5,)), 5, -4, LACE)
    return m


# ------------------------------------------------------------------ meshing + Blockbench file
AXES = {0: (1, 2), 1: (2, 0), 2: (0, 1)}


# Painted ambient occlusion, per face (workshop study: undersides -0.02..-0.1, side faces
# lighter at the top than at the bottom). Never a directional light: the shader does that.
DARKER = {DEEP: DEEP, DARK: DEEP, JLO: DARK, BASE: DARK, JHI: JLO, LIGHT: BASE}
SOFT_DARKER = {DEEP: DEEP, DARK: DARK, JLO: DARK, BASE: JLO, JHI: BASE, LIGHT: JHI}
SOFT_LIGHTER = {DEEP: DEEP, DARK: DARK, JLO: BASE, BASE: JHI, JHI: LIGHT, LIGHT: LIGHT}


def occlude(col, mod):
    """mod: -2 underside, -1 bottom row of a side face, +1 top row of a side face."""
    if mod == 0 or col == WHITE:
        return col
    table = {-2: DARKER, -1: SOFT_DARKER, 1: SOFT_LIGHTER}[mod]
    if col[0] == "T":
        return T(col[1], table[col[2]])
    return shade(col, {-2: DARK, -1: JLO, 1: JHI}[mod])


FIXED = (WHITE, LINEN, LACE, BELT, BELT_D, BRASS, SOLE, LEATHER, LEATHER_D, TIE)
assert not {shade(c, i) for c in FIXED for i in (DARK, JLO, JHI, LIGHT)} & set(KEYS), "a shaded fixed colour equals a key colour"


def cloth(slot, rnd):
    """Woven fabric: a regular diagonal weave plus a little jitter (structured micro-detail)."""
    def f(x, y, z):
        if (x + 2 * y + z) % 5 == 0:
            return T(slot, JLO)
        if (2 * x + y + 3 * z) % 7 == 0:
            return T(slot, JHI)
        return jit(slot, rnd, 0.08)
    return f


def resolve(col, palette=None):
    """Display colour of a texel: key colour (default look) or a recoloured one."""
    if col[0] != "T":
        return col
    _, slot, i = col
    if palette is None:
        return key(slot, i)
    base = hx(PALETTES[slot][palette.get(slot, 0)])
    return tuple(min(255, round(c * k)) for c, k in zip(base, SHADES[i]))


def greedy(V, palette=None, offset=(0, 0, 0)):
    """Greedy quads per region: [(region, axis, sign, plane, u0, v0, w, h, colours)]."""
    rects = []
    for region in sorted({r for _, r in V.values()}):
        vox = {p for p, (_, r) in V.items() if r == region}
        ys = [p[1] for p in vox]
        y0, y1 = min(ys), max(ys)
        for axis in range(3):
            ua, va = AXES[axis]
            for sign in (1, -1):
                planes = {}
                for p in vox:
                    n = list(p)
                    n[axis] += sign
                    if tuple(n) in vox:
                        continue
                    plane = p[axis] + (1 if sign > 0 else 0) + offset[axis]
                    if axis == 1:
                        mod = -2 if sign < 0 else 0
                    else:
                        mod = -1 if p[1] == y0 else (1 if p[1] == y1 and y1 - y0 >= 4 else 0)
                    planes.setdefault(plane, {})[(p[ua] + offset[ua], p[va] + offset[va])] = resolve(occlude(V[p][0], mod), palette)
                for plane, cells in planes.items():
                    todo = dict(cells)
                    for (u, v) in sorted(cells, key=lambda c: (c[1], c[0])):
                        if (u, v) not in todo:
                            continue
                        w = 1
                        while (u + w, v) in todo:
                            w += 1
                        h = 1
                        while all((u + i, v + h) in todo for i in range(w)):
                            h += 1
                        cols = [[todo.pop((u + i, v + j)) for i in range(w)] for j in range(h)]
                        rects.append((region, axis, sign, plane, u, v, w, h, cols))
    return rects


def atlas(rects):
    order = sorted(range(len(rects)), key=lambda i: -rects[i][7])
    size = 32
    while True:
        place, x, y, row, ok = {}, 0, 0, 0, True
        for i in order:
            w, h = rects[i][6] + 2, rects[i][7] + 2
            if x + w > size:
                x, y, row = 0, y + row, 0
            if y + h > size:
                ok = False
                break
            place[i] = (x + 1, y + 1)
            x += w
            row = max(row, h)
        if ok:
            break
        size *= 2
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    for i, (U, Vv) in place.items():
        w, h, cols = rects[i][6], rects[i][7], rects[i][8]
        for j in range(-1, h + 1):                                  # edge texels repeated into padding
            for k in range(-1, w + 1):
                img.putpixel((U + k, Vv + j), (*cols[min(max(j, 0), h - 1)][min(max(k, 0), w - 1)], 255))
    return img, place, size


def meshes(rects, place, region_pivot, name_of):
    """One Blockbench mesh per region; vertices relative to the region's bone pivot."""
    out = {}
    for i, (region, axis, sign, plane, u0, v0, w, h, _) in enumerate(rects):
        name, piv = name_of(region), region_pivot(region)
        mesh = out.setdefault(name, {"verts": {}, "faces": {}, "piv": piv, "region": region})
        ua, va = AXES[axis]
        corners = [(u0, v0), (u0 + w, v0), (u0 + w, v0 + h), (u0, v0 + h)]
        if sign < 0:
            corners.reverse()
        U, Vv = place[i]
        keys, uv = [], {}
        for (cu, cv) in corners:
            p = [0, 0, 0]
            p[axis], p[ua], p[va] = plane, cu, cv
            k = f"v{len(mesh['verts'])}"
            mesh["verts"][k] = [round((p[a] - piv[a]) * VOXEL, 4) for a in range(3)]
            uv[k] = [U + (cu - u0), Vv + (cv - v0)]
            keys.append(k)
        mesh["faces"][f"f{len(mesh['faces'])}"] = {"uv": uv, "vertices": keys, "texture": 0}
    return out


def bbmodel(name, meshes_by_name, img, size, groups, parent_of, animations=()):
    buf = io.BytesIO()
    img.save(buf, "PNG")
    elements = []
    for mname, m in meshes_by_name.items():
        elements.append({
            "name": mname, "color": 0, "origin": [c * VOXEL for c in m["piv"]], "rotation": [0, 0, 0],
            "shading": "flat", "export": True, "visibility": True, "locked": False,
            "render_order": "default", "allow_mirror_modeling": False,
            "vertices": m["verts"], "faces": m["faces"], "type": "mesh", "uuid": uid(f"mesh:{name}:{mname}"),
        })

    def node(g):
        kids = [node(c) for c, p, _ in groups if p == g]
        kids += [e["uuid"] for e in elements if parent_of(e["name"]) == g]
        return {"name": g, "uuid": uid(f"group:{name}:{g}"), "origin": [c * VOXEL for c in PIVOT_ALL[g]],
                "rotation": [0, 0, 0], "export": True, "isOpen": g in ("root", "body"), "children": kids}

    anims = []
    for aname, length, loop, tracks in animations:
        animators = {}
        for g, chans in sorted(tracks.items()):
            kfs = [{"channel": ch, "uuid": uid(f"kf:{aname}:{g}:{ch}:{t}"), "time": t,
                    "interpolation": "catmullrom" if aname in SMOOTH_CLIPS else "linear",
                    "color": -1, "data_points": [{"x": fmt(x), "y": fmt(y), "z": fmt(z)}]}
                   for ch, keyz in sorted(chans.items()) for t, (x, y, z) in keyz]
            animators[uid(f"group:{name}:{g}")] = {"name": g, "type": "bone", "keyframes": kfs}
        anims.append({"uuid": uid(f"anim:{aname}"), "name": aname, "loop": loop, "override": False,
                      "length": length, "snapping": 20, "selected": False, "animators": animators})
    roots = [g for g, p, _ in groups if p is None]
    return {
        "meta": {"format_version": "5.0", "model_format": "free", "box_uv": False},
        "name": name, "resolution": {"width": size, "height": size}, "elements": elements,
        "groups": [{"name": g, "uuid": uid(f"group:{name}:{g}"), "origin": [c * VOXEL for c in PIVOT_ALL[g]],
                    "rotation": [0, 0, 0], "export": True} for g, _, _ in groups],
        "outliner": [node(r) for r in roots] + [e["uuid"] for e in elements if parent_of(e["name"]) is None],
        "textures": [{"name": f"{name}.png", "uuid": uid(f"tex:{name}"), "internal": True, "width": size,
                      "height": size, "uv_width": size, "uv_height": size,
                      "source": "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()}],
        "animations": anims,
    }


PIVOT_ALL = dict(PIVOT)


def fmt(v):
    v = round(v, 2)
    return str(int(v)) if v == int(v) else str(v)


# ------------------------------------------------------------------ animations (body file only)
def sampled(length, fn, step=0.05):
    n = round(length / step)
    tracks = {}
    for k in range(n + 1):
        for g, chans in fn(2 * math.pi * (k % n) / n).items():
            for ch, val in chans.items():
                tracks.setdefault(g, {}).setdefault(ch, []).append((round(k * step, 4), val))
    return tracks


def keyed(frames):
    pairs = {(g, ch) for _, fr in frames for g, chs in fr.items() for ch in chs}
    tracks = {}
    for g, ch in pairs:
        for t, fr in frames:
            tracks.setdefault(g, {}).setdefault(ch, []).append((t, fr.get(g, {}).get(ch, (0, 0, 0))))
    return tracks


pos = lambda v: max(0.0, v)


def walk(p):
    s, c = math.sin(p), math.cos(p)
    return {"root": {"position": (0, -0.5 * s * s, 0)}, "body": {"rotation": (-2, 5 * s, 2 * s)},
            "head": {"rotation": (2, -5 * s, -1.5 * s)},
            "leg_r": {"rotation": (38 * s, 0, 0)}, "leg_l": {"rotation": (-38 * s, 0, 0)},
            "shin_r": {"rotation": (-40 * pos(c), 0, 0)}, "shin_l": {"rotation": (-40 * pos(-c), 0, 0)},
            # a forward-swinging arm also comes in across the body (z), the torso rolls over the
            # stance leg and the head counter-rolls (workshop study: walk cycles)
            "arm_r": {"rotation": (-30 * s, 0, 3 + 6 * s)}, "arm_l": {"rotation": (30 * s, 0, -3 + 6 * s)},
            "forearm_r": {"rotation": (12 + 18 * pos(-s), 0, 0)}, "forearm_l": {"rotation": (12 + 18 * pos(s), 0, 0)}}


def run(p):
    s, c = math.sin(p), math.cos(p)
    return {"root": {"position": (0, 0.8 - 1.6 * s * s, 0)}, "body": {"rotation": (-14, 8 * s, 0)},
            "head": {"rotation": (12, -8 * s, 0)},
            "leg_r": {"rotation": (52 * s, 0, 0)}, "leg_l": {"rotation": (-52 * s, 0, 0)},
            "shin_r": {"rotation": (-15 - 75 * pos(c), 0, 0)}, "shin_l": {"rotation": (-15 - 75 * pos(-c), 0, 0)},
            "arm_r": {"rotation": (-55 * s, 0, 6)}, "arm_l": {"rotation": (55 * s, 0, -6)},
            "forearm_r": {"rotation": (80, 0, 0)}, "forearm_l": {"rotation": (80, 0, 0)}}


def idle(p):
    s = math.sin(p)
    return {"body": {"rotation": (1.2 * s, 0, 0)}, "head": {"rotation": (-1.5 * s, 0, 0)},
            "arm_r": {"rotation": (0, 0, 3 + 1.5 * s)}, "arm_l": {"rotation": (0, 0, -3 - 1.5 * s)},
            "forearm_r": {"rotation": (10, 0, 0)}, "forearm_l": {"rotation": (10, 0, 0)}}


# Jump in three clips (start / airborne loop / land): the air time is set by the simulation.
CROUCH = {"root": {"position": (0, -2, 0)}, "body": {"rotation": (-18, 0, 0)}, "head": {"rotation": (10, 0, 0)},
        "leg_r": {"rotation": (40, 0, 0)}, "leg_l": {"rotation": (40, 0, 0)},
        "shin_r": {"rotation": (-70, 0, 0)}, "shin_l": {"rotation": (-70, 0, 0)},
        "arm_r": {"rotation": (-45, 0, 6)}, "arm_l": {"rotation": (-45, 0, -6)},
        "forearm_r": {"rotation": (15, 0, 0)}, "forearm_l": {"rotation": (15, 0, 0)}}
TAKEOFF = {"root": {"position": (0, 0.5, 0)}, "body": {"rotation": (4, 0, 0)}, "head": {"rotation": (-6, 0, 0)},
           "leg_r": {"rotation": (-6, 0, 0)}, "leg_l": {"rotation": (-6, 0, 0)},
           "shin_r": {"rotation": (-6, 0, 0)}, "shin_l": {"rotation": (-6, 0, 0)},
           "arm_r": {"rotation": (150, 0, 12)}, "arm_l": {"rotation": (150, 0, -12)},
           "forearm_r": {"rotation": (10, 0, 0)}, "forearm_l": {"rotation": (10, 0, 0)}}


def airborne(lift):
    return {"body": {"rotation": (-6, 0, 0)},
            "leg_r": {"rotation": (50 + lift, 0, 0)}, "leg_l": {"rotation": (-12 + lift / 2, 0, 0)},
            "shin_r": {"rotation": (-80, 0, 0)}, "shin_l": {"rotation": (-35 - lift, 0, 0)},
            "arm_r": {"rotation": (95 + lift, 0, 28)}, "arm_l": {"rotation": (70 - lift, 0, -28)},
            "forearm_r": {"rotation": (25, 0, 0)}, "forearm_l": {"rotation": (25, 0, 0)}}


JUMP_START = keyed([(0.0, {}), (0.1, CROUCH), (0.2, TAKEOFF)])
JUMP_LOOP = keyed([(0.0, airborne(0)), (0.3, airborne(6)), (0.6, airborne(0))])
# Land: absorb, overshoot slightly up, then settle (workshop study: ends of motions settle).
SETTLE = {"root": {"position": (0, 0.4, 0)}, "body": {"rotation": (3, 0, 0)},
          "leg_r": {"rotation": (-4, 0, 0)}, "leg_l": {"rotation": (-4, 0, 0)},
          "shin_r": {"rotation": (-3, 0, 0)}, "shin_l": {"rotation": (-3, 0, 0)},
          "arm_r": {"rotation": (5, 0, 4)}, "arm_l": {"rotation": (5, 0, -4)}}
LAND = keyed([(0.0, airborne(0)), (0.08, CROUCH), (0.2, SETTLE), (0.35, {})])
# Right arm only: layered over locomotion with a bone mask. Fast wind-up, a held beat at the top,
# a snappy strike (contact at 0.24 s = the server's break tick) and a slower recovery.
BREAK = keyed([
    (0.0, {"arm_r": {"rotation": (40, 0, 0)}, "forearm_r": {"rotation": (20, 0, 0)}}),
    (0.08, {"arm_r": {"rotation": (150, 8, 0)}, "forearm_r": {"rotation": (35, 0, 0)}}),
    (0.16, {"arm_r": {"rotation": (155, 8, 0)}, "forearm_r": {"rotation": (38, 0, 0)}}),
    (0.24, {"arm_r": {"rotation": (25, -12, 0)}, "forearm_r": {"rotation": (0, 0, 0)}}),
    (0.45, {"arm_r": {"rotation": (40, 0, 0)}, "forearm_r": {"rotation": (20, 0, 0)}}),
])


def pose(**over):
    """Idle base pose with attitude (head down and turned, asymmetric arms, toes out), plus overrides."""
    base = {"head": (3, -4, 0), "body": (0, 0, 1), "arm_r": (0, 0, 4), "arm_l": (2, 0, -6),
            "forearm_r": (12, 0, 0), "forearm_l": (8, 0, 0), "leg_r": (0, -6, 0), "leg_l": (0, 8, 0)}
    base.update(over)
    return {g: {"rotation": r} for g, r in base.items()}


# Breathing with irregular key times and a near-hold, so it never reads as a metronome.
IDLE = keyed([
    (0.0, pose()),
    (1.1, pose(body=(-1.5, 0, 1), head=(1.5, -4, 0), arm_r=(0, 0, 5.5), arm_l=(2, 0, -7.5))),
    (1.6, pose(body=(-1.2, 0, 1), head=(2, -3.5, 0), arm_r=(0, 0, 5), arm_l=(2, 0, -7))),
    (2.5, pose()),
])
SMOOTH_CLIPS = {"idle", "jump_start", "jump_loop", "land", "break"}  # few keys: catmullrom curves
ANIMS = [("idle", 2.5, "loop", IDLE), ("walk", 0.45, "loop", sampled(0.45, walk)),
         ("run", 0.45, "loop", sampled(0.45, run)), ("jump_start", 0.2, "once", JUMP_START),
         ("jump_loop", 0.6, "loop", JUMP_LOOP), ("land", 0.35, "once", LAND), ("break", 0.45, "loop", BREAK)]

# ------------------------------------------------------------------ build everything
body = build_body()
PARTS = [build_face("default", stubble=True), build_face("clean", stubble=False),
         build_hair_messy(), build_hair_buzz(), build_hair_long(), build_hair_ponytail(),
         build_tunic(), build_trousers(), build_boots()]
DEFAULTS = {"face": "default", "hair": "messy", "shirt": "tunic", "pants": "trousers", "boots": "ankle"}

stats = {}
for m in [body] + PARTS:
    rects = greedy(m.V)
    img, place, size = atlas(rects)
    ms = meshes(rects, place, lambda r: PIVOT[REGION_BONE[r]], lambda r: r)
    parent = lambda mesh_name: REGION_BONE[mesh_name]
    doc = bbmodel(m.name, ms, img, size, BONES, parent, ANIMS if m is body else ())
    rel = "body.bbmodel" if m is body else os.path.join(m.category, f"{m.name}.bbmodel")
    path = os.path.join(CONTENT, "models", "humanoid", rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    write_if_changed(path, json.dumps(doc, indent=1))
    stats[rel] = (len(m.V), 2 * len(rects), size)

# ------------------------------------------------------------------ humanoid.ron
def ron_str(s):
    return '"' + s + '"'


lines = [
    "// Generated by tools/voxel_models/humanoid.py: edit the builder, not this file.",
    "// Modular humanoid of the core pack: skeleton, tint slots, key colours, palettes and parts.",
    "(",
    '    skeleton: "models/humanoid/body.glb",',
    "    bones: [" + ", ".join(ron_str(b) for b, _, _ in BONES if not b.endswith("_slot") and not b.startswith("item_") and b != "hair_tail") + "],",
    "    // Not animated by clips: the client drives them with a spring after the animation graph.",
    '    secondary_bones: ["hair_tail"],',
    "    attach_points: [" + ", ".join(ron_str(b) for b, _, _ in BONES if b.endswith("_slot") or b.startswith("item_")) + "],",
    "    // Region -> bone. A mesh is named after its region; body.glb holds the regions of the bare",
    "    // body, parts hold their own (face, hair...) and list the body regions they hide.",
    "    regions: {" + ", ".join(f"{ron_str(r)}: {ron_str(b)}" for r, b in REGION_BONE.items()) + "},",
    "    tint_slots: [" + ", ".join(ron_str(s) for s in SLOTS) + "],",
    "    // Texel colour -> (slot, shade). Final colour = palette colour x shade, per RGB channel.",
    "    key_colors: {",
]
for c, (s, i) in KEYS.items():
    lines.append(f'        "{to_hex(c)}": (slot: "{s}", shade: ({SHADES[i][0]}, {SHADES[i][1]}, {SHADES[i][2]})),')
lines += ["    },", "    // Closed palettes: players pick an index, never a free colour.", "    palettes: {"]
for s, cols in PALETTES.items():
    lines.append(f"        {ron_str(s)}: [" + ", ".join(ron_str(c) for c in cols) + "],")
lines += ["    },", "    parts: {"]
for m in PARTS:
    lines.append(f'        "{m.category}/{m.name}": (category: "{m.category}", '
                 f'model: "models/humanoid/{m.category}/{m.name}.glb", hides: [' +
                 ", ".join(ron_str(h) for h in m.hides) + "]),")
lines += ["    },",
          '    // Categories without an entry here may be left empty ("face" may not).',
          "    defaults: (",
          "        parts: {" + ", ".join(f'"{c}": "{c}/{n}"' for c, n in DEFAULTS.items()) + "},",
          "        colors: {" + ", ".join(f'"{s}": 0' for s in SLOTS) + "},",
          "    ),", ")", ""]
ron_path = os.path.join(CONTENT, "characters", "humanoid.ron")
os.makedirs(os.path.dirname(ron_path), exist_ok=True)
write_if_changed(ron_path, "\n".join(lines))

# ------------------------------------------------------------------ preview: assembled + recoloured
by_cat = {}
for m in PARTS:
    by_cat.setdefault(m.category, {})[m.name] = m
LOOKS = [
    ({"face": "default", "hair": "messy", "shirt": "tunic", "pants": "trousers", "boots": "ankle"}, {}),
    ({"face": "clean", "hair": "long", "shirt": "tunic", "pants": "trousers", "boots": "ankle"},
     {"skin": 1, "hair": 4, "eyes": 2, "shirt": 1, "pants": 2, "boots": 1}),
    ({"face": "clean", "hair": "ponytail", "shirt": "tunic", "pants": "trousers", "boots": "ankle"},
     {"skin": 4, "hair": 1, "eyes": 1, "shirt": 2, "pants": 3, "boots": 3}),
    ({"face": "default", "hair": "buzz", "pants": "trousers", "boots": "ankle"},
     {"skin": 2, "hair": 5, "eyes": 3, "pants": 4, "boots": 2}),
]
all_rects = []
for i, (parts, pal) in enumerate(LOOKS):
    chosen = [by_cat[c][n] for c, n in parts.items()]
    hidden = {h for p in chosen for h in p.hides}
    merged = {k: v for k, v in body.V.items() if v[1] not in hidden}
    for p in chosen:
        for k, v in p.V.items():
            merged[k] = (v[0], f"{p.category}:{v[1]}")
    off = ((i - (len(LOOKS) - 1) / 2) * 34, 0, 0)
    for r in greedy({k: v for k, v in merged.items()}, pal, tuple(round(o) for o in off)):
        all_rects.append((f"look{i}:{r[0]}",) + r[1:])
img, place, size = atlas(all_rects)
ms = meshes(all_rects, place, lambda r: (0, 0, 0), lambda r: r)
doc = bbmodel("humanoid_preview", ms, img, size, [], lambda n: None)
with open(os.path.join(SCRATCH, "humanoid_preview.bbmodel"), "w", encoding="utf-8") as fh:
    json.dump(doc, fh)

for rel, (nv, tris, size) in stats.items():
    print(f"{rel:28s} {nv:5d} voxels {tris:5d} tris  atlas {size}px")
