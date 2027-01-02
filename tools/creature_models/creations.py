"""The described animals, whole: a body (`bodies.py`, the modeller), how it goes (`ways.py`, the animator) and what it wears (`worn.py`, the painter). Each trade has its file, so that none
does the work of another. A body alone is an animal too: it goes as its build does, in one plain colour."""
from dataclasses import replace

import bodies
import ways
import worn
from modeller import modelled

OTHERS = {"goes": "ways.py", "speeds": "ways.py", "strikes": "ways.py", "coat": "worn.py", "grain": "worn.py"}


def joined(shapes, ways_, wears):
    """{name: the whole description}; refuses a body that says more than its shape, and what is said of an animal that has no body."""
    out = {}
    for body in shapes:
        for said, where in OTHERS.items():
            if getattr(body, said):
                raise ValueError(f"{body.name}: a body is shape alone, its `{said}` is said in {where}")
        out[body.name] = replace(body, **ways_.get(body.name, {}), **wears.get(body.name, {}))
    if lost := (set(ways_) | set(wears)) - set(out):
        raise ValueError(f"no body is named {', '.join(sorted(lost))}")
    return out


CREATIONS = joined(bodies.BODIES, ways.WAYS, worn.WEARS)


def created():
    """{name: its `Beast`}, as the modeller makes it."""
    return {name: modelled(one) for name, one in CREATIONS.items()}
