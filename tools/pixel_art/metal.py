"""Metal: few tones far apart, a light that never breaks and one hard glint."""
from items import rod
from palette import IRON, rgba


def shaft(image, foot, length, tones=IRON, glint=None):
    """A round bar; `glint` is the step where the light is strongest."""
    dark, edge, _, shade, plain, _, light = tones
    rod(image, foot, length, (edge, plain, plain, shade, dark))
    if glint is not None:
        for i in (glint, glint + 1):
            image.putpixel((foot[0] + i + 1, foot[1] - i), rgba(light))
    return image
