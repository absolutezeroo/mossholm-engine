"""The clips of the animals that strike, of those that go to ground and of the one that calls others to it: `bite`, `ram`, `maul`, `stomp`,
`volley`, `hide` and `bellow`, each named as the strike or the act of the kind's file in `content/mossholm_survival/creatures/`. Which animal has which is said
here; the young have those of their elders, whose look they are based on.

A blow lands at `LANDS` seconds of its clip: `lands_s` of the strike says the same, and `every_s` how long the clip is.
"""
import math

BITES, RAMS, MAULS, STOMPS = ("bite",), ("ram",), ("maul",), ("stomp",)
WAYS = {
    "wolf": BITES, "wolf_pup": BITES, "bramblehound": BITES, "stonehide": MAULS + ("hide",), "thornback": BITES + ("volley",), "lynx": BITES, "lynx_kitten": BITES,
    "fox": BITES + ("hide",), "fox_cub": BITES + ("hide",), "arctic_fox": BITES + ("hide",), "arctic_fox_cub": BITES + ("hide",),
    "badger": BITES + ("hide",), "badger_cub": BITES + ("hide",),
    "bear": MAULS, "bear_cub": MAULS, "polar_bear": MAULS, "polar_cub": MAULS,
    "boar": RAMS, "boarlet": RAMS, "cow": RAMS, "calf": RAMS, "bull": RAMS, "ram": RAMS, "ram_shorn": RAMS,
    "stag": RAMS, "elder": RAMS + STOMPS + ("bellow",),
    "goat": RAMS, "kid": RAMS,
    "moose": RAMS, "moose_cow": RAMS, "moose_calf": RAMS,
    "horse": STOMPS, "foal": STOMPS, "donkey": STOMPS, "donkey_foal": STOMPS, "pack_donkey": STOMPS,
    "rabbit": ("hide",), "kit": ("hide",), "otter": BITES, "beaver": BITES, "marmot": ("hide",), "marmot_pup": ("hide",), "mouse": ("hide",), "rat": ("hide",),
}
LONG = {"bite": 1.0, "ram": 1.4, "maul": 1.4, "stomp": 1.4, "volley": 1.6, "hide": 4.0, "bellow": 2.6}
LANDS = {"bite": 0.3, "ram": 0.4, "maul": 0.5, "stomp": 0.5, "volley": 0.6}


def keys(length, *said):
    """Keys of a turn around X, or of what a triple says, back to where it began at the end."""
    said = [(t, v if isinstance(v, tuple) else (v, 0, 0)) for t, v in said]
    return [(0, (0, 0, 0)), *said, (length, (0, 0, 0))]


def bite(beast, nod, names):
    """Its head drawn back, then thrown forward and down."""
    n = LONG["bite"]
    out = {nod: {"rotation": keys(n, (0.16, 16), (0.3, -24), (0.4, -26), (0.62, -6)),
                 "position": keys(n, (0.16, (0, 0.2, 0.6)), (0.3, (0, -0.3, -1.6)), (0.4, (0, -0.3, -1.6)), (0.62, (0, 0, -0.3)))}}
    if nod == "neck":
        out["head"] = {"rotation": keys(n, (0.16, 8), (0.3, 12), (0.4, 10), (0.62, 0))}
    return out


def snap(beast, nod, names):
    """`bite` of a wolf: its ears laid flat before all else, its head low and drawn in, then thrown out; it holds, and tears twice. Only
    its neck and what it carries: it does it over its steps."""
    n = LONG["bite"]
    out = {nod: {"rotation": keys(n, (0.17, 15), (0.3, -26), (0.38, -24), (0.5, (-15, 7, 0)), (0.6, (-15, -6, 0)), (0.78, 4)),
                 "position": keys(n, (0.17, (0, -0.3, 0.9)), (0.3, (0, -0.2, -1.9)), (0.38, (0, -0.2, -1.8)), (0.62, (0, 0, -0.5)), (0.8, (0, 0, 0.1)))},
           "head": {"rotation": keys(n, (0.17, -7), (0.27, 20), (0.32, 9), (0.4, (8, 0, 0)), (0.49, (4, 10, 13)), (0.59, (4, -10, -12)), (0.7, (2, 3, 4)))}}
    for side, way in (("r", 1), ("l", -1)):
        if f"flap_{side}" in names:
            out[f"flap_{side}"] = {"rotation": keys(n, (0.1, (34, 0, -way * 10)), (0.6, (34, 0, -way * 10)), (0.85, (-5, 0, 0)))}
    return out


