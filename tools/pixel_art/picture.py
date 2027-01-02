"""One picture of a pack: where it goes, how it is drawn, what it is looked at beside."""
from dataclasses import dataclass
from typing import Callable

ITEMS = "content/mossholm_survival/assets/textures/items/"


@dataclass(frozen=True)
class Picture:
    # Where it goes in the repository; None for a study, which is looked at and goes nowhere.
    path: str | None
    draw: Callable
    # `item`; `block`, a matter that goes on from block to block; `face`, one with a frame or a drawing; `plant`.
    kind: str = "item"
    # Pictures of the pack shown in the slots next to it: ours must not be told from them.
    beside: tuple = ()
    # For a block, what its top shows when it is not what its sides do.
    top: Callable | None = None
    # What is measured and is meant here (`rules.Excuse`): which rule, why, and how far.
    excused: tuple = ()
    # When it is a strip of frames, how they are played: the text of the `.mossmeta` that goes beside it.
    meta: str | None = None
    # Why it is not in the pack although it was looked at: no block wears it yet. A pack holds no picture that moves and that nothing draws.
    waits: str | None = None
    # When it is drawn by parts: gives the `drawing.canvas.Canvas` whose picture it is (`studio.py layers`).
    parts: Callable | None = None
    # What may change of it, when several are wanted: (the function that makes it, for each argument the values it may take). `studio.py variants`.
    varies: tuple | None = None


def of_parts(parts, path=None, **more):
    """A picture drawn on a canvas. `parts` gives the canvas."""
    return Picture(path, lambda: parts().image(), parts=parts, **more)


def among(*names):
    return tuple(f"{ITEMS}{name}.png" for name in names)
