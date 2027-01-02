"""The shape of our items, in numbers, by family: how much of the slot a tool fills, how it leans, how dark its edge is. Measured on what the owner accepted and on
nothing else, so that a study never moves the limits it is judged by.

`approved.json` names those pictures, each with the digest of the one that was accepted; `profiles.json` holds the numbers, with the version of that list. Out of
them is something to look at, never a fault: an antler is no axe.

    python tools/pixel_art/profiles.py                   what each family measures
    python tools/pixel_art/profiles.py approve NAME...   the owner accepted these, as they are in the pack today: the list goes up by one version"""
import hashlib
import json
import math
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from drawing.shape import Shape, slid
from palette import to_oklch
from picture import ITEMS

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
APPROVED, KEPT = HERE / "approved.json", HERE / "profiles.json"
# The first that fits the name wins. What is in a family is held the same way, and fills the slot the same way.
FAMILIES = (("tool", r"axe|pickaxe|shovel|hoe|sword|hammer"), ("bow", r"bow"), ("vessel", r"bucket|bottle|potion|bowl|stew"), ("lump", r"raw_|coal|ingot"),
            ("food", r"apple|bread|egg|beef|pork|mutton|chicken|meat|venison|salmon|trout|sardine|kelp"), ("branch", r"antler|stick|arrow|feather|quill"))
# Two shapes that share this much of their pixels are one drawing: five axes of five metals say once what an axe is.
SAME = 0.9
# Fewer drawings than this say nothing of a family.
ENOUGH = 4
# The numbers that say what it is made of, and not what it is.
TONES = {"edge", "contrast", "colours", "doubled"}


def family(name):
    return next((one for one, says in FAMILIES if re.search(says, name)), None)


def digest(image):
    return hashlib.sha256(repr(image.size).encode() + image.convert("RGBA").tobytes()).hexdigest()


def outline(image):
    return Shape(np.array(image.convert("RGBA"))[..., 3] > 0)


def measures(image):
    """The numbers of an item. Places and sizes are shares of its picture, so that 16 and 64 pixels compare."""
    px = np.array(image.convert("RGBA"))
    shape, high, wide = Shape(px[..., 3] > 0), *px.shape[:2]
    y, x = np.nonzero(shape.mask)
    spread = np.cov(np.stack([x, y]).astype(float))
    weights, ways = np.linalg.eigh(spread)
    light = {tuple(tone): to_oklch("#%02x%02x%02x" % tuple(tone[:3]))[0] for tone in np.unique(px[shape.mask], axis=0)}
    tones = np.array([[light.get(tuple(at), np.nan) for at in row] for row in px])
    rim = shape.rim()
    return {
        "fill": len(shape) / (wide * high),
        "left": float(x.mean() / (wide - 1)),
        "down": float(y.mean() / (high - 1)),
        # How many times longer than wide, and which way: degrees from the level, 45 for what goes from the lower left to the upper right.
        "long": float(math.sqrt(max(weights[1], 1e-6) / max(weights[0], 1e-6))),
        "lean": float(math.degrees(math.atan2(-ways[1, 1], ways[0, 1])) % 180),
        "pieces": float(len(shape.parts())),
        # How much darker its edge is than what it holds.
        "edge": float(np.nanmean(tones[(shape - rim).mask]) - np.nanmean(tones[rim.mask])) if shape - rim else 0.0,
        "contrast": float(np.nanstd(tones)),
        "colours": float(len(light)),
        # Of its squares of 2 by 2 pixels, those of one colour: near 1, a picture of half the size was enlarged.
        "doubled": doubled(px),
    }


