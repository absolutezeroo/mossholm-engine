"""The antler of the elder, and the bow made of two of them: the wooden bow's drawing in horn, with tines on its limbs."""
import items
from art.bow import FULL, HALF, REST, TONES, pulled, rest
from art.drawn import ANTLERS, antler
from picture import ITEMS, Picture, among, of_parts
from rules import Excuse

# a: the edge away from the light; b: the lit one; c, d, f: shade, plain, light; t, u: the worn points.
HORN = dict(a="#35271b", b="#6b5238", c="#7a6044", d="#97795a", f="#b99c76", t="#f0e5cb", u="#b8a581")
# T and U are the worn points again: in the bow's own letters, t is the leather of its grip.
TINE = """
..T.
.TU.
.fa.
cfda
"""
END_AT_REST = """
TU
Ta
"""
END_PULLED = """
T.
TU
"""
# The limbs of horn: what was wood is, and the arrow, drawn after them, stays of wood.
LIMB = TONES | {"a": HORN["a"], "c": HORN["b"], "d": HORN["d"], "f": HORN["f"]}


def horned(tines, end, at):
    """What makes the wooden bow one of antler: its tones, its two tines and its worn end."""
    return dict(tones=LIMB | {"T": HORN["t"], "U": HORN["u"]}, spurs=(*((TINE, place) for place in tines), (end, at)))


_REST = horned(((15, 2), (21, 1)), END_AT_REST, (26, 3))
_HALF = horned(((14, 2), (20, 1)), END_PULLED, (26, 6))
_FULL = horned(((14, 2), (20, 3)), END_PULLED, (25, 8))


def _bow(name, draw, excused=(Excuse("excessive_palette", "horn, leather, string and an arrow: four matters", most=21),)):
    return Picture(f"{ITEMS}{name}.png", draw, beside=_BOWS, excused=excused)


_BOWS = among("bow", "arrow", "feather", "wooden_sword", "iron_sword")
PICTURES = {
    "antler": of_parts(lambda: antler(**ANTLERS["royal"]), ITEMS + "antler.png", beside=among("feather", "leather", "stick", "egg", "raw_iron")),
    "antler_bow": _bow("antler_bow", lambda: rest(**_REST), excused=()),
    "antler_bow_pulled_1": _bow("antler_bow_pulled_1", pulled(REST, 3, (26, 6), (2, 1) * 4, 18, **_REST)),
    "antler_bow_pulled_2": _bow("antler_bow_pulled_2", pulled(HALF, 4, (26, 9), (2,) * 6, 21, **_HALF)),
    "antler_bow_pulled_3": _bow("antler_bow_pulled_3", pulled(FULL, 5, (25, 11), (4,) * 3, 23, **_FULL)),
}
