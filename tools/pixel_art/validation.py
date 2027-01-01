"""Faults a machine can measure. It passes what is clean, never what is beautiful: only looking at the sheet does.

The limits come from the pictures of Faithful that the pack uses (71 items and 18 blocks measured on 2027-01-01):
4 to 16 colours an item, at most 8 % of lone pixels, 7 doubled corners (loose straws), and a dark outline, lighter
towards the light."""
from clusters import doubled_corners, lone_pixels, opaque
from palette import to_oklch
from tiling import seam, standing_out

MOST_COLOURS = 16
MOST_LONE = 0.08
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
    lone = lone_pixels(image, wrap=kind == "block")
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
    cut = [(x, y) for x, y in pixels if x in (0, image.width - 1) or y in (0, image.height - 1)]
    if cut:
        found.append(f"touches the edge of the picture at {cut[:6]}: cut, or about to be")
    lit, unlit, inside = _outline(image)
    if None not in (lit, unlit) and unlit >= lit:
        found.append("the outline is not darker away from the light (lower right)")
    if None not in (unlit, inside) and unlit >= inside:
        found.append("the outline away from the light is not darker than what it holds: no volume")
    return found
