"""Lets no coat into a pack that was not looked at on its animal.

    python tools/creature_models/gallery.py sheet NAME            one animal, whole: its sides, close, moving, its coats, before
    python tools/creature_models/gallery.py sheet NAME NAME...    several, a line each: what a change did to a group of them
    python tools/creature_models/gallery.py shape NAME...         without its coat: clay, shadows, edges, strips, bones; what is wrong with its meshes
    python tools/creature_models/gallery.py trial NAME...         a coat on trial (`pelts.py`) under the one it has
    python tools/creature_models/gallery.py seams NAME...         where its coat goes on over the edges of its boxes, and where it stops
    python tools/creature_models/gallery.py install NAME... --seen CODE --notes "what was seen, what was mended"
    python tools/creature_models/gallery.py check                 what is in the packs is what the scripts draw, and was seen

The sheets go to `target/creature_models/`, the code is on them alone. `reviews.json` keeps what was seen of each animal. How
it is drawn: `creatures.py`, `covering.py`, and the materials of `tools/pixel_art/`."""
import argparse
import functools
import hashlib
import os
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import creatures as C  # noqa: E402
import creature_preview as preview  # noqa: E402
import creature_validation as validation  # noqa: E402
import looks  # noqa: E402
import pelts  # noqa: E402
import play  # noqa: E402
import reviews as kept_reviews  # noqa: E402
from rules import VERSION, Excuse, judge  # noqa: E402
from animation import preview as staged  # noqa: E402
from modelling import checks, forms, views  # noqa: E402

REVIEWS = os.path.join(HERE, "reviews.json")
WORKERS = 6
# What is measured and is right of this animal: which rule, why, and how far.
EXCUSED = {
    "horse": (Excuse("combed", "its mane and its tail hang in strands; its body alone has 1.1", most=1.5),),
    "elder": (Excuse("excessive_palette", "moss, bark, mushrooms and a hide: four materials", most=84),),
    "pack_donkey": (Excuse("excessive_palette", "its load is of six materials", most=91),),
    "sardine": (Excuse("isolated_pixels", "so small that a scale is one texel", most=0.17),),
}


def told(faults, excuses):
    """What is left to mend, an excuse that nothing needs any more among it."""
    blocks, warns, idle = judge(faults, excuses)
    # Text alone: what goes from one process to another is copied, and a `Fault` does not say how.
    return [str(one) for one in blocks + warns] + [f"`{excuse.rule}` is excused ({excuse.why}) and nothing is measured of it: take the excuse away" for excuse in idle]


def packed():
    """Those the packs have, by name."""
    return {b.name: b for b in C.every_beast()}


def named():
    """All there are, the studies too: `NAME_study`."""
    return {**packed(), **C.studies()}


def before(name):
    """The model a pack has of it, or of what it is a study of."""
    beast = named()[name]
    return os.path.join(C.folder(beast), f"{beast.name}.glb")


def drawn(name, grain=None):
    """The animal built: its models, its pictures, its faults, the digest of the pictures, and how it moves. `grain`: what covers it instead of its own."""
    beast = named()[name]
    beast.grain = grain or beast.grain
    glbs, skins, _, surface = C.build(beast)
    wrong = told(validation.faults(surface), EXCUSED.get(name, ()))
    digest = hashlib.sha256(repr(sorted(skins)).encode())
    for coat in sorted(skins):
        digest.update(skins[coat].tobytes())
    return glbs, skins, wrong, digest.hexdigest(), beast.moves


def look(beast, all_):
    """(the file of its look, what it says, what it must say); `None` for one without."""
    where = looks.path(beast, C.REPO)
    if not os.path.exists(where):
        return None
    with open(where, encoding="utf-8") as file:
        text = file.read()
    elder = all_.get(looks.elder(text))
    if elder is not None and not hasattr(elder, "moves"):
        C.move(elder)
    return where, text, looks.written(beast, text, elder)


