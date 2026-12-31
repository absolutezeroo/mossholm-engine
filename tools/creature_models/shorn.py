"""The sheep and the ram once their wool is cut (`shown` of their looks): the same head, legs and gait, on the lean body that
the fleece hid. They grow their wool again: another model of the game, not another animal.
"""
from beasts import COATS, chance, across, ragged, sheep, skin
from families import ram, without

# The nap that is left is paler than the fleece, and the skin shows through it, in every coat.
NAP = {"wool": "#ecdfca", "warm": "#dcbca4"}
COATS.update({
    name: {"black": {"wool": "#6d625b", "warm": "#594b45"}, "grey": {"wool": "#bdb2a3", "warm": "#a68f82"}}
    for name in ("sheep_shorn", "ram_shorn")
})


def shorn(a, name):
    a = without(a, "fleece", "back", "rump", "collar", "cap", "dock", "mane")
    a.name = name
    a.grain = skin
    a.ramps.update(NAP)

    def nap(t):
        # Pink where the wool was thin: the belly, and inside the legs.
        if t.face == "down" or t.face != "up" and t.y < 9.6 + ragged(t, 1.6):
            return "warm", 0.62
        # The passes of the blades, one beside the other from the back down.
        if t.face in ("east", "west", "up") and t.fcol % 6 == 0 and chance(t.fcol // 6, t.frow // 5, 3) > 0.35:
            return "wool", 0.5
        return "wool", 0.64 if chance(*across(t)) > 0.12 else 0.56
    a.box("barrel", "body", (-4, 4, 8.5, 16.5, -6.5, 7), nap)
    a.box("spine", "body", (-2.5, 2.5, 16.5, 17.1, -5, 6), nap)
    a.box("shoulders", "body", (-4.4, 4.4, 9.4, 15.6, -6, -2.6), nap)
    a.box("haunch", "body", (-4.4, 4.4, 9, 15.8, 2.8, 7.4), nap)
    a.box("throat", "neck", (-2, 2, 12.4, 18.6, -10.2, -5.6), nap, tilt=(-10, 0, 0))
    # A tuft is left on its brow.
    a.box("tuft", "head", (-1.8, 1.8, 19.6, 20.9, -12.6, -9.4), lambda t: ("wool", 0.6))
    a.box("dock", "tail", (-1, 1, 11.5, 16, 7.2, 8.8), nap)
    return a


def all_shorn():
    return [shorn(sheep(), "sheep_shorn"), shorn(ram(), "ram_shorn")]
