"""One picture of a pack: where it goes, how it is drawn, what it is looked at beside."""
from dataclasses import dataclass
from typing import Callable

ITEMS = "content/mossholm_survival/assets/textures/items/"


@dataclass(frozen=True)
class Picture:
    # Where it goes in the repository; None for a study, which is looked at and goes nowhere.
    path: str | None
    draw: Callable
    kind: str = "item"
    # Pictures of the pack shown in the slots next to it: ours must not be told from them.
    beside: tuple = ()
    # For a block, what its top shows when it is not what its sides do.
    top: Callable | None = None
    # Beginnings of faults that are meant here; say why beside it.
    excused: tuple = ()


def among(*names):
    return tuple(f"{ITEMS}{name}.png" for name in names)
