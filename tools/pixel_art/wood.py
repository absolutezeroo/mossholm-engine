"""Wood: soft steps of tone that run along the grain, no glint."""
from items import rod

# The handle of every wooden tool of the pack: lit edge, plain, light, shade, dark edge.
HANDLE = ("#493615", "#684e1e", "#896727", "#493615", "#281e0b")


def shaft(image, foot, length, row=HANDLE):
    """A round stick, its light broken every few steps so that it reads as wood and not as a stripe."""
    return rod(image, foot, length, row, broken=(6, 4, row[1]))
