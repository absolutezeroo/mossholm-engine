"""Lets no animal into a pack whose motion was not looked at.

    python tools/creature_models/stage.py sheet NAME            one animal: its gaits from three sides, its skeleton, the ways of its
                                                                joints, its footfalls, all it does, and what was measured
    python tools/creature_models/stage.py sheet NAME NAME...    several, a line each
    python tools/creature_models/stage.py film NAME [CLIP...]   its gaits, or these clips, as films: at their speed, and at a quarter of it
    python tools/creature_models/stage.py seen NAME... --seen CODE --notes "what was seen, what was mended"
                                                                (`sheet` and `film` also take an animal that is only described, `creations.py`)
    python tools/creature_models/stage.py check                 every motion was looked at, and nothing is measured wrong

Sheets and films go to `target/creature_models/`, the code is on the sheets alone. `seen` keeps in `reviews.json` what was looked
at; `gallery.py install` then writes the models. How they move: `tools/animation/`."""
import argparse
import os
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import atelier  # noqa: E402
import creations  # noqa: E402
import creatures as C  # noqa: E402
import creature_preview  # noqa: E402
import gallery  # noqa: E402
import play  # noqa: E402
import render as R  # noqa: E402
from rules import Excuse  # noqa: E402
from animation import preview, skeleton  # noqa: E402

# A foot that scrapes the ground slides on it, and it is right.
SCRAPES = {"paw": ("front_r",), "maul": ("front_r", "front_l"), "stomp": ("front_r", "front_l"), "rear": ("front_r", "front_l"), "scratch": ("leg_r", "leg_l")}
# What is measured and is right of this animal: which rule, why, how far, of which part.
EXCUSED = {name: (Excuse("into_the_ground", "the beard goes in the grass as the animal eats", most=0.1, at="beard"),) for name in ("goat", "ibex")}
# It turns over in one plane, and stops short of a half turn on the same side all along.
EXCUSED["otter"] = (Excuse("half_turn", "it lies on its back in the water, turned over by one side only", most=179.0, at="body"),)
# These never come to the ground: what is under them is water or air.
FLOATS = {"bat", "bee", "salmon", "trout", "sardine", "cave_fish", "jellyfish"}


def named(name):
    """The animal of the pack of that name, or the one described under it (`creations.py`)."""
    return gallery.named().get(name) or atelier.made(name)


def built(name, tried=False):
    """(the animal, its model as the game reads it, what was measured, what is wrong, the digest of its clips). `tried`: in the motion on trial for it
    (`TRIED`, `behaviors.py`), which goes into no pack."""
    beast = named(name)
    beast.tried = tried
    glbs, *_ = C.build(beast)
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, f"{name}.glb")
        with open(path, "wb") as file:
            file.write(glbs[""])
        model = play.Model(path)
    seen = preview.digest(model)
    # What it does now and then lies over how it stands, as in the game.
    rest = {key: (times[:1], values[:1]) for key, (times, values) in model.clips["idle"][1].items()} if "idle" in model.clips else {}
    for clip, (long, tracks) in model.clips.items():
        if clip not in ("walk", "run"):
            model.clips[clip] = long, {**rest, **tracks}
    legs = skeleton.Rig(beast).legs
    numbers, wrong = preview.measured(model, beast.moves.strides, beast.moves.gaits, legs[0].long if legs else 10.0, SCRAPES)
    wrong = [f for f in wrong if not (name in FLOATS and f.rule in ("into_the_ground", "foot_slides", "hangs_in_the_air"))]
    return beast, model, numbers, gallery.told(wrong, EXCUSED.get(name, ())), seen


def shown(job):
    name, whole, *tried = job
    beast, model, numbers, wrong, seen = built(name, *tried)
    stage = preview.Stage(model, R)
    draw = preview.whole if whole else preview.short
    return name, wrong, draw(stage, numbers, beast.moves.strides, beast.moves.gaits), seen


