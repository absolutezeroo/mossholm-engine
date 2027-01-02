"""What moves by itself: the belt that carries, the fan, and the lamp of resin that breathes.

A belt is one drawing seen by its neighbours: straight or bent; where another comes in by its side, its look lays the end of a straight one there
(`conveyor_belt.ron`). Both are cut from the same belt (`_hide`), which runs two
pixels a picture on each, so that nothing jumps from one block to the next."""

import numpy as np
from PIL import Image

from art.machines import BLOCKS, FULL
from growth import painted as tones_of, strip
from picture import Picture
from rules import Excuse
from workshop import MIDDLE, MOST, SIDE, Work, X, Y, boards, panel, round_, uneven, within


# The belt: straps of worn hide sewn end to end with waxed thread, one a block.
HIDE = ("#43211a", "#5f3223", "#7b412c", "#934f35", "#a65e40", "#ba7250", "#d08f69")
THREAD = ("#a87b50", "#dcb684")


def _hide(along, across, wide=1.0):
    """The belt's colours at places of it: `along` the way it runs, in pixels, and `across` it from the left of the block. The same again every 32.
    `wide`: how many pixels of the picture one of the belt's takes there, less than one on the inner side of a bend: a seam and a stitch stay as
    thick as elsewhere, or they would close up there."""
    wide = np.broadcast_to(wide, along.shape)
    x, y = np.clip(np.floor(across), 0, SIDE - 1).astype(int), np.floor(along).astype(int) % SIDE
    worn = 3.35 + (0.5 * uneven(601, 4.5, 4.5) + 0.42 * uneven(603, 1.1, 1.1))[y, x]
    # It is a little round between its edges, and lit from the left.
    worn -= np.select([across < 4, across < 5, across >= 28, across >= 26.5], (1.3, 0.4, 1.9, 0.8), 0)
    past, left = along % SIDE * wide, (SIDE - along % SIDE) * wide
    # The end of a strap lies over the next: its edge is pale, and its shade under it.
    worn = np.select([left <= 1, past < 1, past < 2], (np.full(worn.shape, 0.6), worn + 1.7, worn + 0.6), worn)
    belt = np.array(tones_of(worn, HIDE))
    # The thread: a line of long stitches along both edges, and a lacing over the seam. Where a bend draws it together, every other stitch is left.
    every = np.where(wide < 0.62, 8, 4)
    hem = ((abs(across - 6) < 0.5) | (abs(across - 25) < 0.5)) & ((along % every) * wide >= 1) & (past >= 3) & (left > 3)
    laced = ((past < 2) | (left <= 2)) & (x % 4 == 1) & (across > 4) & (across < 28)
    for mark, tone in ((hem, 0), (laced, 1)):
        belt[mark] = np.array(tones_of(np.full(worn.shape, tone), THREAD))[mark]
    return belt


def _running(still, belts, frames=16):
    """The pictures of a belt that runs two pixels a picture. `belts`: where each part of it shows, how far along it each pixel is, and across, and
    `wide` as for `_hide`."""
    out = []
    for k in range(frames):
        image = np.array(still)
        for there, along, *across in belts:
            image[there] = _hide(along - 2 * k, *across)[there]
        out.append(Image.fromarray(image))
    return strip(out)


def _bed(upright=True):
    """The wood the belt lies in, as old as it: its grain runs along, and nothing else is on it. Only its edges show."""
    bed = Work("old wood", 3.6)
    grain = (0.7, 7) if upright else (7, 0.7)
    return bed.add(bed.there, 0.75 * uneven(611, *grain) + 0.3 * uneven(613, 1.2, 1.2))


def _belt_top():
    """A strip of wood on each side stands still, and the belt runs down between them, in their shade."""
    bed = _bed().add((X == 0) | (X == 30), 0.9).add((X == 1) | (X == 31), -0.5).plate(2, 0, 2, 31, "old wood", 0, 0, 0).plate(29, 0, 29, 31, "old wood", 0, 0, 0)
    return _running(bed.image(), [(within(3, 0, 28, 31), Y, X)])


