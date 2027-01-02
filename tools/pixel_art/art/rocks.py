"""The rocks. Each is a relief that light falls on (`relief.py`), made as the rock was: stone is low beds one over
the other; andesite a fine paste that parts along slanting cracks, pale where the light takes their lips; diorite and granite are
crystals one against the other, small and pale in one, large and red with flecks of quartz and mica in the other; calcite is smooth
slanting swellings; tuff is ash pressed into slanting lenses.

The first ones were flat patches of tone laid side by side. The owner saw at once that Faithful's were better: they had relief. Their ores: `lodes.py`."""
import numpy as np

import relief as R
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"


def _bend(much, wide, seed=1):
    return much * R.rough(seed, wide), much * R.rough(seed + 1, wide)


def _own(points, tones, seed):
    """What the matter of each crystal is, lighter or darker of itself."""
    return np.random.default_rng(seed).choice(tones, len(points))


def _stone():
    beds = R.lenses(30, 320, (1.5, 3.6), (0.7, 1.3), 0, (0, 0.5 * R.rough(120, 5, 2))) + 0.3 * R.rough(80, 1.5, 0.7)
    return R.toned(R.lit(beds, 0, 0.8, 1.1, 1.0), ("#67676a", "#747476", "#7f8081", "#8f8f8f"), (7, 29, 48, 16))


# Where andesite parts: each a broken line that climbs to the right, none as long as the block, or it is counted.
PARTS = (((2, 6), (7, 5), (11, 3)), ((13, 11), (19, 9), (26, 7)), ((-5, 14), (1, 13), (6, 11)), ((7, 20), (13, 18), (18, 17)), ((21, 17), (26, 15), (31, 14)),
         ((17, 26), (23, 24), (30, 22)), ((-2, 27), (4, 26), (9, 24)), ((8, 32), (13, 31), (18, 29)), ((22, 33), (27, 32), (30, 31)), ((20, 2), (23, 1), (27, 1)),
         ((9, 13), (11, 14), (13, 14)))


def _andesite():
    paste = 0.75 * R.lenses(14, 170, (1.8, 4.5), (0.7, 1.3), -14)
    return R.toned(R.lit(paste - 2.6 * R.cracks(PARTS, 0.7, _bend(0.35, 3)), 0, 0.9, 0.8),
                   ("#66676a", "#737477", "#7f8083", "#8b8c8f", "#9b9c9b", "#b0b0a4"), (4, 16, 35, 30, 10, 5))


def _diorite():
    points = R.seeds(5, 7, 8, 0.42)
    hump, which, joint = R.lumps(points, bend=_bend(0.9, 1.6))
    own = _own(points, (-0.8, -0.2, -0.2, 0.2, 0.3, 0.4), 3)[which]
    return R.toned(R.lit(R.soft(1.1 * np.minimum(joint, 2) + 3.2 * hump, 0.45), R.soft(own, 0.5), 0.9, 1.0),
                   ("#7c7d7f", "#919294", "#a6a5a6", "#bebfc1", "#d0cfce", "#e8e8e7"), (3, 11, 23, 22, 24, 17))


def _granite():
    points = R.seeds(9, 4, 5, 0.42)
    hump, which, joint = R.lumps(points, turn=-20, flat=1.2, bend=_bend(1.1, 2.2))
    own = _own(points, (-0.3, -0.1, 0.0, 0.1, 0.3), 2)[which]
    tile = R.toned(R.lit(R.soft(1.5 * np.minimum(joint, 1.7) + 4.5 * hump, 0.4) + 0.1 * R.rough(6, 0.8), own, 0.9, 0.75),
                   ("#4f362e", "#66483c", "#815747", "#936352", "#a16d59", "#af7d6a", "#c6a396"), (3, 7, 17, 26, 31, 15, 1))
    # Quartz and mica: two pixels at most, strewn evenly.
    for k, (x, y) in enumerate(R.seeds(31, 4, 5, 0.45)):
        x, y = int(x), int(y)
        if k % 5 in (0, 2):
            tile.put(x, y, 6)
            tile.put(x + 1, y, max(5, tile.get(x + 1, y)))
        elif k % 5 == 1:
            tile.put(x, y, 1)
            tile.put(x, y + 1, 2)
    return tile


def _calcite():
    hump, _, joint = R.lumps(R.seeds(12, 3, 4, 0.42), turn=-32, flat=1.5, bend=_bend(1.3, 2.5))
    planes = R.soft(0.6 * np.minimum(joint, 3) + 7 * hump, 0.9) + 0.45 * R.lenses(4, 60, (2, 4), (0.9, 1.8), -32)
    return R.toned(R.lit(planes, 0, 0.9, 0.5), ("#b2b4b3", "#c6c8c5", "#d8d9d4", "#e7e6df", "#f1f2ee", "#fdfdfb"), (5, 15, 26, 30, 17, 7))


def _tuff():
    pressed = R.lenses(19, 190, (1.9, 3.9), (1.0, 1.7), -30) + 0.3 * R.rough(3, 1.2, 1)
    return R.toned(R.lit(pressed, 0.2 * R.rough(8, 2), 1.0, 1.0), ("#4b4e46", "#5c5d53", "#696d6b", "#82817a", "#9c9e93"), (11, 29, 34, 21, 5))


ROCKS = {"stone": _stone, "andesite": _andesite, "diorite": _diorite, "granite": _granite, "calcite": _calcite, "tuff": _tuff}


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {rock: Picture(f"{BLOCKS}{rock}.png", lambda draw=draw: draw().image(), kind="block", beside=_at("dirt", f"{rock}_coal_ore" if rock != "stone" else "coal_ore"))
            for rock, draw in ROCKS.items()}
