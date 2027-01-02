"""Faults a machine can measure on an animal. Neither an item's nor a block's: an animal has no outline and is not laid side
by side with itself; what it can have wrong is its coat, cut at the edges of its boxes, combed in columns, or flat.

All is measured on the surface (`anatomy.py`), where two texels are neighbours when they touch on the animal, whatever the
faces they are on, never on the picture, where the faces lie far from one another."""
import numpy as np

from rules import Fault

MOST_COLOURS = 76     # in one coat; the animals drawn before this library had 75 to 140
MOST_LONE = 0.10
MOST_CUT = 3.0        # how many times as often the coat changes over the edge of a box as inside a face
MOST_COMBED = 1.38    # how much longer its marks run down than across; those that looked like bark had 1.4 to 1.5
LEAST_LIT = 0.6       # tones between its back and its belly
MOST_ASKEW = 0.5      # tones between its left and its right
BOXED = {"up", "down", "north", "south", "east", "west"}
ENOUGH = 200          # edges, or texels, before a share means something


def neighbours(surface):
    """Pairs of texels that touch in a face, along a row then down a column; and those that touch over the edge of a box."""
    at = {(b, f, r, c): i for i, (b, f, (r, c)) in enumerate(zip(surface.box, surface.face, surface.texel))}
    across = [(i, at[b, f, r, c + 1]) for (b, f, r, c), i in at.items() if (b, f, r, c + 1) in at]
    down = [(i, at[b, f, r + 1, c]) for (b, f, r, c), i in at.items() if (b, f, r + 1, c) in at]
    # A strip of a form goes along the body and not down it: there, down is where the texels go down.
    laid = np.array([f not in BOXED for f in surface.face])
    if laid.any():
        falls = lambda i, j: abs(surface.place[i] - surface.place[j])[1] > 0.55 * np.linalg.norm(surface.place[i] - surface.place[j])
        both = [(pair, was) for pairs, was in ((across, False), (down, True)) for pair in pairs]
        goes_down = [bool(falls(*pair)) if laid[pair[0]] else was for pair, was in both]
        across, down = ([pair for (pair, _), is_down in zip(both, goes_down) if is_down == wanted] for wanted in (False, True))
    cells, over = {}, []
    edge = [i for (b, f, r, c), i in at.items() if sum(k in at for k in ((b, f, r + 1, c), (b, f, r - 1, c), (b, f, r, c + 1), (b, f, r, c - 1))) < 4]
    for i in edge:
        cells.setdefault((surface.box[i], *np.floor(surface.place[i]).astype(int)), []).append(i)
    for i in edge:
        b, x, y, z = surface.box[i], *np.floor(surface.place[i]).astype(int)
        near = [j for dx in (-1, 0, 1) for dy in (-1, 0, 1) for dz in (-1, 0, 1) for j in cells.get((b, x + dx, y + dy, z + dz), ())
                if surface.face[j] != surface.face[i] and np.sum((surface.place[j] - surface.place[i]) ** 2) < 0.16]
        over += [(i, j) for j in near if i < j]
    return [np.array(pairs, int).reshape(-1, 2) for pairs in (across, down, over)]


def measures(surface):
    """The numbers the faults are judged by."""
    soft = ~surface.drawn & ~surface.hidden
    across, down, over = (pairs[soft[pairs].all(axis=1)] for pairs in neighbours(surface))
    of = {name: k for k, name in enumerate(sorted(set(surface.ramp)))}
    colour = np.array([of[name] for name in surface.ramp]) * 8 + surface.tone
    differs = lambda pairs: colour[pairs[:, 0]] != colour[pairs[:, 1]]
    # Over an edge the light changes, and should: what may not change is what grows there. So, its colour alone.
    kind = colour // 8
    turns = lambda pairs: float(np.mean(kind[pairs[:, 0]] != kind[pairs[:, 1]])) if len(pairs) else 0.0
    # The two sides of a wing are two rows of feathers.
    over = over[surface.region[over[:, 0]] != "wing"] if len(over) else over
    inside = turns(np.concatenate([across, down]))
    alike, touching = np.zeros(len(colour), int), np.zeros(len(colour), int)
    for pairs in (across, down, over):
        for one, other in ((0, 1), (1, 0)):
            np.add.at(alike, pairs[:, one], ~differs(pairs))
            np.add.at(touching, pairs[:, one], 1)
    lone = soft & (touching > 2) & (alike == 0) & ~surface.keeps
    up, x = surface.normal[:, 1], surface.place[:, 0]
    tone = lambda which: float(surface.tone[which & soft].mean()) if (which & soft).any() else 4.0
    return {
        "colours": len(set(colour[~surface.hidden])),
        "lone": float(lone.sum() / max(soft.sum(), 1)),
        "cut": turns(over) / inside if len(over) > ENOUGH and inside > 0.01 else 1.0,
        "combed": float(differs(across).mean() / max(differs(down).mean(), 1e-6)) if len(down) else 1.0,
        "lit": tone(up > 0.7) - tone(up < -0.7),
        "askew": abs(tone(x > 0.5) - tone(x < -0.5)),
    }


def faults(surface):
    """What is wrong with the coat of an animal, in words; empty when nothing is."""
    m, found = measures(surface), []
    if m["colours"] > MOST_COLOURS:
        found.append(Fault("excessive_palette", f"{m['colours']} colours, {MOST_COLOURS} at most", m["colours"]))
    if m["lone"] > MOST_LONE:
        found.append(Fault("isolated_pixels", f"{100 * m['lone']:.0f} % of the coat is lone texels: noise, not locks", m["lone"]))
    if m["cut"] > MOST_CUT:
        found.append(Fault("marking_cut", f"its markings stop at the edges of its boxes, {m['cut']:.1f} times as often as elsewhere: a marking goes over an edge", m["cut"]))
    if m["combed"] > MOST_COMBED:
        found.append(Fault("combed", f"its marks run {m['combed']:.1f} times longer down than across: bark, not hair", m["combed"]))
    if m["lit"] < LEAST_LIT:
        found.append(Fault("flat_light", f"its back is {m['lit']:.1f} tones lighter than its belly: flat", LEAST_LIT - m["lit"]))
    if m["askew"] > MOST_ASKEW:
        found.append(Fault("lopsided_light", f"its two sides are {m['askew']:.1f} tones apart: the light comes from above, never from one side", m["askew"]))
    return found