def _belt_bend():
    """The belt comes in by the left and leaves by the bottom: all of it turns about the corner between them, the wood on both sides as well."""
    far, way = np.hypot(X + 0.5, Y - 31.5), np.degrees(np.arctan2(31.5 - Y, X + 0.5))
    bed = _bed(upright=False).add((Y == 0) | (X == 31), 0.5).add((far >= 30) & (far < 31), 0.9)
    bed.lay((far >= 2) & (far < 30), "old wood", 0)
    # Every picture of it moves a sixteenth of the bend: two pixels of the belt, as on the straight.
    return _running(bed.image(), [((far >= 3) & (far < 29), 32 * (90 - way) / 90, far - 0.5, np.pi * far / 64)])


def _belt_side():
    """Under the belt, old planks; the four last rows are all that is seen from the side: the board that holds the belt."""
    work = boards(Work("old wood", 3.4), 0, 0, 31, 27, (6, 13, 20, 27), 617, 1.0, tone=3.4, matter="old wood")
    work.lay(within(0, 28, 31, 31), "old wood", 3.5 + 0.8 * uneven(619, 8, 0.6) + 0.3 * uneven(621, 1.5, 1))
    work.add(within(0, 28, 31, 28), 1.5).add(within(0, 31, 31, 31), -1.8)
    return work.image()


def _fan_front(frames=8):
    """Four blades of copper in a ring of iron. A quarter of a turn in all its pictures, for the blades are alike."""
    far, way = np.hypot(X - MIDDLE, Y - MIDDLE), np.degrees(np.arctan2(Y - MIDDLE, X - MIDDLE))
    out = []
    for k in range(frames):
        work = panel(FULL, 41).lay(round_(13.2), "stone", 0.6).lay(round_(12.6), "iron", 4.0, 2.4, 1).lay(round_(10.7), "void", 1.2)
        # A blade is wide at its end, and twisted: pale where it leads, dark where it trails.
        part = (way - 90 * k / frames - 1.6 * far) % 90
        blade = (far < 10.3) & (far > 2) & (part < 52)
        aslant = np.cos(np.radians(way - 225))
        work.lay(blade, "copper", 2.4 + 2.9 * part / 52 + 0.7 * aslant + 0.5 * (far > 9)).lay(blade & (part > 45), "copper", 6.6)
        work.lay(round_(3.6), "void", 0.5).lay(round_(3.1), "iron", 4.6 + 1.3 * ((X + Y) < 30) - 1.2 * ((X + Y) > 33))
        for x, y in ((3, 3), (27, 3), (3, 27), (27, 27)):
            work.rivet(x, y)
        out.append(work.image())
    return strip(out)


def _fan_side():
    """Where the air goes in: slats, and the shade between them."""
    work = panel(FULL, 43).plate(5, 7, 26, 25, "stone", 0.6, 0, 0).plate(6, 8, 25, 24, "iron", 4.0, 2.4).plate(8, 10, 23, 22, "void", 1, 0, 0)
    for y in (10, 13, 16, 19):
        work.plate(8, y, 23, y, "iron", 5.6, 1, 0).plate(8, y + 1, 23, y + 1, "iron", 3.2, 1, 0)
    return work.image()


RESIN = ("#8a3c0e", "#a94f13", "#c9671b", "#e28428", "#f2a23c", "#fcc058", "#ffdc84", "#fff3c0")


def _resin(seed=511):
    """How light each pixel of the lamp is, 0 to 7: resin round a flame, clear in its heart, in skins as it set, with the air it caught. No way up:
    its block turns it."""
    edge = np.minimum(np.minimum(X, Y), np.minimum(SIDE - 1 - X, SIDE - 1 - Y))
    far = ((abs(X - MIDDLE) / MIDDLE) ** 2.3 + (abs(Y - MIDDLE) / MIDDLE) ** 2.3) ** (1 / 2.3) + 0.045 * uneven(seed, 2.6, 2.6)
    # Each skin is paler on its inner side: the light comes from the heart.
    skins = np.clip(far, 0, 1.15) * 5.2
    tone = 7.2 - 1.12 * np.floor(skins) - 0.75 * (skins % 1) ** 2
    rng = np.random.default_rng(seed)
    for k in range(7):
        way, out = (k + rng.uniform(-0.3, 0.3)) * 2 * np.pi / 7, rng.uniform(7.5, 12)
        x, y = round(MIDDLE + out * np.cos(way)), round(MIDDLE + out * np.sin(way))
        wide = 1 if k % 2 else 0
        tone[y:y + 1 + wide, x:x + 1 + wide] += 2.2
        tone[y + 1 + wide, x:x + 2 + wide] -= 1.1
    return np.clip(np.select([edge == 0, edge == 1], (np.full(far.shape, 0.6), np.full(far.shape, 3.2)), tone), 0, 7)


