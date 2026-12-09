"""Builds the iron tool series of the core pack (first five: pickaxe, axe, shovel, sword, hammer).

Usage: python -I tools/voxel_models/iron_tools.py
Writes content/core/models/items/iron/<tool>.bbmodel; export each to .glb from Blockbench.

Iron is the "forged" tier: straight shafts, leather-wrapped grips, iron ferrules, pommels and
sockets instead of rope lashings, clean bevelled edges instead of chipped stone. Scale and frame
follow the reference set (references/tool-style.md): 1 voxel = 1/16 block, long axis along Z with
the head towards -Z, blade or cutting edge towards -X, thickness along Y, origin 3 voxels above
the butt (bottom of the grip). Shafts are 3 x 3 voxels centred on X = Y = 0.
"""
import json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I drops the script dir
from voxlib import atlas, bbmodel, greedy, hx, meshes, write_if_changed  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(REPO, "content", "core", "models", "items", "iron")
VOXEL = 1.0                       # Blockbench units per voxel: 1/16 block, like the reference set
OFFSET = (-0.5, -0.5, 0)          # centres the 3 x 3 shaft on X = Y = 0

# Ramps, dark -> light. Iron leans cool; no pure black or white (skill rules).
IRON = [hx(c) for c in ("#22252d", "#343843", "#4a505c", "#626a77", "#7d8594", "#a2aab7", "#cbd2db")]
WOOD = [hx(c) for c in ("#4f3727", "#664833", "#7e5b40", "#977050", "#ad8762")]      # ash shaft
LEATHER = [hx(c) for c in ("#2f1d14", "#43291c", "#5a3826", "#734a33")]               # grip wrap
METAL = set(IRON)


class Tool:
    def __init__(self, name):
        self.name = name
        self.V = {}

    def fill(self, xs, ys, zs, col):
        for x in xs:
            for y in ys:
                for z in zs:
                    self.V[(x, y, z)] = (col(x, y, z) if callable(col) else col, "tool")

    def carve(self, xs, ys, zs):
        for x in xs:
            for y in ys:
                for z in zs:
                    self.V.pop((x, y, z), None)


def r(a, b):
    """Inclusive integer range, in either order."""
    return range(min(a, b), max(a, b) + 1)


# ------------------------------------------------------------------ shared parts
def wrap(x, y, z):
    """Leather strip wound around the grip: regular diagonal bands, a dark seam between turns."""
    return LEATHER[1] if (x + y - z) % 3 == 0 else LEATHER[2 if (x + y - z) % 3 == 1 else 3]