def far(path):
    """How far to stand, and the height of its middle."""
    model = play.Model(path)
    points = model.drawn(model.places(None, 0))["P"].reshape(-1, 3)
    return float(max(points.max(0) - points.min(0)))


def shown(job):
    name, whole = job
    glbs, skins, wrong, digest, _ = drawn(name)
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, f"{name}.glb")
        with open(path, "wb") as file:
            file.write(glbs[""])
        size, kept = far(path), before(name)
        shot = lambda yaw, wide, text="", of=path, clip=None, t=0, near=1.75, pitch=10, target=None: C.shot(
            of, clip, t, yaw, wide, size * near + 8, text, pitch, target)
        if not whole:
            images = [shot(yaw, (326, 270), near=2.0) for yaw in (40, 140)]
            if os.path.exists(kept):
                images.append(shot(40, (326, 270), "before", kept, near=2.0))
            return name, wrong, images, digest
        images = [shot(yaw, (660, 500), text, pitch=pitch) for yaw, text, pitch in
                  ((40, "its colours, its light: back lighter than belly?", 10), (90, "do its markings go over the edges?", 4), (140, "its back", 30))]
        head = np.array([c for b in named()[name].boxes if b.bone == "head" for c in [b.b]] or [named()[name].boxes[0].b])
        middle = tuple((head[:, 2 * k].min() + head[:, 2 * k + 1].max()) / 2 for k in range(3))
        images += [shot(30, (494, 400), "close: locks, or noise?", near=0.75, target=middle), shot(200, (494, 400), "from below", pitch=-28),
                   shot(0, (494, 400), "facing"), shot(40, (494, 400), "as far as one meets it", near=5.5)]
        clips = play.Model(path).clips
        moves = [(c, clips[c][0]) for c in ("walk", "run", "swim", "fly") if c in clips][:2]
        images += [shot(65, (244, 200), f"{c} {k + 1}/4", clip=c, t=long * k / 4) for c, long in moves for k in range(4)]
        for coat in glbs:
            if coat:
                other = os.path.join(folder, f"{name}_{coat}.glb")
                with open(other, "wb") as file:
                    file.write(glbs[coat])
                images.append(shot(40, (394, 300), coat, other))
        if os.path.exists(kept):
            images += [shot(yaw, (494, 380), "before", kept) for yaw in (40, 140)]
        images.append(preview.flat(skins[""]))
    return name, wrong, images, digest


def tried(name):
    """An animal as it is, then in the coat on trial: each from three sides, close, and as far as one meets it."""
    images, wrongs, digests = [], [], []
    with tempfile.TemporaryDirectory() as folder:
        for text, grain in (("as it is", None), ("on trial", pelts.TRIED[name])):
            glbs, skins, wrong, digest, _ = drawn(name, grain)
            path = os.path.join(folder, f"{name}.glb")
            with open(path, "wb") as file:
                file.write(glbs[""])
            size = far(path)
            for yaw, near, pitch, wide in ((90, 1.5, 6, (760, 560)), (35, 1.5, 12, (560, 560)), (145, 1.6, 30, (440, 560)), (40, 5.5, 10, (200, 560))):
                images.append(C.shot(path, None, 0, yaw, wide, size * near + 8, text, pitch, None))
            wrongs += [f"{text}: {fault}" for fault in wrong]
            digests.append(digest)
    return name, wrongs, images, "".join(digests)


def stitched(surface, skin):
    """Marks where two faces meet: green where one colour goes on over the edge, pink where it stops there."""
    for i, j in validation.neighbours(surface)[2]:
        if not (surface.drawn[i] or surface.drawn[j] or surface.hidden[i] or surface.hidden[j]):
            for one in (i, j):
                skin.putpixel(surface.pixel[one], (120, 220, 120, 255) if surface.ramp[i] == surface.ramp[j] else (255, 60, 200, 255))