def _amber():
    return tones_of(_resin(), RESIN, alpha=232)


def _amber_glow():
    """What shines in the dark: the heart whole, less and less of it outwards. Two pictures, one fainter: it breathes."""
    tone, out = _resin(), []
    for share in (1.0, 0.72):
        image = np.array(tones_of(tone, RESIN))
        image[..., 3] = (share * np.select([tone > 5.5, tone > 4.5, tone > 3.5, tone > 2.9], (232, 180, 110, 45), 0) * within(2, 2, 29, 29)).round()
        out.append(Image.fromarray(image))
    return strip(out)


def _played(name, frames, ms, more, start="together"):
    return (f"// How `{name}.png` moves (`TextureMeta` in crates/game_content/src/texture_meta.rs): {frames} frames.\n{more}"
            f"(\n    animation: (\n        frame_ms: {ms},\n        order: forward,\n        interpolate: false,\n        start: {start},\n    ),\n)\n")


def _glows(name):
    return (f"// What of `{name}.png` gives its own light (ADR 0022), and how it plays. Format: `TextureMeta` in\n// crates/game_content/src/texture_meta.rs. A slow breath, each lamp in"
            " its own time.\n(\n    animation: (frame_ms: 1600, interpolate: true, start: scattered),\n    // Both optional: percent of the image's alpha, and whether the"
            " block's tint colours it.\n    glow: (strength: 100, tinted: false),\n)\n")


RUNS = ("// Each shows the belt 2 pixels (1/16 of a block) further: at 25 ms a frame it moves at the 2.5 blocks per\n"
        "// second it `carries` at (blocks/conveyor_belt.ron). Change both together, and in both\n// `conveyor_belt_top*`, which play as one.\n")


def _picture(name, draw, kind, *near, **more):
    return Picture(f"{BLOCKS}{name}.png", draw, kind=kind, beside=tuple(f"{BLOCKS}{other}.png" for other in near), **more)


MATTERS = (Excuse("excessive_palette", "a machine is four or five matters in one face, and each has its own tones", most=MOST),)
PICTURES = {
    "conveyor_belt_top": _picture("conveyor_belt_top", _belt_top, "face", "conveyor_belt_side", "spruce_planks", meta=_played("conveyor_belt_top", 16, 25, RUNS)),
    "conveyor_belt_top_bend": _picture("conveyor_belt_top_bend", _belt_bend, "face", "conveyor_belt_top", "spruce_planks", meta=_played("conveyor_belt_top_bend", 16, 25, RUNS)),
    "conveyor_belt_side": _picture("conveyor_belt_side", _belt_side, "face", "conveyor_belt_top", "spruce_planks"),
    "fan_front": _picture("fan_front", _fan_front, "face", "fan_side", "furnace_side", excused=MATTERS,
                          meta=_played("fan_front", 8, 50, "// A quarter of a turn in all. `scattered`: fans side by side do not turn in step.\n", "scattered")),
    "fan_side": _picture("fan_side", _fan_side, "face", "fan_front", "furnace_side"),
    # One image for the six faces: each is turned by itself, and no two lamps show it alike.
    "amber_block": _picture("amber_block", _amber, "face", "redstone_lamp_on", "oak_planks"),
    "amber_block_glow": _picture("amber_block_glow", _amber_glow, "face", "amber_block", meta=_glows("amber_block")),
}