def handle(t, shaft_top, grip=(0, -5)):
    """Pommel at the butt (z 1..2), leather grip, iron ferrule above it, ash shaft up to shaft_top."""
    t.fill(r(-2, 2), r(-2, 2), r(1, 2), IRON[3])                       # pommel
    for x in (-2, 2):
        for y in (-2, 2):
            t.carve([x], [y], [2])                                      # rounded butt corners
    t.fill(r(-1, 1), r(-1, 1), r(*grip), wrap)                         # spiral leather wrap
    ferrule = min(grip) - 1
    t.fill(r(-2, 2), r(-2, 2), [ferrule], IRON[3])                      # iron ferrule
    grain = lambda x, y, z: WOOD[1] if (x - y) % 3 == 0 else (WOOD[3] if (x + y + z // 4) % 5 == 0 else WOOD[2])
    t.fill(r(-1, 1), r(-1, 1), r(ferrule - 1, shaft_top), grain)       # straight ash shaft


def socket(t, z0, z1):
    """Iron eye wrapped around the top of the shaft, with two rivet rows."""
    t.fill(r(-2, 2), r(-2, 2), r(z0, z1), IRON[3])
    for z in (z0 + 1, z1 - 1):
        for y in (-2, 2):
            t.V[(0, y, z)] = (IRON[5], "tool")                          # rivet heads


# ------------------------------------------------------------------ tools
def pickaxe():
    t = Tool("iron_pickaxe")
    handle(t, -12)
    socket(t, -16, -12)
    for x in list(r(-8, -3)) + list(r(3, 8)):                           # forged bar, tapering to two points
        far = abs(x) - 2                                                # 1 next to the socket .. 6 at the tip
        zs = r(-16, -13) if far <= 2 else (r(-15, -13) if far <= 4 else r(-14, -13))
        ys = r(-1, 1) if far <= 4 else [0]
        t.fill([x], ys, zs, IRON[4])
    t.fill([-8, 8], [0], r(-12, -11), IRON[5])                          # points curve towards the grip
    t.fill([-7, 7], [0], [-12], IRON[4])
    return t


def axe():
    t = Tool("iron_axe")
    handle(t, -12)
    socket(t, -16, -11)
    t.fill(r(3, 4), r(-1, 1), r(-15, -12), IRON[3])                     # poll (hammer back)
    t.fill(r(-4, -3), r(-1, 1), r(-15, -12), IRON[3])                   # cheek
    t.fill([-5], r(-1, 1), r(-16, -11), IRON[4])                        # blade, flaring like a fan
    t.fill([-6], r(-1, 1), r(-17, -10), IRON[4])
    t.fill([-7], [0], r(-18, -9), IRON[4])                              # thinning towards the edge
    t.fill([-8], [0], r(-18, -9), IRON[6])                              # honed cutting edge
    return t


def shovel():
    t = Tool("iron_shovel")
    handle(t, -11)
    t.fill(r(-1, 1), r(-1, 1), r(-13, -12), IRON[3])                    # iron neck
    t.fill(r(-3, 3), [0], r(-20, -14), IRON[4])                         # blade
    t.fill(r(-2, 2), [0], [-21], IRON[5])                               # rounded, brighter tip
    t.fill([0], r(-1, 1), r(-17, -14), IRON[5])                         # reinforcing spine
    return t


def sword():
    t = Tool("iron_sword")
    t.fill(r(-2, 2), r(-2, 2), r(1, 2), IRON[3])                        # pommel
    for x in (-2, 2):
        for y in (-2, 2):
            t.carve([x], [y], [2])
    t.fill(r(-1, 1), r(-1, 1), r(-3, 0), wrap)                          # grip
    t.fill(r(-4, 4), r(-1, 1), r(-5, -4), IRON[3])                      # straight crossguard
    t.fill([-4, 4], r(-1, 1), [-5], IRON[5])                            # guard tips catch the light
    blade = lambda x, y, z: IRON[2] if (x == 0 and y != 0 and -15 <= z <= -7) else IRON[4]
    t.fill([0], r(-1, 1), r(-17, -6), blade)                            # thick spine with a fuller
    t.fill([-1, 1], [0], r(-17, -6), IRON[4])
    t.fill([-2, 2], [0], r(-16, -6), IRON[6])                           # honed edges
    t.fill(r(-1, 1), [0], [-18], IRON[5])                               # point
    t.fill([0], [0], [-19], IRON[6])
    return t


def hammer():
    t = Tool("iron_hammer")
    handle(t, -11)
    t.fill(r(-3, 3), r(-2, 2), r(-15, -11), IRON[4])                    # head
    for x in r(-3, 3):                                                  # chamfer the long edges
        for y, z in ((-2, -15), (2, -15), (-2, -11), (2, -11)):
            t.carve([x], [y], [z])
    for x in (-2, 2):
        t.fill([x], r(-2, 2), r(-15, -11), IRON[2])                     # binding bands
    for x in (-3, 3):
        t.fill([x], r(-1, 1), r(-14, -12), IRON[5])                     # polished striking faces
    t.fill(r(-1, 1), r(-1, 1), [-16], IRON[1])                          # wedge through the head
    return t


# ------------------------------------------------------------------ bevels and output
def bevel(t):
    """Metal voxels on an outer edge (exposed on two perpendicular sides) or corner get one step
    lighter: the forged look, edges catching the light (workshop study: metal edges +0.06..0.08)."""
    out = dict(t.V)
    for p, (col, reg) in t.V.items():
        if col not in METAL:
            continue
        open_axes = set()
        for axis in range(3):
            for d in (-1, 1):
                q = list(p)
                q[axis] += d
                if tuple(q) not in t.V:
                    open_axes.add(axis)
        if len(open_axes) >= 2:
            out[p] = (IRON[min(len(IRON) - 1, IRON.index(col) + 1)], reg)
    t.V = out


def build(t):
    bevel(t)
    rects = greedy(t.V, lambda col, *_: col, OFFSET)
    img, place, size = atlas(rects)
    ms = meshes(rects, place, lambda region: (0, 0, 0), lambda region: t.name, VOXEL)
    doc = bbmodel(t.name, ms, img, size, [], {}, lambda mesh: None, VOXEL)
    write_if_changed(os.path.join(OUT, t.name.removeprefix("iron_") + ".bbmodel"), json.dumps(doc, indent=1))
    zs = [p[2] for p in t.V]
    print(f"{t.name:14s} {len(t.V):5d} voxels {2 * len(rects):4d} tris  "
          f"length {(max(zs) - min(zs) + 1) / 16:.2f} blocks  atlas {size}px")


TOOLS = [pickaxe(), axe(), shovel(), sword(), hammer()]
for tool in TOOLS:
    build(tool)

# Review-only preview: the tools side by side (git-ignored target dir).
preview = Tool("iron_preview")
for i, tool in enumerate(TOOLS):
    for (x, y, z), v in tool.V.items():
        preview.V[(x + 22 * i, y, z)] = v
rects = greedy(preview.V, lambda col, *_: col, OFFSET)
img, place, size = atlas(rects)
ms = meshes(rects, place, lambda region: (0, 0, 0), lambda region: "preview", VOXEL)
write_if_changed(os.path.join(REPO, "target", "voxel_models", "iron_preview.bbmodel"),
                 json.dumps(bbmodel("iron_preview", ms, img, size, [], {}, lambda mesh: None, VOXEL)))
