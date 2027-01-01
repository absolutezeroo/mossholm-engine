"""What the packs do with each block texture, read in their own appearance files (`assets/blocks/*.ron`): on which faces of
which block it is, whether it is tinted, turned, covered. So that a face is looked at as the game draws it."""
import functools
from dataclasses import dataclass
from pathlib import Path

import ron

REPO = Path(__file__).resolve().parents[2]
PACK = "content/mossholm_survival"
SIDES = ("north", "south", "east", "west")
# Names of an appearance's faces, in the order of ours.
FACES = {"all": lambda a: dict.fromkeys(("up", "down", *SIDES), a[0]),
         "top_bottom_side": lambda a: {"up": a["top"], "down": a["bottom"], **dict.fromkeys(SIDES, a["side"])}}
TURNED = {"front": "north", "back": "south", "right": "east", "left": "west"}


@dataclass(frozen=True)
class Look:
    block: str
    # Face -> texture: up, down and the four sides.
    faces: dict
    # Face -> colour that multiplies it, and the same of what is laid over it.
    tint: dict
    over: dict
    # Faces that turn by quarters from block to block.
    turned: tuple
    # A whole cube, and not the boxes of a model nor a plant.
    cube: bool
    # Textures it wears in some states, or on some of its parts.
    others: frozenset = frozenset()


def _faces(said):
    kind, inside = said
    if kind in FACES:
        return FACES[kind](inside)
    return {TURNED.get(face, face): name for face, name in inside.items()} if isinstance(inside, dict) else {}


def look(block, said):
    faces = _faces(said["textures"])
    more = [_faces(other) for other in (*(said.get("parts") or {}).values(), *(state["textures"] for state in said.get("states") or () if "textures" in state))]
    tint, over = said.get("tint") or {}, said.get("overlay") or {}
    colour = tint.get("color") if isinstance(tint, dict) else None
    return Look(block, faces, {face: colour for face in tint.get("faces", ())} if colour else {},
                {face: (over["texture"], colour) for face in over.get("faces", ())},
                tuple(said.get("random_rotation") or ()), not any(key in said for key in ("model", "parts", "fluid", "offset")),
                frozenset(name for faces in more for name in faces.values()))


@functools.lru_cache(maxsize=None)
def looks(pack=PACK):
    found = {}
    for path in sorted((REPO / pack / "assets/blocks").glob("*.ron")):
        said = ron.read(path.read_text(encoding="utf-8"))
        if isinstance(said, dict) and "textures" in said:
            found[path.stem] = look(path.stem, said)
    return found


def uses(texture, pack=PACK):
    """The blocks that wear it, whole cubes first, then the one of its own name."""
    worn = [look for look in looks(pack).values() if texture in {*look.faces.values(), *look.others} or any(texture == name for name, _ in look.over.values())]
    return sorted(worn, key=lambda look: (not look.cube, look.block != texture, len(look.block), look.block))
