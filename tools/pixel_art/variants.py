"""Several of one picture, from one function: what changes is said, what was good is held, and the same words give the same pictures on every machine."""
import inspect
import itertools
import random


def several(make, many=8, seeds=range(1, 200), held=None, /, **choices):
    """`many` ways to call `make`: [the words of each]. `choices`: for each argument that may change, the values it may take; `held`: those that may not. Each is another
    call, and they differ in as many words as they can: eight that change by their seed alone are one picture eight times."""
    held, known = dict(held or {}), inspect.signature(make).parameters
    for name in (*held, *choices):
        if name not in known and not any(one.kind is one.VAR_KEYWORD for one in known.values()):
            raise ValueError(f"{make.__name__} has no argument {name}")
    free = {name: list(values) for name, values in choices.items() if name not in held}
    dice = random.Random(f"{make.__name__} {sorted(free)}")
    ways = list(itertools.product(*free.values()))
    dice.shuffle(ways)
    taken = []
    while ways and len(taken) < many:
        # The farthest from those already taken.
        best = max(ways, key=lambda way: min((sum(a != b for a, b in zip(way, other)) for other in taken), default=0))
        ways.remove(best)
        taken.append(best)
    out, seeds = [], list(seeds)
    for k in range(many):
        said = dict(zip(free, taken[k % len(taken)])) | held if taken else dict(held)
        if "seed" in known and "seed" not in said:
            said["seed"] = seeds[k % len(seeds)]
        out.append(said)
    return out


def quietest(make, asks, seeds, many=1, /, **said):
    """Of the same picture with every seed, the `many` of which `asks` (a number, the less the better) says the least: [(the number, the seed)]. A way to choose among
    what one would accept, never to accept: look at what it chose."""
    return sorted((float(asks(make(seed=seed, **said))), seed) for seed in seeds)[:many]
