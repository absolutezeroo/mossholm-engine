"""Faults a machine can measure. It passes what is clean, never what is beautiful: only looking at the sheet does.

The limits come from Faithful 32x and its pack for mods, 969 items and 923 blocks measured on 2027-01-01: each item's
rule accuses at most 7 of a hundred of theirs. Those of a block accuse up to 17 of a hundred, nearly all of them faces
with a frame or a drawing (doors, machines): such a one is a `face`, which is not asked to go on from block to block."""
import alike
import craft
import numpy as np

import matters
from clusters import doubled_corners, lone_pixels, opaque
from palette import to_oklch
from profiles import doubled as of_half_size
from rules import Fault
from tiling import seam, standing_out

MOST_COLOURS = 16
MOST_LONE = 0.08
# Less than this beside its neighbours, a lone pixel is the grain of a cloth or of a powder.
FAINT = 0.045
MOST_DOUBLED = 7
MOST_SEAM = 1.25
MOST_STAIN = 0.14
# Matters with a joint on their edge, as far as Faithful's go; and ores, whose lumps are meant to be seen.
SEAMS = {"planks": 1.5, "masonry": 3.5, "metal": 1.7}
STAINS = {"ore": 0.22}
MOST_SLOPE = 1.3
# The plainest item the owner accepted (an egg) has 0.35.
MOST_ENLARGED = 0.8
# Nine in ten of Faithful's items are under each, and nine in ten of their tools far under: 0.07 of crumbs.
MOST_CRUMBS = 0.12
MOST_STUTTER = 0.08
MOST_STACKED = 1.3
# What is too low, and too high, of each measure of `matters.JUDGED`.
SAID = {"contrast": ("its tones are closer", "its tones are farther apart"), "marks": ("its marks are smaller", "its marks are larger"),
        "way": ("its marks stand more", "its marks lie more level")}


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
    for x, y in lone_pixels(image, wrap=kind in ("block", "face")):
        round_it = [(x + i, y + j) for i, j in ((1, 0), (-1, 0), (0, 1), (0, -1))]
        near = [_light(image.getpixel(at)) for at in round_it if opaque(image, *at)]
        if near and abs(_light(image.getpixel((x, y))) - sum(near) / len(near)) > FAINT:
            found.append((x, y))
    return found


def faults(image, kind, name=""):
    """What is wrong with the picture of an `item`, a `block` (a matter that goes on from block to block), a `face` (one
    with a frame or a drawing) or a `plant`, in words that know their rule; empty when nothing is. `name`: its matter is known
    by it, and some are judged by other limits."""
    found, matter = [], (matters.matter(name) or ("",))[0]
    image = image.convert("RGBA")
    pixels = [(x, y) for y in range(image.height) for x in range(image.width) if opaque(image, x, y)]
    if not pixels:
        return [Fault("nothing_drawn", "nothing is drawn")]
    colours = {image.getpixel(at) for at in pixels}
    if len(colours) > MOST_COLOURS:
        found.append(Fault("excessive_palette", f"{len(colours)} colours, {MOST_COLOURS} at most: keep the tones each material needs", len(colours)))
    lone = _noise(image, kind)
    if len(lone) > MOST_LONE * len(pixels):
        share = len(lone) / len(pixels)
        found.append(Fault("isolated_pixels", f"{len(lone)} lone pixels ({100 * share:.0f} %), first ones {lone[:6]}: noise", share))
    if kind == "block":
        if (shown := seam(image)) > SEAMS.get(matter, MOST_SEAM):
            found.append(Fault("visible_seam", f"the edge shows {shown:.2f} times as much as the strongest line inside: a seam", shown))
        if (stain := standing_out(image)) > STAINS.get(matter, MOST_STAIN):
            found.append(Fault("repeated_landmark", f"one patch is {stain:.2f} lighter or darker than the whole: it is counted from block to block", stain))
    if kind != "item":
        return found
    if (share := of_half_size(np.array(image))) > MOST_ENLARGED:
        found.append(Fault("enlarged", f"{100 * share:.0f} % of its squares of 2 by 2 pixels are of one colour: drawn at half this size, and enlarged", share))
    if soft := sum(0 < image.getpixel(at)[3] < 255 for at in pixels):
        found.append(Fault("incorrect_transparency", "pixels half transparent: an item's edge is sharp, whatever is behind it", soft))
    if len(doubled := doubled_corners(image)) > MOST_DOUBLED:
        found.append(Fault("doubled_corners", f"{len(doubled)} corners doubled, at {doubled[:6]}: a thin line looks like stairs", len(doubled)))
    lit, unlit, inside = _outline(image)
    if inside is not None:
        # An outline may run along the edge; what it should hold may not.
        cut = [(x, y) for x, y in pixels if (x in (0, image.width - 1) or y in (0, image.height - 1))
               and _light(image.getpixel((x, y))) > inside - 0.06]
        if len(cut) > 2:
            found.append(Fault("cut_by_edge", f"cut by the edge of the picture at {cut[:6]}", len(cut)))
    if None not in (lit, unlit) and unlit >= lit:
        found.append(Fault("broken_outline", "the outline is not darker away from the light (lower right)", unlit - lit))
    if None not in (unlit, inside) and unlit >= inside:
        found.append(Fault("no_volume", "the outline away from the light is not darker than what it holds: no volume", unlit - inside))
    return found


def crafted(image):
    """What a practised hand would go over again in an item."""
    return [Fault(rule, text.format(value), value) for rule, value, most, text in (
        ("crumbled", craft.crumbs(image), MOST_CRUMBS, "{:.0%} of it is in patches of one or two pixels: gather them (`tidy.swept`)"),
        ("stuttering_curve", craft.jagged(image), MOST_STUTTER, "{:.0%} of the steps of its outline go against those beside them"),
        ("stacked_tones", craft.stacked(image), MOST_STACKED, "{:.1f} pairs of runs in a hundred pixels begin and end together: move one end by a pixel")) if value > most]


def warnings(image, name):
    """What sets the face of a block apart from those of its matter: it may be right, and is to be looked at and answered."""
    found, known = [], matters.matter(name)
    if not known or known[1] != "block":
        return found
    held, measured = matters.ranges().get(known[0]), matters.measures(image)
    for key, (low_rule, high_rule) in matters.JUDGED.items() if held else ():
        low, _, high = held[key]
        room = matters.SLACK * max(high - low, 1e-3)
        value = measured[key]
        if value < low - room:
            found.append(Fault(low_rule, f"{SAID[key][0]} than those of {known[0]}: {value:.2f}, they have {low:.2f} to {high:.2f}", low - value))
        elif value > high + room:
            found.append(Fault(high_rule, f"{SAID[key][1]} than those of {known[0]}: {value:.2f}, they have {low:.2f} to {high:.2f}", value - high))
    if measured["slope"] > MOST_SLOPE:
        found.append(Fault("artificial_gradient", f"one half is lighter than the other by {measured['slope']:.1f} times its contrast", measured["slope"]))
    if held and measured["far"] < held["far"][0] * (1 - matters.SLACK):
        found.append(Fault("lost_at_distance", f"{100 * measured['far']:.0f} % of its contrast is left from afar, {100 * held['far'][0]:.0f} at least for {known[0]}", held["far"][0] - measured["far"]))
    found += [Fault("too_alike", f"its drawing is {share:.2f} that of `{near}`", share, near) for share, near in alike.nearest(image, name) if share >= alike.SAME]
    return found
