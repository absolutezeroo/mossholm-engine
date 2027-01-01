"""Wood: soft steps of tone that run along the grain, no glint."""
from items import rod
from palette import WOOD


def shaft(image, foot, length, tones=WOOD):
    """A round stick, its light broken every few steps so that it reads as wood and not as a stripe."""
    dark, edge, shade, plain, _, light, _ = tones
    return rod(image, foot, length, (edge, plain, light, shade, dark), broken=(7, 3, plain))