def ram(beast, nod, names):
    """Its brow down, all its weight behind it, then up again: what is there is thrown."""
    n, far = LONG["ram"], min(1.0, min(top for _, top, *_ in beast.legs) / 8)
    out = {nod: {"rotation": keys(n, (0.24, -30), (0.4, -34), (0.6, 14), (0.85, 4))},
           "body": {"position": keys(n, (0.24, (0, 0, 1.2 * far)), (0.4, (0, 0, -2.4 * far)), (0.6, (0, 0, -1.6 * far)), (0.85, (0, 0, -0.3 * far)))}}
    if nod == "neck":
        out["head"] = {"rotation": keys(n, (0.24, -16), (0.4, -18), (0.6, 10), (0.85, 0))}
    return out


def hook(beast, nod, names):
    """`ram` of one whose tusks go out before it and nearly to the ground: its head drawn in, then all its weight forward under it, its tusks low; and thrown up, which is
    the blow. Slow to come back."""
    n, far = LONG["ram"], min(top for _, top, *_ in beast.legs) / 25
    out = {nod: {"rotation": keys(n, (0.2, -7), (0.32, -8), (0.46, 15), (0.66, 13), (1.0, 2))},
           "body": {"rotation": keys(n, (0.2, -1.5), (0.32, -2), (0.48, 2.5), (0.7, 1.5), (1.05, 0)),
                    "position": keys(n, (0.2, (0, -0.5 * far, 2.6 * far)), (0.4, (0, -0.6 * far, -4.2 * far)), (0.6, (0, 0, -3.6 * far)), (1.0, (0, 0, -0.6 * far)))}}
    if nod == "neck":
        out["head"] = {"rotation": keys(n, (0.2, -8), (0.32, -9), (0.46, 15), (0.66, 11), (1.0, 2))}
    for side, way in (("r", 1), ("l", -1)):
        if f"flap_{side}" in names:
            out[f"flap_{side}"] = {"rotation": keys(n, (0.2, (0, way * 16, 0)), (0.5, (0, way * 16, 0)), (0.95, 0))}
    return out


def maul(beast, nod, names):
    """Its front up from the ground, one paw high, brought down across."""
    # On the legs of a tortoise, a front that rises is a paw that snaps.
    n, deg = LONG["maul"], 14 if beast.name == "stonehide" else 17
    lift = keys(n, (0.3, deg), (0.5, deg * 0.55), (0.7, deg * 0.25), (0.95, 0))
    hold = lambda k: keys(n, (0.3, k * deg), (0.5, k * deg * 0.55), (0.7, k * deg * 0.25), (0.95, 0))
    out = {"body": {"rotation": lift}, nod: {"rotation": hold(-0.7)}}
    for name, _, _, back in beast.legs:
        for side in "rl":
            if back:
                out[f"{name}_{side}"] = {"rotation": hold(-1.0)}
            elif side == "r":
                out[f"{name}_r"] = {"rotation": keys(n, (0.3, (66, 0, 14)), (0.5, (-14, 0, -16)), (0.7, (-16, 0, -10)), (0.95, 0))}
                out[f"{name}_low_r"] = {"rotation": keys(n, (0.3, -34), (0.5, 0), (0.95, 0))}
                out[f"{name}_bend_r"] = {"rotation": keys(n, (0.3, -17), (0.5, 0), (0.95, 0))}
            else:
                out[f"{name}_l"] = {"rotation": hold(-0.6)}
    return out