def seams(names):
    os.makedirs(C.SHEETS, exist_ok=True)
    for name in names:
        beast = named()[name]
        glbs, skins, _, surface = C.build(beast, stitched)
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, f"{name}.glb")
            with open(path, "wb") as file:
                file.write(glbs[""])
            images = [C.shot(path, None, 0, yaw, (640, 480), far(path) * 1.6 + 8, text, pitch, None) for yaw, text, pitch in
                      ((40, "before", 10), (90, "side", 6), (140, "behind", 30), (0, "facing", 6), (200, "below", -28))]
        path = os.path.join(C.SHEETS, f"seams_{name}.png")
        preview.sheet([(name, [f"{validation.measures(surface)['cut']:.1f} times as many colours stop at an edge as inside a face"], [*images, preview.flat(skins[""])])],
                      "green: the coat goes on over the edge; pink: it stops there", "none").save(path)
        print(path)


def solid(beast):
    """All that is drawn of an animal, as one mesh: its forms, and its boxes, each held by its bone."""
    joint, parts = {b: np.array(at, float) for b, _, at in beast.bones}, [form.held().named(f"{form.name}.") for form in beast.forms]
    for box in [b for b in beast.boxes + [limb[0] for limb in beast.limbs] if not C.shape(b) and b.bone not in beast.blinks]:
        x0, x1, y0, y1, z0, z1 = box.b
        g = box.grow
        made = forms.block(x0 - g, x1 + g, y0 - g, y1 + g, z0 - g, z1 + g).named(f"{box.name}.")
        parts.append(made.at([C.turned(p, box, joint[box.bone]) for p in made.points]).held(box.bone))
    return functools.reduce(lambda one, other: one + other, parts)


def shaped(name):
    """The sheet of the shape of an animal, and what is wrong with its forms."""
    beast = named()[name]
    elder = packed().get(beast.name) if name not in packed() else None
    mesh = solid(beast)
    n = checks.counted(mesh)
    image = views.sheet(mesh, f"{name}: {n['triangles']} triangles", elder and solid(elder))
    os.makedirs(C.SHEETS, exist_ok=True)
    path = os.path.join(C.SHEETS, f"shape_{name}.png")
    image.save(path)
    return path, n, [f"{form.name}: {rule}, {what}" for form in beast.forms for rule, what in checks.faults(form.mesh)]


def shape(names):
    with ProcessPoolExecutor(WORKERS) as pool:
        for path, n, wrong in pool.map(shaped, names):
            print(path, n, *wrong, sep="\n  ")


def trial(names):
    with ProcessPoolExecutor(WORKERS) as pool:
        all_ = list(pool.map(tried, names))
    os.makedirs(C.SHEETS, exist_ok=True)
    for one in all_:
        path = os.path.join(C.SHEETS, f"trial_{one[0]}.png")
        preview.sheet([one[:3]], "above as it is, below on trial: which one is hair?", preview.code([one[3]])).save(path)
        print(path, *one[1], sep="\n  ")


def sheet(names):
    with ProcessPoolExecutor(WORKERS) as pool:
        all_ = list(pool.map(shown, [(name, len(names) == 1) for name in names]))
    os.makedirs(C.SHEETS, exist_ok=True)
    path = os.path.join(C.SHEETS, f"seen_{names[0]}{'_and_more' if len(names) > 1 else ''}.png")
    preview.sheet([a[:3] for a in all_], "look at the matter, the borders, the edges, the light; then say what you saw", preview.code([a[3] for a in all_])).save(path)
    print(path)
    for name, wrong, *_ in all_:
        print(f"  {name}: " + ("; ".join(wrong) or "no fault measured"))


def reviews():
    return kept_reviews.load(REVIEWS)


def keep(kept):
    kept_reviews.keep(REVIEWS, kept)


def motion(glb):
    """The digest of the clips of a model, which `stage.py seen` keeps once they were looked at."""
    with tempfile.NamedTemporaryFile(suffix=".glb") as file:
        file.write(glb)
        file.flush()
        return staged.digest(play.Model(file.name))