def doubled(px):
    """The share of the picture's 2 by 2 squares, drawn on at all, that are of one colour."""
    high, wide = px.shape[0] // 2 * 2, px.shape[1] // 2 * 2
    squares = px[:high, :wide].reshape(high // 2, 2, wide // 2, 2, 4).transpose(0, 2, 1, 3, 4).reshape(-1, 4, 4)
    squares = squares[(squares[..., 3] > 0).any(1)]
    return float((squares == squares[:, :1]).all((1, 2)).mean()) if len(squares) else 0.0


def overlap(one, other):
    """The share of their pixels two shapes have in common, at the best of the places a pixel apart."""
    return max(float((a := slid(one.mask, dx, dy) & other.mask).sum() / max(1, (slid(one.mask, dx, dy) | other.mask).sum())) for dx in (-1, 0, 1) for dy in (-1, 0, 1))


def read(path):
    return json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}


def references():
    """{name: picture} of what was accepted and is still in the pack as it was then; and the names of those that changed since."""
    held, changed = {}, []
    for name, seen in read(APPROVED).get("items", {}).items():
        path = REPO / f"{ITEMS}{name}.png"
        image = Image.open(path).convert("RGBA") if path.exists() else None
        if image is None or digest(image) != seen:
            changed.append(name)
        else:
            held[name] = image
    return held, changed


def write():
    """The numbers of each family: those of its shape over its drawings, each once; those of its tones over all its pictures, for a metal is not another."""
    held, _ = references()
    groups = {}
    for name, image in sorted(held.items()):
        if group := family(name):
            groups.setdefault(group, []).append((measures(image), outline(image)))
    families = {}
    for group, of in sorted(groups.items()):
        drawings = []
        for numbers, shape in of:
            if not any(overlap(shape, other) >= SAME for _, other in drawings):
                drawings.append((numbers, shape))
        if len(drawings) >= ENOUGH:
            families[group] = {"drawings": len(drawings), "pictures": len(of), **{
                key: [round(float(v), 3) for v in np.quantile([numbers[key] for numbers, _ in (of if key in TONES else drawings)], (0, 0.5, 1))] for key in of[0][0]}}
    KEPT.write_text(json.dumps({"version": read(APPROVED).get("version", 0), "families": families}, indent=1) + "\n", encoding="utf-8")
    return families


def approve(names):
    said = read(APPROVED) or {"version": 0, "items": {}}
    said["version"] += 1
    for name in names:
        said["items"][name] = digest(Image.open(REPO / f"{ITEMS}{name}.png").convert("RGBA"))
    said["items"] = dict(sorted(said["items"].items()))
    APPROVED.write_text(json.dumps(said, indent=1) + "\n", encoding="utf-8")
    return write()


# What is said of a number out of its family's, under and over. A tenth of the span is let go.
SAID = {"fill": ("fills less of the slot", "fills more of the slot"), "left": ("lies farther left", "lies farther right"), "down": ("lies higher", "lies lower"),
        "long": ("is stockier", "is longer and thinner"), "lean": ("lies more level", "stands more upright"), "edge": ("has a paler edge", "has a darker edge"),
        "contrast": ("has closer tones", "has tones farther apart")}
SLACK = 0.1


def apart(image, group):
    """What sets a picture apart from its family: [(the number, a sentence)]."""
    known = read(KEPT).get("families", {}).get(group)
    out = []
    for key, sentences in SAID.items() if known else ():
        (low, _, high), value = known[key], measures(image)[key]
        room = SLACK * (high - low)
        if not low - room <= value <= high + room:
            out.append((key, f"{sentences[value > high]} than any {group} accepted so far: {value:.2f}, they have {low:.2f} to {high:.2f}"))
    return out


def main(asked):
    families = approve(asked[1:]) if asked[:1] == ["approve"] and asked[1:] else write()
    _, changed = references()
    for group, numbers in families.items():
        print(f"{group:8} {numbers.pop('pictures'):3} pictures, {numbers.pop('drawings'):2} drawings  " + "  ".join(f"{key} {low:.2f} {middle:.2f} {high:.2f}" for key, (low, middle, high) in numbers.items()))
    if changed:
        print(f"accepted once, and another picture since: {' '.join(changed)}")


if __name__ == "__main__":
    main(sys.argv[1:])
