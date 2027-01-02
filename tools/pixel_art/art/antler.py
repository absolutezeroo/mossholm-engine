"""The antler of the elder: that of a royal stag, chosen by the owner among five (`drawn.ANTLERS`). The bow made of two of them is in `archery.py`."""
from art.drawn import ANTLERS, antler
from picture import ITEMS, among, of_parts

PICTURES = {"antler": of_parts(lambda: antler(**ANTLERS["royal"]), ITEMS + "antler.png", beside=among("feather", "leather", "stick", "egg", "raw_iron"))}
