"""How light each pixel of a part is, from about -1 (turned away) to 1 (facing the light): a number to read tones from (`banded`), never a picture. The light
comes from the upper left, as on every item of the pack.

What is round, bevelled or flat is said by who draws: nothing is round by itself, or all things would be sausages."""
import numpy as np

# Towards the light: left, up, and out of the sheet.
LIGHT = np.array((-0.52, -0.64, 0.56))


def _facing(x, y, out):
    """The light on a surface that looks that way."""
    size = np.sqrt(x * x + y * y + out * out)
    return (x * LIGHT[0] + y * LIGHT[1] + out * LIGHT[2]) / np.maximum(size, 1e-9)


def rounded(grain, full=1.0):
    """A limb seen as a round bar. `full`: 1 for a round one, less for a flatter one."""
    across = np.clip(grain.across, -0.98, 0.98) * full
    right = np.stack([-grain.way[..., 1], grain.way[..., 0]], -1)
    return _facing(across * right[..., 0], across * right[..., 1], np.sqrt(1 - across ** 2))


def sloped(height, steep=1.0):
    """A relief: `height` for each pixel, in pixels."""
    wide = np.pad(height, 1, mode="edge")
    return _facing((wide[1:-1, :-2] - wide[1:-1, 2:]) * steep / 2, (wide[:-2, 1:-1] - wide[2:, 1:-1]) * steep / 2, np.ones(height.shape))


def bevelled(shape, wide=2, steep=1.0):
    """Flat in its middle, its edges cut aslant over `wide` pixels."""
    return sloped(np.minimum(shape.deep(), wide), steep)


def banded(light, cuts, first=0):
    """Tones from a light: as many as there are `cuts`, and one more; `first` is the darkest. Few cuts, far apart: that is what makes planes and not a fade."""
    return first + np.searchsorted(np.asarray(cuts, float), np.round(light, 6), side="right")