def stomp(beast, nod, names):
    """Up on its hind legs, then both front hooves down on what stands before it."""
    n, deg = LONG["stomp"], 27
    hold = lambda k: keys(n, (0.34, k * deg), (0.5, k * deg * 0.35), (0.72, k * deg * 0.08), (0.95, 0))
    out = {"body": {"rotation": hold(1.0)}, nod: {"rotation": hold(-0.5)}}
    for name, _, _, back in beast.legs:
        for side, late in (("r", 0.0), ("l", 0.04)):
            if back:
                out[f"{name}_{side}"] = {"rotation": hold(-1.0)}
                continue
            out[f"{name}_{side}"] = {"rotation": keys(n, (0.3 + late, 52), (0.5 + late, 4), (0.72 + late, -2), (0.95 + late, 0))}
            out[f"{name}_low_{side}"] = {"rotation": keys(n, (0.3 + late, -78), (0.5 + late, -4), (0.95 + late, 0))}
            out[f"{name}_bend_{side}"] = {"rotation": keys(n, (0.3 + late, -39), (0.5 + late, -2), (0.95 + late, 0))}
    return out


def volley(beast, nod, names):
    """Its head down and its back up, all that stands on it shaken, then thrown with one jerk."""
    n = LONG["volley"]
    shake = [(0.12 + 0.05 * k, (-2 - k * 0.5, 0, 2 if k % 2 else -2)) for k in range(8)]
    body = keys(n, *shake, (0.6, (-10, 0, 0)), (0.82, (1, 0, 0)), (1.0, (2, 0, 0)))
    # The legs stay under it.
    hold = keys(n, *[(t, (-turn[0], 0, -turn[2])) for t, turn in shake], (0.6, (10, 0, 0)), (0.82, (-1, 0, 0)), (1.0, (-2, 0, 0)))
    low = keys(n, (0.05, (0, -0.05, 0)), (0.3, (0, -0.8, 0)), (0.8, (0, -0.8, 0)), (1.1, (0, -0.2, 0)))
    out = {"body": {"rotation": body, "position": low}, nod: {"rotation": keys(n, (0.3, -16), (0.6, -20), (0.78, 10), (1.1, 0))}}
    for name, *_ in beast.legs:
        for side in "rl":
            out[f"{name}_{side}"] = {"rotation": hold}
    return out


def hide(beast, nod, names):
    """Down in the ground, all of it: only what covers it is seen as it goes, and as it comes."""
    n, tall = LONG["hide"], max(b.b[3] for b in beast.boxes) + 2.0
    breath = [(n * k / 8, (0, -tall + 0.05 * math.sin(math.pi * k / 4), 0)) for k in range(9)]
    return {"body": {"position": breath}, nod: {"rotation": [(0, (-22, 0, 0)), (n, (-22, 0, 0))]}}


def bellow(beast, nod, names):
    """A breath with its head low, then all its neck up and its muzzle to the sky, for as long as it has breath."""
    n = LONG["bellow"]
    shakes = [(0.9 + 0.12 * k, 1.5 if k % 2 else -1.5) for k in range(9)]
    out = {nod: {"rotation": keys(n, (0.45, -20), (0.8, 20), *[(t, (20, 0, turn)) for t, turn in shakes], (2.2, 10))},
           "body": {"position": keys(n, (0.45, (0, -0.5, 0.8)), (0.8, (0, 0.3, -0.8)), (1.9, (0, 0.3, -0.8)), (2.2, (0, 0, -0.3)))}}
    if nod == "neck":
        out["head"] = {"rotation": keys(n, (0.45, -10), (0.8, 19), (1.9, 21), (2.2, 6))}
    return out


def blows(beast, nod):
    """[(name, seconds, loops, tracks)] of those this animal has."""
    names = {b for b, *_ in beast.bones}
    made = {"bite": snap if beast.name == "wolf" else bite, "ram": hook if any(box.name.startswith("proboscis") for box in beast.boxes) else ram, "maul": maul, "stomp": stomp, "volley": volley, "hide": hide, "bellow": bellow}
    return [(way, LONG[way], True, made[way](beast, nod, names)) for way in getattr(beast, "strikes", None) or WAYS.get(beast.name, ())]
