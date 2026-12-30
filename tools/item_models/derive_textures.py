"""Derives new material variants of the PrimitiveTools pack by recolouring one of its textures.

Usage: python -I tools/item_models/derive_textures.py [--check]

A derived variant reuses the meshes and UVs of a base material and gets its own texture: every
opaque texel is classified by colour (hue, saturation, value rules below), each class's colours are
sorted by value and remapped by value rank onto the class's new ramp, so the pack's hand-painted
structure (facets, chips, grain, highlights) is kept and only the material changes. A gamma below 1
lightens the mapped values, above 1 darkens them. Unmatched colours are kept as they are.

Writes content/mossholm_survival/assets/models/items/primitive_tools/source/<Variant>Tools.png. split_glb.py then
builds the per-tool .glb files from DERIVED (base material + texture + types). The derived
textures are modifications of the licensed pack: same licence, never committed (public repository).
"""
import colorsys, io, os, sys
from PIL import Image

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SOURCE = os.path.join(REPO, "content", "mossholm_survival", "assets", "models", "items", "primitive_tools", "source")


def hx(c):
    return tuple(int(c[i:i + 2], 16) for i in (1, 3, 5))


def ramp(*colours):
    return [hx(c) for c in colours]


# rule: (class name, predicate on (hue 0-360, saturation, value), new ramp dark -> light, gamma)
RECIPES = {
    # Forged iron on the sleeker Obsidian geometry: bright cool steel heads, dark leather straps
    # instead of copper lashings, oak shafts instead of charred ones. Bone and cream stay.
    "Iron": {
        "base": "Obsidian",
        "rules": [
            ("steel", lambda h, s, v: 230 <= h <= 290 and s >= 0.3,
             ramp("#2b2f38", "#3c424e", "#535a68", "#6b7381", "#8790a0", "#a6aebb", "#c6ccd5", "#e2e6eb"), 0.6),
            ("strap", lambda h, s, v: 10 <= h <= 35 and s >= 0.58 and v >= 0.3,
             ramp("#24160f", "#33211a", "#452e22", "#5a3d2c", "#6f4c37"), 1.0),
            ("oak", lambda h, s, v: 10 <= h <= 35 and s < 0.58 and v < 0.45,
             ramp("#3a2619", "#4d3322", "#62432d", "#78553a", "#8e6849"), 1.0),
        ],
    },
    # Knapped flint on the Vine geometry: dark glossy stone, caramel edges, rawhide lashings.
    "Flint": {
        "base": "Vine",
        "rules": [
            ("flint", lambda h, s, v: 190 <= h <= 260 and s >= 0.04,
             ramp("#151316", "#221e22", "#302a2c", "#403634", "#5a4840", "#7a5e4a", "#a07a58", "#cdb79e"), 2.2),
            ("rawhide", lambda h, s, v: 70 <= h < 190 and s >= 0.12,
             ramp("#3b2618", "#563a24", "#735034", "#8f6a45", "#ad8a5e", "#c7a77a"), 1.0),
        ],
    },
}


def value(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def derive(base_png, rules):
    img = Image.open(base_png).convert("RGBA")
    px = img.load()
    w, h = img.size
    groups = {name: set() for name, *_ in rules}

    def classify(c):
        hh, s, v = colorsys.rgb_to_hsv(*(x / 255 for x in c))
        for name, pred, *_ in rules:
            if pred(hh * 360, s, v):
                return name
        return None

    cls = {}
    for y in range(h):
        for x in range(w):
            c = px[x, y]
            if c[3] >= 128 and c[:3] not in cls:
                cls[c[:3]] = classify(c[:3])
                if cls[c[:3]]:
                    groups[cls[c[:3]]].add(c[:3])
    remap = {}
    for name, _, new, gamma in rules:
        cols = sorted(groups[name], key=value)
        if not cols:
            raise SystemExit(f"rule {name!r} matched no colour: check its predicate")
        lo, hi = value(cols[0]), value(cols[-1])
        for c in cols:
            t = ((value(c) - lo) / (hi - lo)) ** gamma if hi > lo else 0.5
            remap[c] = new[min(len(new) - 1, int(t * len(new)))]
    for y in range(h):
        for x in range(w):
            c = px[x, y]
            if c[3] >= 128 and c[:3] in remap:
                px[x, y] = (*remap[c[:3]], c[3])
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return buf.getvalue(), {name: len(g) for name, g in groups.items()}


def main():
    check = "--check" in sys.argv
    stale = 0
    for variant, recipe in RECIPES.items():
        data, counts = derive(os.path.join(SOURCE, recipe["base"] + "Tools.png"), recipe["rules"])
        out = os.path.join(SOURCE, variant + "Tools.png")
        same = os.path.exists(out) and open(out, "rb").read() == data
        if check:
            print(f"{'ok  ' if same else 'FAIL'} {variant}Tools.png" + ("" if same else ": stale, run without --check"))
            stale += not same
        elif not same:
            with open(out, "wb") as fh:
                fh.write(data)
        if not check:
            print(f"{variant}Tools.png from {recipe['base']}Tools.png: " +
                  ", ".join(f"{n} {k} colours" for k, n in counts.items()))
    sys.exit(1 if stale else 0)


if __name__ == "__main__":
    main()
