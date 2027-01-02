"""Seeds spread over a surface, and which of them each texel belongs to: what fur, wool and feathers are laid with."""
import random

import numpy as np

SEVERAL = 4096


def spread(surface, which, apart, name):
    """Texels of `which` at least `apart` from one another, in an order that is the same each time."""
    order = list(np.flatnonzero(which))
    random.Random(name).shuffle(order)
    cells, kept = {}, []
    for i in order:
        p, n = surface.place[i], surface.normal[i]
        at = tuple(int(v) for v in np.floor(p / apart))
        near = (j for x in (-1, 0, 1) for y in (-1, 0, 1) for z in (-1, 0, 1)
                for j in cells.get((at[0] + x, at[1] + y, at[2] + z), ()))
        # Two sides of a thin thing are not neighbours.
        if all(np.dot(surface.normal[j], n) < -0.2 or np.sum((surface.place[j] - p) ** 2) >= apart * apart for j in near):
            cells.setdefault(at, []).append(i)
            kept.append(i)
    return np.array(kept, int)


def belongs(surface, which, seeds, measure):
    """For each texel of `which`: the nearest seed by `measure(along, across)`, squared; how far along the way its hair goes
    and how far across it the texel is from it; and how much farther the second one is."""
    texels = np.flatnonzero(which)
    owner, along_, across_, margin = (np.zeros(len(texels), t) for t in (int, np.float32, np.float32, np.float32))
    place, normal, flow = surface.place[seeds], surface.normal[seeds], surface.flow[seeds]
    for start in range(0, len(texels), SEVERAL):
        part = texels[start:start + SEVERAL]
        away = surface.place[part][:, None, :] - place[None]
        along = np.einsum("ijk,jk->ij", away, flow)
        far = np.einsum("ijk,ijk->ij", away, away)
        across = np.sqrt(np.maximum(far - along ** 2, 0))
        cost = measure(along, across)
        cost = np.where(surface.normal[part] @ normal.T < -0.2, 1e9, cost)
        best = np.argpartition(cost, 1, axis=1)[:, :2] if len(seeds) > 1 else np.zeros((len(part), 2), int)
        lines = np.arange(len(part))
        swap = cost[lines, best[:, 0]] > cost[lines, best[:, 1]]
        first, second = np.where(swap, best[:, 1], best[:, 0]), np.where(swap, best[:, 0], best[:, 1])
        here = slice(start, start + len(part))
        owner[here], along_[here], across_[here] = first, along[lines, first], across[lines, first]
        margin[here] = np.sqrt(cost[lines, second]) - np.sqrt(cost[lines, first])
    return texels, owner, along_, across_, margin


def share(surface):
    """How large what grows on this animal is beside what grows on one a block long: a wren has small feathers."""
    return float(np.clip(np.median(np.ptp(surface.place, axis=0)) / 13, 0.6, 1.0))


def draw(seeds, name):
    """A number from 0 to 1 for each seed."""
    dice = random.Random(name)
    return np.array([dice.random() for _ in seeds], np.float32)


def mixed(names, one, other):
    """`one` over the boxes whose names begin with one of `names`, `other` over the rest."""

    def cover(surface, which, name):
        here = np.array([box.startswith(names) for box in surface.box])
        a, b = one(surface, which & here, name), other(surface, which & ~here, name)
        return tuple(np.where(here, x, y) for x, y in zip(a, b))
    return cover


def flat(surface, which, name):
    """Nothing but the light."""
    return np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)


def whole(surface, owner, said, least):
    """`owner` without crumbs: where the locks leave a patch of one colour (`said`, one a texel, of the texel a lock grows from) under `least` texels wide of its own, its
    texels go to the locks beside it. A face at a time. What a painter drew small is kept elsewhere (`Surface.keeps`)."""
    at = {(b, f, r, c): i for i, (b, f, (r, c)) in enumerate(zip(surface.box, surface.face, surface.texel)) if owner[i] >= 0}
    where = {i: place for place, i in at.items()}
    beside = lambda i: [at[near] for b, f, r, c in (where[i],) for near in ((b, f, r, c - 1), (b, f, r, c + 1), (b, f, r - 1, c), (b, f, r + 1, c)) if near in at]
    owner, seen = owner.copy(), set()
    for start in where:
        if start in seen:
            continue
        patch, mine, edge = [start], said[owner[start]], []
        seen.add(start)
        for i in patch:
            for j in beside(i):
                if said[owner[j]] != mine:
                    edge.append(int(owner[j]))
                elif j not in seen:
                    seen.add(j)
                    patch.append(j)
        # One cut by the end of its face goes on past it, and is no crumb.
        if len(patch) < least and edge and all(len(beside(i)) == 4 for i in patch):
            owner[patch] = max(sorted(set(edge)), key=edge.count)
    return owner
