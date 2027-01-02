"""The matters things are made of, in one place: an iron sword, an iron block and a rivet are one iron.

A `Matter` is its seven tones, as an item shows them: two for the edge, the shade, the plain, the light, the shine, the glint. Shadows lean to plum and lights to
yellow, but metal, whose lights are cold. A block covers land and wants them closer (`calm`); what time does to them is another matter of the same (`worn_by`).
How a matter is laid (its planes, its grain, its marks) belongs to who draws it, for no two things wear it alike: see the functions named in `laid`."""
from dataclasses import dataclass

import numpy as np

from palette import from_oklch, to_oklch


@dataclass(frozen=True)
class Matter:
    tones: tuple
    # How far apart two tones lie on a block, in lightness.
    step: float = 0.035
    # What its marks are, across then along, in pixels: what a brush lays (`drawing.face`).
    marks: tuple = (1, 3)
    # Whether a light strikes a glint on it.
    shines: bool = False
    # Where to see it laid.
    laid: str = ""

    @property
    def plain(self):
        return self.tones[3]

    def _at(self, light):
        """Its colour at a lightness, between its own tones: as a place in the plane of colours, for the hue of a grey turns at nothing."""
        known = [to_oklch(tone) for tone in self.tones]
        x, y = (np.interp(light, [tone[0] for tone in known], [tone[1] * way(np.radians(tone[2])) for tone in known]) for way in (np.cos, np.sin))
        return from_oklch(light, float(np.hypot(x, y)), float(np.degrees(np.arctan2(y, x)) % 360))

    def calm(self, darker=3, lighter=2, step=None, light=0.0):
        """Its tones on a block, the plain one in their midst. `light`: the whole of it paler or darker."""
        middle, step = to_oklch(self.plain)[0] + light, self.step if step is None else step
        return tuple(self._at(float(np.clip(middle + k * step, 0.03, 0.99))) for k in range(-darker, lighter + 1))

    def worn_by(self, other, share):
        """Some of another matter in it: dust, moss, soot. Each tone goes `share` of the way to the other's."""
        out = []
        for one, two in zip(self.tones, other.tones):
            a, b = (np.array((light, chroma * np.cos(np.radians(hue)), chroma * np.sin(np.radians(hue)))) for light, chroma, hue in (to_oklch(one), to_oklch(two)))
            light, x, y = a + (b - a) * share
            out.append(from_oklch(float(light), float(np.hypot(x, y)), float(np.degrees(np.arctan2(y, x)) % 360)))
        return Matter(tuple(out), self.step, self.marks, self.shines, self.laid)


IRON = Matter(("#1c1722", "#3b3743", "#5c5e6b", "#818d9a", "#abbcc6", "#d6e4e8", "#fbffff"), 0.06, (1, 4), True, "art/forge.py Piece.plate")
COPPER = Matter(("#2c0f1a", "#5c2223", "#93402c", "#c4633c", "#e38c57", "#f6b988", "#ffe8c8"), 0.06, (1, 4), True, "art/forge.py Piece.plate")
GOLD = Matter(("#3a1a14", "#70401a", "#a96a1c", "#dc9a26", "#f6c744", "#fde68a", "#fffce2"), 0.06, (1, 4), True, "art/forge.py Piece.plate")
VERDIGRIS = Matter(("#062420", "#0d4a40", "#157a63", "#2aa981", "#62d3a4", "#aef0cd", "#effff2"), 0.05, (2, 2), laid="art/boulders.py")
# The stone of the land is grey, a hair cold in its hollows; its tools are of the same.
STONE = Matter(("#1b1a23", "#35353f", "#54555e", "#75777c", "#989a98", "#babab0", "#dcdacb"), 0.034, (1, 4), laid="art/boulders.py")
MOSS = Matter(("#10201a", "#1e3620", "#345224", "#4f7230", "#739540", "#9db85c", "#cbdc8c"), 0.05, (2, 2), laid="art/boulders.py")
WOOD = Matter(("#2d1713", "#54301f", "#7b4f2c", "#a0703a", "#c0914e", "#dbb36e", "#f0d79a"), 0.04, (1, 8), laid="art/forge.py Piece.grained")
LEATHER = Matter(("#160a10", "#1f0f16", "#3f1f20", "#633329", "#8a5037", "#b47c54", "#d6a67c"), 0.04, (2, 3), laid="art/forge.py Piece.grip")
EARTH = Matter(("#1f100c", "#38201a", "#55331f", "#77502f", "#99703f", "#ba9157", "#d9b67e"), 0.04, (2, 2), laid="art/boulders.py")
ALL = {name.lower(): one for name, one in list(globals().items()) if isinstance(one, Matter)}