def sheet(names, tried=False):
    """`tried`: of the motions on trial; their code is no one's, for `seen` is of what the pack would get."""
    with ProcessPoolExecutor(gallery.WORKERS) as pool:
        all_ = list(pool.map(shown, [(name, len(names) == 1, tried) for name in names]))
    lines = []
    for name, wrong, pictures, _ in all_:
        text = R.Image.new("RGB", (1860, 18 + 14 * max(len(wrong), 1)), (40, 42, 46))
        R.label(text, f"{name}: " + ("\n   ".join(wrong) or "no fault measured"))
        lines += [text, *(pictures if isinstance(pictures, list) else [pictures])]
    code = creature_preview.code([a[3] for a in all_])
    lines.append(R.label(R.Image.new("RGB", (1860, 24), (40, 42, 46)), f"does its weight go from foot to foot? do its feet hold? is it its kind?      code {code}"))
    os.makedirs(C.SHEETS, exist_ok=True)
    path = os.path.join(C.SHEETS, f"{'trial_' if tried else ''}motion_{names[0]}{'_and_more' if len(names) > 1 else ''}.png")
    R.column(lines, 4).save(path)
    print(path)
    for name, wrong, *_ in all_:
        print(f"  {name}: " + ("; ".join(wrong) or "no fault measured"))


def filmed(job):
    name, clip, slow = job
    beast, model, *_ = built(name)
    path = os.path.join(C.SHEETS, f"film_{name}_{clip}{'' if slow == 1 else '_slow'}.gif")
    long = model.clips[clip][0]
    preview.saved(preview.film(preview.Stage(model, R), clip, beast.moves.strides.get(clip), slow, min(3.0, long / slow) if clip not in ("walk", "run") else 2.4), path)
    return path


def film(name, clips):
    os.makedirs(C.SHEETS, exist_ok=True)
    with ProcessPoolExecutor(gallery.WORKERS) as pool:
        print(*pool.map(filmed, [(name, clip, slow) for clip in clips for slow in (1, 0.25)]), sep="\n")


def moved(name):
    *_, wrong, seen = built(name)
    return name, wrong, seen


def seen(names, code, notes):
    with ProcessPoolExecutor(gallery.WORKERS) as pool:
        all_ = list(pool.map(moved, names))
    if code != creature_preview.code([a[2] for a in all_]):
        raise SystemExit("this is not the code of their sheet. Draw it again with the same names, look at it, read its code.")
    if len(notes.split()) < 5:
        raise SystemExit("say what you saw on the sheet, and what you mended since the first one")
    if wrong := [f"{name}: {fault}" for name, faults, _ in all_ for fault in faults]:
        raise SystemExit("not clean:\n  " + "\n  ".join(wrong))
    kept = gallery.reviews()
    for name, _, digest in all_:
        kept.setdefault(name, {})["motion"] = {"digest": digest, "notes": notes}
    gallery.keep(kept)
    print(f"the motion of {len(names)} was looked at: {' '.join(names)}")


def check():
    with ProcessPoolExecutor(gallery.WORKERS) as pool:
        all_ = list(pool.map(moved, gallery.named()))
    kept = gallery.reviews()
    wrong = [f"{name}: {fault}" for name, faults, _ in all_ for fault in faults]
    wrong += [f"{name}: its motion was not looked at" for name, _, digest in all_ if kept.get(name, {}).get("motion", {}).get("digest") != digest]
    print("\n".join(wrong) or "every animal moves as it was seen to, and nothing is measured wrong")
    return 1 if wrong else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check")
    commands.add_parser("sheet").add_argument("names", nargs="+")
    films = commands.add_parser("film")
    films.add_argument("name")
    films.add_argument("clips", nargs="*", default=["walk", "run"])
    one = commands.add_parser("seen")
    one.add_argument("names", nargs="+")
    one.add_argument("--seen", required=True)
    one.add_argument("--notes", required=True)
    asked = parser.parse_args()
    if asked.command == "check":
        sys.exit(check())
    names = [asked.name] if asked.command == "film" else asked.names
    known = {*gallery.named(), *(creations.CREATIONS if asked.command != "seen" else ())}
    if unknown := [name for name in names if name not in known]:
        parser.error(f"no animal is named {', '.join(unknown)}")
    if asked.command == "sheet":
        sheet(asked.names)
    elif asked.command == "film":
        film(asked.name, asked.clips)
    else:
        seen(asked.names, asked.seen, asked.notes)


if __name__ == "__main__":
    main()
