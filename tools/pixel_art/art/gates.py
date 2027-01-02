"""The gates of the pack `examples_realms`: each says how one goes through it, for both lead away who touches them.

One is walked into: the mouth of a gallery, its timbers one behind the other and a lamp at the far end, the same from its four sides. The other is
stood on: two soles let into a slab, in a ring that shines while it is lit."""
import numpy as np

from art.machines import FULL, OVER_ARCH
from picture import Picture
from rules import Excuse
from workshop import MIDDLE, SIDE, Work, X, Y, boards, from_, inlay, panel, round_, uneven, within

FOLDER = "content/examples_realms/assets/textures/blocks/"
SURVIVAL = "content/mossholm_survival/assets/textures/blocks/"


def _timbers(work, x0, top, wide, tone, seed, height):
    """Two posts and the beam they bear, as far as the floor."""
    x1 = SIDE - 1 - x0
    for x in (x0, x1 - wide + 1):
        boards(work, x, top + wide, x + wide - 1, 31, [], seed + x, height, tone, "old wood", upright=True)
    boards(work, x0 - 1, top, x1 + 1, top + wide - 1, [], seed + 1, height + 0.6, tone + 0.7, "old wood")
    return work


def _mouth():
    """A gallery that goes into the rock: what is far is small, and lit by the lamp that waits there."""
    work = panel(OVER_ARCH, 211)
    work.lay(within(5, 8, 26, 31), "void", 1.2)
    # The walls and the floor of the gallery run to its end, and take more of the lamp as they near it.
    far = np.maximum(abs(X - MIDDLE), (19 - Y) * 1.15)
    far = np.maximum(far, (Y - 19) * 0.9)
    inside = within(8, 11, 23, 31)
    work.lay(inside, "lead", np.clip(4.6 - 0.42 * far, 0.2, 4) + 0.3 * uneven(212, 2, 1))
    _timbers(work, 9, 13, 2, 2.2, 213, 0.0)
    work.lay(within(12, 16, 19, 23), "lit amber", np.clip(6.4 - 0.75 * np.hypot(X - MIDDLE, Y - 19), 0, 7))
    floor = (Y >= 24) & (abs(X - MIDDLE) <= 4 + (Y - 24) * 0.55)
    work.lay(floor, "amber", np.clip(5.4 - 0.5 * (Y - 24), 1.2, 5.4))
    return _timbers(work, 4, 7, 4, 4.4, 214, 2.6).image()


def _roof():
    """The rock over the gallery, and the heads of its four beams."""
    work = panel(FULL, 221)
    for at in (4, 24):
        boards(work, 0, at, 31, at + 3, [], 222 + at, 2.4, 4.6, "old wood")
    for at in (4, 24):
        boards(work, at, 0, at + 3, 31, [], 223 + at, 3.0, 4.9, "old wood", upright=True)
    return work.image()


def _slab(seed):
    """Cut and polished, in one piece."""
    work = Work("pale", 4.0, 1.0)
    work.add(work.there, 0.5 * uneven(seed, 3.4, 1.0)).add(work.there, 0.2 * uneven(seed + 1, 1.2, 0.7))
    for place, tone in (((0, 0, 31, 0), 6), ((0, 0, 0, 31), 5.6), ((0, 31, 31, 31), 1.4), ((31, 0, 31, 31), 1.8)):
        work.plate(*place, "pale", tone, 1, 0)
    return work


# The left sole; the right one is the same in a mirror. The ball of the foot, its arch, then the heel set apart.
SOLE = (".aa..", "aaaa.", "aaaaa", "aaaaa", "aaaaa", ".aaaa", ".aaa.", "..aa.", ".....", ".aaa.", ".aaa.", ".aaa.", "..a..")


def _soles():
    mask = np.zeros((SIDE, SIDE), bool)
    for j, row in enumerate(SOLE):
        for i, letter in enumerate(row):
            if letter == "a":
                mask[9 + j, 9 + i] = mask[9 + j, 22 - i] = True
    return mask


def _glass(core, lit, seed):
    """The tones of glass let into stone: lit from behind it is pale at its `core` and keeps its hue at its edges; put out, it is dark."""
    if not lit:
        return 1.5 + 0.2 * uneven(seed, 3, 3)
    return np.where(core, 6.4, 3.6) + 0.15 * uneven(seed, 3, 3)


def _stand(lit):
    """Where to stand. Put out, the ring is dark glass in its groove."""
    work = _slab(231)
    ring, soles = round_(14.0) & ~round_(10.9), _soles()
    inlay(work, ring, "violet", _glass(round_(13.1) & ~round_(11.7), lit, 232))
    inlay(work, soles, "violet", _glass(from_(~soles) > 1.2, lit, 233))
    return work.image()


def _edge(lit):
    """The slab from its side: the same glass runs round it under the edge."""
    work = _slab(241)
    band = within(0, 6, 31, 9)
    work.lay(within(0, 5, 31, 5), "pale", 1.3).lay(band, "violet", _glass(within(0, 7, 31, 8), lit, 242)).lay(within(0, 10, 31, 10), "pale", 6.2)
    return work.add(within(0, 26, 31, 26), -1.8).add(within(0, 27, 31, 27), 1.0).image()


MATTERS = (Excuse("excessive_palette", "a gate is rock, timber and the light behind them in one face, and each has its own tones", most=40),)


def _picture(name, draw, *near):
    return Picture(f"{FOLDER}{name}.png", draw, kind="face", beside=tuple(f"{SURVIVAL}{other}.png" for other in near), excused=MATTERS if name == "quarry_gate_side" else ())


PICTURES = {name: _picture(name, draw, *near) for name, (draw, *near) in {
    "quarry_gate_side": (_mouth, "furnace_front", "cobblestone", "barrel_side"),
    "quarry_gate_top": (_roof, "furnace_top", "cobblestone", "barrel_top"),
    "trial_gate_top": (lambda: _stand(False), "smooth_stone", "furnace_top"),
    "trial_gate_top_on": (lambda: _stand(True), "smooth_stone", "furnace_top"),
    "trial_gate_side": (lambda: _edge(False), "smooth_stone", "furnace_side"),
    "trial_gate_side_on": (lambda: _edge(True), "smooth_stone", "furnace_side"),
    "trial_gate_bottom": (lambda: _slab(251).image(), "smooth_stone", "furnace_top"),
}.items()}