def install(names, seen, notes):
    if studied := sorted(set(names) & set(C.studies())):
        raise SystemExit(f"{' '.join(studied)}: a study. Once the owner chose it, its function takes the place of the one it is a study of, and it is installed under that name.")
    with ProcessPoolExecutor(WORKERS) as pool:
        all_ = list(pool.map(drawn, names))
    if seen != preview.code([a[3] for a in all_]):
        raise SystemExit("this is not the code of their sheet. Draw it again with the same names, look at it, read its code.")
    if len(notes.split()) < 5:
        raise SystemExit("say what you saw on the sheet, and what you mended since the first one")
    if wrong := [f"{name}: {fault}" for name, a in zip(names, all_) for fault in a[2]]:
        raise SystemExit("not clean:\n  " + "\n  ".join(wrong))
    kept = reviews()
    if still := [name for name, a in zip(names, all_) if kept.get(name, {}).get("motion", {}).get("digest") != motion(a[0][""])]:
        raise SystemExit(f"how they move was not looked at: {' '.join(still)}. See `stage.py`.")
    beasts = packed()
    for name, a in zip(names, all_):
        beasts[name].moves = a[4]
    for name, (glbs, skins, _, digest, _) in zip(names, all_):
        C.write(beasts[name], glbs, skins)
        if said := look(beasts[name], beasts):
            with open(said[0], "w", encoding="utf-8") as file:
                file.write(said[2])
        kept[name] = {**kept[name], "picture": digest, "notes": notes, "rules": VERSION}
    keep(kept)
    print(f"{len(names)} written: {' '.join(names)}")


def judged(name):
    glbs, skins, wrong, digest, moves = drawn(name)
    found = [f"{name}: {fault}" for fault in wrong]
    if reviews().get(name, {}).get("picture") != digest:
        found.append(f"{name}: what the script draws now was not looked at")
    where = C.folder(named()[name])
    if name not in C.WAITING:
        path = os.path.join(where, f"{name}.glb")
        if not os.path.exists(path) or open(path, "rb").read() != glbs[""]:
            found.append(f"{name}: {os.path.relpath(path, C.REPO)} is not what the script draws")
        for coat, skin in skins.items():
            path = os.path.join(where, f"{name}_{coat}.png")
            if coat and (not os.path.exists(path) or Image.open(path).convert("RGBA").tobytes() != skin.tobytes()):
                found.append(f"{name}: {os.path.relpath(path, C.REPO)} is not what the script draws")
    all_ = named()
    all_[name].moves = moves
    if (said := look(all_[name], all_)) and said[1] != said[2]:
        found.append(f"{name}: {os.path.relpath(said[0], C.REPO)} does not say how its model moves")
    return found


def check():
    with ProcessPoolExecutor(WORKERS) as pool:
        wrong = [line for lines in pool.map(judged, packed()) for line in lines]
    print("\n".join(wrong) or "every animal is what its script draws, and was looked at")
    return 1 if wrong else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check")
    commands.add_parser("sheet").add_argument("names", nargs="+")
    commands.add_parser("seams").add_argument("names", nargs="+")
    commands.add_parser("shape").add_argument("names", nargs="+")
    commands.add_parser("trial").add_argument("names", nargs="+", choices=sorted(pelts.TRIED) or None)
    one = commands.add_parser("install")
    one.add_argument("names", nargs="+")
    one.add_argument("--seen", required=True)
    one.add_argument("--notes", required=True)
    asked = parser.parse_args()
    if asked.command == "check":
        sys.exit(check())
    if unknown := [name for name in asked.names if name not in named()]:
        parser.error(f"no animal is named {', '.join(unknown)}; there are: {', '.join(named())}")
    if asked.command == "trial":
        trial(asked.names)
    elif asked.command == "shape":
        shape(asked.names)
    elif asked.command == "seams":
        seams(asked.names)
    elif asked.command == "sheet":
        sheet(asked.names)
    else:
        install(asked.names, asked.seen, asked.notes)


if __name__ == "__main__":
    main()
