"""What is soft or frozen: snow, clay, mud, the three ices. They cover whole lands, so each is calm: tones close to one another, no joint all round
a piece (a paved floor), no light one counts from block to block. Each was picked among sixty by how little of it shows once laid again and again."""
import numpy as np

import relief as R
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"
# How opaque ice is, of 255: its block is drawn over what lies behind it.
CLEAR = 190


def _bend(much, wide, seed):
    return [much * R.rough(seed + k, wide) for k in (1, 2)]


def _snow(seed=57):
    """Fresh: small soft drifts, hardly blue in their hollows."""
    height = 0.9 * R.rough(seed, 3.4, 2.2) + 0.5 * R.rough(seed + 9, 1.5, 1.1) + 0.22 * R.rough(seed + 20, 0.8, 0.7)
    return R.toned(R.lit(height, 0, 0.8, 0.7, 1), ("#dce8f2", "#e9f1f8", "#f2f7fb", "#fafcfe", "#ffffff"), (6, 17, 29, 31, 17)).image()


def _clay(seed=19):
    """Close and smooth, smeared in short strokes."""
    height = R.soft(R.lenses(seed, 130, (2.6, 5), (1.1, 1.9), -14, (0, 0.8 * R.rough(seed + 5, 4))), 0.4) + 0.3 * R.rough(seed, 1.2, 0.9)
    return R.toned(R.lit(height, 0, 0.8, 0.8, 1), ("#9096a3", "#9ba1ae", "#a4aab7", "#adb3bf", "#bac0ca"), (7, 24, 38, 24, 7)).image()


def _mud(seed=48):
    """Trodden and wet: folds that run into one another, the sky faint on their upper side."""
    height = R.soft(R.lenses(seed, 110, (2.6, 5.5), (1.3, 2.3), -26, (0, 1.6 * R.rough(seed + 5, 4))), 0.6) + 0.25 * R.rough(seed, 1.4, 1)
    return R.toned(R.lit(height, 0, 0.85, 1, 1), ("#2f2827", "#39312f", "#433a38", "#4e4543", "#584f4e", "#635c5d"), (8, 24, 34, 24, 8, 2)).image()


def _ice(seed=1):
    """Clear: wide planes of light aslant."""
    height = R.soft(R.lenses(seed, 46, (4, 9), (1.1, 2.3), -40, (0, 0.7 * R.rough(seed + 3, 5))), 0.5)
    image = R.toned(R.lit(height, 0, 0.6, 0.6, 1), ("#84b2f4", "#90bcf7", "#9cc6fa", "#aad0fc", "#c2e0fe"), (8, 26, 36, 23, 7)).image()
    image.putalpha(CLEAR)
    return image


def _packed_ice(seed=11):
    """Pressed: aslant as ice is, closer, milky where it is bruised."""
    height = R.soft(R.lenses(seed, 120, (2.2, 5), (0.9, 1.7), -40, (0, R.rough(seed + 3, 4))), 0.3) + 0.35 * R.rough(seed, 1.6, 1.1)
    return R.toned(R.lit(height, 0, 0.8, 0.8, 1), ("#7aa6e8", "#88b4ef", "#97c1f4", "#a8cef8", "#bedefb", "#dcf0ff"), (7, 22, 33, 24, 11, 3)).image()


def _blue_ice(seed=39):
    """Old and deep: broad facets a tone apart, a light along an edge here and there."""
    points = R.seeds(seed, 5, 5, 0.48)
    hump, which, _ = R.lumps(points, turn=30, flat=1.5, corners=1.2, bend=_bend(0.8, 3, seed))
    own = np.random.default_rng(seed).permutation(np.linspace(-0.42, 0.42, len(points)))[which]
    return R.toned(R.lit(R.soft(1.9 * hump, 0.5) + 0.1 * R.rough(seed, 2, 1.2), own, 0.75, 0.25, 1),
                   ("#4d8eea", "#5b9bf0", "#69a8f5", "#7ab5f9", "#8dc2fb", "#b0d8fe"), (8, 25, 34, 23, 8, 2)).image()


def _picture(name, draw, *beside):
    return Picture(f"{BLOCKS}{name}.png", draw, kind="block", beside=tuple(f"{BLOCKS}{other}.png" for other in beside))


PICTURES = {
    "snow": _picture("snow", _snow, "stone", "dirt"),
    "clay": _picture("clay", _clay, "sand", "dirt"),
    "mud": _picture("mud", _mud, "dirt", "clay"),
    "ice": _picture("ice", _ice, "snow", "stone"),
    "packed_ice": _picture("packed_ice", _packed_ice, "snow", "blue_ice"),
    "blue_ice": _picture("blue_ice", _blue_ice, "packed_ice", "snow"),
}
