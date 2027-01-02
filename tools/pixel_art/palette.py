"""Ramps of colours: from dark to light, turned towards blue in the shadows and yellow in the lights.

Steps are made in OKLCH, where the same step of lightness looks the same whatever the colour. The ramps written out by
hand are the tones our neighbours of the pack use, so that a handle of ours is of the same wood as theirs."""
import functools
import math

SHADOW_HUE, LIGHT_HUE = 275.0, 85.0

# Dark to light. The first is the outline away from the light, the second the outline towards it.
WOOD = ("#20180a", "#372910", "#493615", "#684e1e", "#755821", "#896727", "#a37c33")
IRON = ("#181818", "#444444", "#6b6b6b", "#969696", "#c1c1c1", "#d8d8d8", "#ffffff")


def rgba(text):
    return tuple(int(text[i:i + 2], 16) for i in (1, 3, 5)) + (255,)


@functools.lru_cache(maxsize=None)
def to_oklch(text):
    r, g, b = ((v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4)
               for v in (c / 255 for c in rgba(text)[:3]))
    long = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b) ** (1 / 3)
    medium = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b) ** (1 / 3)
    short = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b) ** (1 / 3)
    light = 0.2104542553 * long + 0.7936177850 * medium - 0.0040720468 * short
    a = 1.9779984951 * long - 2.4285922050 * medium + 0.4505937099 * short
    b = 0.0259040371 * long + 0.7827717662 * medium - 0.8086757660 * short
    return light, math.hypot(a, b), math.degrees(math.atan2(b, a)) % 360


def _linear(light, chroma, hue):
    a, b = chroma * math.cos(math.radians(hue)), chroma * math.sin(math.radians(hue))
    long = (light + 0.3963377774 * a + 0.2158037573 * b) ** 3
    medium = (light - 0.1055613458 * a - 0.0638541728 * b) ** 3
    short = (light - 0.0894841775 * a - 1.2914855480 * b) ** 3
    return (4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
            -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
            -0.0041960863 * long - 0.7034186147 * medium + 1.7076147010 * short)


def from_oklch(light, chroma, hue):
    """The nearest colour a screen shows: what is too vivid loses its colour, never its lightness."""
    light = min(1.0, max(0.0, light))
    while chroma > 0 and any(not -1e-4 <= v <= 1.0001 for v in _linear(light, chroma, hue)):
        chroma = max(0.0, chroma - 0.002)
    encoded = (12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
               for v in (min(1.0, max(0.0, v)) for v in _linear(light, chroma, hue)))
    return "#" + "".join(f"{round(v * 255):02x}" for v in encoded)


def ramp(base, darker=3, lighter=3, step=0.1, turn=10.0):
    """`darker` tones, the base, then `lighter` ones; the hue turns by at most `turn` degrees a step, the short way."""
    light, chroma, hue = to_oklch(base)

    def tone(k):
        goal = LIGHT_HUE if k > 0 else SHADOW_HUE
        way = (goal - hue + 180) % 360 - 180
        turned = hue + math.copysign(min(abs(way), turn * abs(k)), way)
        # Full colour in the middle: lights and deep shadows are paler.
        return from_oklch(light + k * step, chroma * (1 - 0.1 * abs(k)), turned)

    return tuple(base if k == 0 else tone(k) for k in range(-darker, lighter + 1))


def timber(base, darker=3, lighter=3, step=0.035, joint=None):
    """The tones of a wood or of its bark: it stays warm. The shadows turn to red and keep their colour, the lights to yellow without
    going pale; what the steps of a ramp do to a brown is grey and green. `joint`: how far under the darkest one more tone lies."""
    light, chroma, hue = to_oklch(base)
    hue_of = lambda k: hue + (1.5 if k > 0 else 2.0) * k * (1 if 20 < hue < 110 else 0)
    tone = lambda k, by=0.0: from_oklch(max(0.08, light + k * step - by), chroma * (1 - (0.03 if k < 0 else 0.04) * abs(k)), hue_of(k))
    tones = tuple(base if k == 0 else tone(k) for k in range(-darker, lighter + 1))
    return tones if joint is None else (tone(-darker, joint), *tones)


def shifted(base, by):
    """A colour of the same matter, lighter by `by` of OKLCH lightness, darker below 0."""
    light, chroma, hue = to_oklch(base)
    return from_oklch(min(max(light + by, 0.12), 0.95), chroma * (0.9 if by < 0 else 0.85), hue)


def coat(base, darker=4, lighter=3, step=0.05, turn=2.5):
    """The tones of what covers an animal: close to one another, the base fifth of eight. Near black and near white the
    steps are shorter, so that no two tones are alike; a yellow darkens towards orange, never towards green."""
    light, chroma, hue = to_oklch(base)
    down, up = min(step, (light - 0.10) / darker), min(step, max((0.955 if chroma < 0.05 else 0.93) - light, 0.02) / lighter)

    def tone(k):
        goal = LIGHT_HUE if k > 0 else 40.0 if 40 < hue < 120 else SHADOW_HUE
        way = (goal - hue + 180) % 360 - 180
        turned = hue + math.copysign(min(abs(way), turn * abs(k)), way) if chroma > 0.02 else hue
        return from_oklch(light + k * (up if k > 0 else down), chroma * (1 - 0.05 * abs(k)), turned)

    return tuple(base if k == 0 else tone(k) for k in range(-darker, lighter + 1))
