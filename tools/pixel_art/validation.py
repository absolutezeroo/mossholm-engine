"""Faults a machine can measure. It passes what is clean, never what is beautiful: only looking at the sheet does.

The limits come from Faithful 32x and its pack for mods, 969 items and 923 blocks measured on 2027-01-01: each item's
rule accuses at most 7 of a hundred of theirs. Those of a block accuse up to 17 of a hundred, nearly all of them faces
with a frame or a drawing (doors, machines): for such a face, say so in its `excused`."""
from clusters import doubled_corners, lone_pixels, opaque
from palette import to_oklch
from tiling import seam, standing_out

MOST_COLOURS = 16
MOST_LONE = 0.08
# Less than this beside its neighbours, a lone pixel is the grain of a cloth or of a powder.
FAINT = 0.045
MOST_DOUBLED = 7
MOST_SEAM = 1.25
MOST_STAIN = 0.14


def _light(pixel):
    return to_oklch("#%02x%02x%02x" % pixel[:3])[0]


def _outline(image):
    """Mean lightness of the edge towards the light, of the edge away from it, and of what is inside."""
    lit, unlit, inside = [], [], []
    for y in range(image.height):
        for x in range(image.width):
            if not opaque(image, x, y):
                continue
            tone = _light(image.getpixel((x, y)))
            away = not (opaque(image, x + 1, y) and opaque(image, x, y + 1))
            towards = not (opaque(image, x - 1, y) and opaque(image, x, y - 1))
            if away and towards:
                continue  # a string, a corner: too thin to have two sides
            if away:
                unlit.append(tone)
            elif towards:
                lit.append(tone)
            else:
                inside.append(tone)
    return [sum(part) / len(part) if part else None for part in (lit, unlit, inside)]


def _noise(image, kind):
    """The lone pixels that show: those that part from what is round them."""
    found = []
    for x, y in lone_pixels(image, wrap=kind == "block"):
        round_it = [(x + i, y + j) for i, j in ((1, 0), (-1, 0), (0, 1), (0, -1))]
        near = [_light(image.getpixel(at)) for at in round_it if opaque(image, *at)]
        if near and abs(_light(image.getpixel((x, y))) - sum(near) / len(near)) > FAINT:
            found.append((x, y))
    return found


def faults(image, kind):
    """What is wrong with the picture of an `item` or a `block`, in words; empty when nothing is."""
    found = []
    image = image.convert("RGBA")
    pixels = [(x, y) for y in range(image.height) for x in range(image.width) if opaque(image, x, y)]
    if not pixels:
        return ["nothing is drawn"]
    colours = {image.getpixel(at) for at in pixels}
    if len(colours) > MOST_COLOURS:
        found.append(f"{len(colours)} colours, {MOST_COLOURS} at most: keep the tones each material needs")
    lone = _noise(image, kind)
    if len(lone) > MOST_LONE * len(pixels):
        found.append(f"{len(lone)} lone pixels ({100 * len(lone) // len(pixels)} %), first ones {lone[:6]}: noise")
    if kind == "block":
        if (shown := seam(image)) > MOST_SEAM:
            found.append(f"the edge shows {shown:.2f} times as much as the strongest line inside: a seam")
        if (stain := standing_out(image)) > MOST_STAIN:
            found.append(f"one patch is {stain:.2f} lighter or darker than the whole: it is counted from block to block")
        return found
    if any(0 < image.getpixel(at)[3] < 255 for at in pixels):
        found.append("pixels half transparent: an item's edge is sharp, whatever is behind it")
    if len(doubled := doubled_corners(image)) > MOST_DOUBLED:
        found.append(f"{len(doubled)} corners doubled, at {doubled[:6]}: a thin line looks like stairs")
    lit, unlit, inside = _outline(image)
    if inside is not None:
        # An outline may run along the edge; what it should hold may not.
        cut = [(x, y) for x, y in pixels if (x in (0, image.width - 1) or y in (0, image.height - 1))
               and _light(image.getpixel((x, y))) > inside - 0.06]
        if len(cut) > 2:
            found.append(f"cut by the edge of the picture at {cut[:6]}")
    if None not in (lit, unlit) and unlit >= lit:
        found.append("the outline is not darker away from the light (lower right)")
    if None not in (unlit, inside) and unlit >= inside:
        found.append("the outline away from the light is not darker than what it holds: no volume")
    return found
