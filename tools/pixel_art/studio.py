"""Draws the pack's own pictures, and lets none in that was not looked at.

    python tools/pixel_art/studio.py list
    python tools/pixel_art/studio.py sheet NAME...        draws, measures, writes target/pixel_art/NAME.png to look at
    python tools/pixel_art/studio.py sheet --file PNG [--top PNG] --kind item|block|face|plant     the same of any picture
    python tools/pixel_art/studio.py together NAME...     items, or blocks, of one family on one sheet, with one code: their drawings compared
    python tools/pixel_art/studio.py film NAME...         those that move, on a wall, each block at its own time (a .gif)
    python tools/pixel_art/studio.py layers NAME          one drawn by parts (`drawing/`): each layer, and the picture once it is laid
    python tools/pixel_art/studio.py views NAME           at every size, its tones, where its faults are, in a hand or as cubes, its frames one over the other
    python tools/pixel_art/studio.py catalogue [MODULE...]     what the library can do, in pictures: matters, bodies, and what was drawn with them
    python tools/pixel_art/studio.py variants NAME [--many 8] [--hold seed=3 ...] [--quiet]     several of one picture, each with what makes it; `--quiet`: of many seeds
    python tools/pixel_art/studio.py rounds NAME          what was drawn of it one after the other, side by side
    python tools/pixel_art/studio.py install NAME... --seen CODE --notes "what was seen, what was mended"
    python tools/pixel_art/studio.py check                what is in the packs is what the scripts draw, was seen, and is clean
    python tools/pixel_art/studio.py report [--pack] [--json FILE]     the state of each picture; `--pack`: of each texture of the pack
    python tools/pixel_art/studio.py rules                what is measured, how grave it is, and why

A picture is a function of a module of `art/`, listed in its `PICTURES`: name -> Picture. The code is on the sheet and
nowhere else. `reviews.json` keeps what was seen in each picture."""
import argparse
import ast
import hashlib
import importlib
import json
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import block_sheet  # noqa: E402
import film  # noqa: E402
import matters  # noqa: E402
import profiles  # noqa: E402
import reviews as kept_reviews  # noqa: E402
import craft  # noqa: E402
import variants  # noqa: E402
import views  # noqa: E402
from alike import families  # noqa: E402
from catalogue import PACK, uses  # noqa: E402
from drawing import tidy  # noqa: E402
from preview import code, compared, frame, layered, sheet  # noqa: E402
from preview import together as family  # noqa: E402
from rules import RULES, VERSION, judge  # noqa: E402
from validation import crafted, faults, warnings  # noqa: E402

REPO = HERE.parents[1]
OUT = REPO / "target/pixel_art"
REVIEWS = HERE / "reviews.json"
ROUNDS = kept_reviews.Rounds(OUT / "rounds")
KINDS = ("item", "block", "face", "plant")


def pictures():
    found = {}
    for path in sorted((HERE / "art").glob("*.py")):
        for name, picture in importlib.import_module(f"art.{path.stem}").PICTURES.items():
            if name in found:
                raise SystemExit(f"two pictures are named {name}")
            found[name] = picture
    return found


def chosen(name):
    known = pictures()
    if name not in known:
        raise SystemExit(f"no picture is named {name}; there are: {', '.join(known)}")
    return known[name]


def digest(image):
    return hashlib.sha256(repr(image.size).encode() + image.convert("RGBA").tobytes()).hexdigest()


def reviews():
    return kept_reviews.load(REVIEWS)


def shown(name, kind):
    return block_sheet.shown(name) if kind in ("block", "face") else ""


def measured(name, image, kind):
    """Of a strip, its first frame: what it is at rest, nearly all the time."""
    image = frame(image) if kind == "block" else image
    return faults(image, kind, name) + (warnings(image, name) if kind == "block" else crafted(image) if kind == "item" else [])


def write_sheet(name, image, kind, before=None, beside=(), top=None, excused=()):
    OUT.mkdir(parents=True, exist_ok=True)
    blocks, warns, idle = judge(measured(name, image, kind), excused)
    path = OUT / f"{name}.png"
    if kind in ("block", "face"):
        block_sheet.sheet(name, image, kind, blocks + warns, before, [Path(p).stem for p in beside], top).save(path)
    else:
        near = [(Path(p).stem, Image.open(REPO / p).convert("RGBA")) for p in beside]
        sheet(name, image, kind, blocks + warns, before, near).save(path)
    print(path)
    for fault in blocks + warns:
        print(f"  {fault.gravity} {fault.rule}: {fault}")
    for excuse in idle:
        print(f"  `{excuse.rule}` is excused and nothing is measured of it: take the excuse away")
    if not blocks + warns + idle:
        print("  no fault measured")


def draw_sheets(names):
    for name in names:
        picture, held = chosen(name), None
        image = picture.draw()
        ROUNDS.add(name, image, digest(image))
        if picture.path and (path := REPO / picture.path).exists():
            held = Image.open(path).convert("RGBA")
            held = None if digest(held) == digest(image) else held
        for _, text in profiles.apart(image, profiles.family(name)) if picture.kind == "item" else ():
            print(f"  {name} {text}")
        write_sheet(name, image, picture.kind, held, picture.beside, picture.top() if picture.top else None, picture.excused)


def group_code(pictures_):
    """The code of a sheet of several: of each picture, of its name, of how it is shown."""
    return code(Image.new("RGBA", (1, 1)), hashlib.sha256("".join(f"{name}{digest(image)}{shown(name, kind)}" for name, image, kind in pictures_).encode()).hexdigest())


def held_by(picture):
    path = REPO / picture.path if picture.path else None
    return Image.open(path).convert("RGBA") if path and path.exists() else None


def draw_together(names):
    all_ = []
    for name in names:
        picture = chosen(name)
        if (picture.kind == "item") != (chosen(names[0]).kind == "item") or picture.kind == "plant":
            raise SystemExit(f"{name} is not of the kind of {names[0]}: items go together, and blocks")
        image, before = picture.draw(), held_by(picture)
        ROUNDS.add(name, image, digest(image))
        blocks, warns, _ = judge(measured(name, image, picture.kind), picture.excused)
        all_.append((name, image, picture.kind, blocks + warns, None if before and digest(before) == digest(image) else before, [Path(p).stem for p in picture.beside][:2]))
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{names[0]}_and_more.png"
    (family if all_[0][2] == "item" else block_sheet.together)(all_, group_code([one[:3] for one in all_])).save(path)
    print(path)
    for name, _, _, told, *_ in all_:
        print(f"  {name}: " + ("; ".join(f"{fault.gravity} {fault.rule}: {fault}" for fault in told) or "no fault measured"))


def draw_rounds(name):
    picture = chosen(name)
    drawn = [(path.stem.split("-")[0], Image.open(path).convert("RGBA")) for path in ROUNDS.all(name)]
    if picture.path and (REPO / picture.path).exists():
        drawn.insert(0, ("in the pack", Image.open(REPO / picture.path).convert("RGBA")))
    if not drawn:
        raise SystemExit(f"{name}: no sheet of it was drawn here yet")
    path = OUT / f"{name}_rounds.png"
    compared(name, [(text, frame(image)) for text, image in drawn[:1] + drawn[1:][-7:]], picture.kind == "block").save(path)
    print(path)


def install_all(names, seen, notes, once=None):
    """All of a sheet of several, or none."""
    if seen != group_code([(name, chosen(name).draw(), chosen(name).kind) for name in names]):
        raise SystemExit("this is not the code of their sheet. Draw it again with the same names, look at it, read its code.")
    for really in (False, True):
        for name in names:
            install(name, None, notes, once, really)


def install(name, seen, notes, once=None, really=True):
    """`seen` is None when the sheet of several it is on was checked already; not `really`: only whether it may be."""
    picture = chosen(name)
    if not picture.path:
        raise SystemExit(f"{name} is a study: it goes in no pack")
    image, kept = picture.draw(), reviews()
    if seen is not None and seen != code(image, name, shown(name, picture.kind)):
        raise SystemExit(f"{name}: this is not the code of its sheet. Draw the sheet again, look at it, read its code.")
    if len(notes.split()) < 5:
        raise SystemExit("say what you saw on the sheet, and what you mended since the first one")
    blocks, warns, idle = judge(measured(name, image, picture.kind), picture.excused)
    if blocks:
        raise SystemExit(f"{name} is not clean:\n  " + "\n  ".join(f"{fault.rule}: {fault}" for fault in blocks))
    if idle:
        raise SystemExit(f"{name}: nothing is measured any more of {', '.join(excuse.rule for excuse in idle)}: take the excuse away")
    if silent := [fault.rule for fault in warns if fault.rule not in notes]:
        raise SystemExit(f"{name}: the notes answer each warning by its name, mended or meant: {', '.join(silent)}")
    rounds = len(ROUNDS.since(name, kept.get(name, {}).get("picture")))
    if name not in kept and rounds < 2 and not once:
        raise SystemExit(f"{name}: a new picture is drawn twice at least. If the first was right, say why: --once \"...\"")
    if not really:
        return
    path = REPO / picture.path
    if not picture.waits:
        path.parent.mkdir(parents=True, exist_ok=True)
        image.save(path, optimize=True)
        if picture.meta:
            path.with_suffix(".mossmeta").write_text(picture.meta, encoding="utf-8")
    kept[name] = {"picture": digest(image), "notes": notes, "rules": VERSION, "rounds": rounds, **({"once": once} if once else {})}
    kept_reviews.keep(REVIEWS, kept)
    print(f"{picture.path} {f'not written: {picture.waits}' if picture.waits else 'written'}")


def state(name, picture, kept):
    """(where a picture of ours is on its way, what stops it there): worked out, never written down."""
    image = picture.draw()
    drawn, blocks_warns_idle = digest(image), judge(measured(name, image, picture.kind), picture.excused)
    told = [*(f"{fault.rule}: {fault}" for fault in blocks_warns_idle[0]),
            *(f"`{excuse.rule}` is excused and nothing is measured of it: take the excuse away" for excuse in blocks_warns_idle[2])]
    if not picture.path:
        return "study", [], image
    if told:
        return "technical_failed", told, image
    seen, path = kept.get(name, {}).get("picture"), REPO / picture.path
    if seen != drawn:
        return ("review_required" if seen else "draft"), ["what the script draws now was not looked at"], image
    if picture.waits:
        early = [str(file.relative_to(REPO)) for file in (path, path.with_suffix(".mossmeta")) if file.exists()]
        return ("technical_failed", [f"{' and '.join(early)} is in the pack too early: {picture.waits}"], image) if early else ("waits", [], image)
    if not path.exists() or digest(Image.open(path)) != drawn:
        return "regression_detected", [f"{picture.path} is not what the script draws"], image
    meta = path.with_suffix(".mossmeta")
    if picture.meta and (not meta.exists() or meta.read_text(encoding="utf-8") != picture.meta):
        return "regression_detected", [f"{meta.relative_to(REPO)} is not what the script writes"], image
    if (image.height > image.width) != bool(picture.meta):
        return "technical_failed", ["a strip of frames and how they are played go together"], image
    return "installed", [], image


def draw_layers(name):
    picture = chosen(name)
    if not picture.parts:
        raise SystemExit(f"{name} is not drawn by parts: it has no layers")
    canvas = picture.parts()
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"layers_{name}.png"
    layered(name, canvas.steps()).save(path)
    print(path)
    for layer in canvas.layers:
        if layer.ramp:
            told = {"alone in their tone": tidy.lone(layer), "only filling a corner": tidy.doubled(layer.shape), "closed in": layer.shape.holes()}
            steps = [f"({x}, {y}): {long} after {before}, before {after}" for x, y, long, before, after in tidy.uneven(layer.shape)]
            print(f"  {layer.name}: {len(layer.shape)} pixels" + "".join(f"; {len(found)} {what}" for what, found in told.items() if found) + (f"; uneven steps {', '.join(steps)}" if steps else ""))


def draw_views(name):
    picture = chosen(name)
    image = picture.draw()
    worn, turned = block_sheet.faces(name, {name: frame(image)}, frame(picture.top()) if picture.top else None)[:2] if picture.kind in ("block", "face") else (None, ())
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"views_{name}.png"
    views.board(views.every(image, picture.kind, worn, turned)).save(path)
    print(path)


def drawn_by(module):
    return [(name, picture.draw()) for name, picture in importlib.import_module(f"art.{module}").PICTURES.items()]


def draw_catalogue(modules):
    """Of all modules of `art/`, or of some."""
    known = sorted(path.stem for path in (HERE / "art").glob("*.py"))
    if unknown := set(modules) - set(known):
        raise SystemExit(f"no module is named {', '.join(sorted(unknown))}; there are: {', '.join(known)}")
    with ProcessPoolExecutor(4) as pool:
        drawn = dict(zip(modules or known, pool.map(drawn_by, modules or known)))
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"catalogue{'_' + '_'.join(modules) if modules else ''}.png"
    views.catalogue(drawn).save(path)
    print(path)


def value(text):
    """`3`, `0.5`, `(1, 2)` or a word."""
    try:
        return ast.literal_eval(text)
    except (ValueError, SyntaxError):
        return text


def draw_variants(name, many, hold, quiet):
    """Several of one picture on one sheet, with what makes each: one is chosen by its words. What is `hold`en is the same in all."""
    picture = chosen(name)
    if not picture.varies:
        raise SystemExit(f"{name} does not say what may change of it (`Picture.varies`)")
    make, choices = picture.varies
    try:
        told = variants.several(make, many, range(1, 200), {key: value(text) for key, text in (one.split("=", 1) for one in hold)}, **choices)
    except ValueError as wrong:
        raise SystemExit(wrong) from None
    tiles = [("in the pack" if held_by(picture) else "as it is now", held_by(picture) or picture.draw())]
    for said_ in told:
        if quiet and "seed" in said_ and not any(one.startswith("seed=") for one in hold):
            rest = {key: one for key, one in said_.items() if key != "seed"}
            said_ = rest | {"seed": variants.quietest(make, lambda image: craft.counted(image) + 0.15 * craft.running(image), range(said_["seed"], said_["seed"] + 12), **rest)[0][1]}
        tiles.append((", ".join(f"{key}={one}" for key, one in said_.items()), make(**said_)))
    shown_ = []
    for words, image in tiles:
        image = frame(image.convert("RGBA"))
        tile = Image.new("RGBA", (372, 200), (0, 0, 0, 0))
        tile.alpha_composite(views.on(views.enlarge(image, 5), views.MIDDLE), (0, 0))
        tile.alpha_composite(block_sheet.laid(image, False, 6) if picture.kind != "item" else views.on(views.enlarge(image, 2), views.DARK), (172, 0))
        number = f"{craft.counted(image):.2f} to count, {craft.running(image):.1f} runs on" if picture.kind != "item" else f"{craft.crumbs(image):.2f} of crumbs"
        ImageDraw.Draw(tile).text((0, 166), number, fill=(190, 194, 202), font=views._font(12))
        shown_.append((words, tile))
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"variants_{name}.png"
    views.board(shown_, 1580).save(path)
    print(path)


def draw_film(names):
    moving = [(name, chosen(name)) for name in names]
    if still := [name for name, picture in moving if not picture.meta]:
        raise SystemExit(f"these do not move: {' '.join(still)}")
    ground = Image.open(REPO / moving[0][1].beside[0]).convert("RGBA") if moving[0][1].beside else Image.new("RGBA", (32, 32), (110, 110, 112, 255))
    shots = film.wall([(picture.draw(), picture.meta) for _, picture in moving], frame(ground))
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"film_{names[0]}{'_and_more' if len(names) > 1 else ''}.gif"
    shots[0].save(path, save_all=True, append_images=shots[1:], duration=1000 // film.A_SECOND, loop=0)
    shots[len(shots) // 3].save(path.with_suffix(".png"))
    print(path)


def check():
    kept = reviews()
    all_ = pictures()
    wrong = [f"{name}: {text}" for name, picture in all_.items() for text in state(name, picture, kept)[1]]
    wrong += [f"{name}: seen once, and drawn by no script any more" for name in kept if name not in all_]
    print("\n".join(wrong) or "every picture is what its script draws, was looked at, and has no fault that is measured")
    return 1 if wrong else 0


def said(name, kind, image, **more):
    found = measured(name, image, kind)
    known = matters.matter(name) if kind != "item" else None
    return {"name": name, "kind": kind, **({"matter": known[0]} if known else {}), "size": list(image.size), "sha256": digest(image),
            "colours": len(image.convert("RGBA").getcolors(image.width * image.height)), "measures": {k: round(v, 4) for k, v in matters.measures(frame(image)).items()},
            "faults": [fault.said() for fault in found], **more}


def report(pack, file):
    """Each picture of ours and its state, or each block texture the pack holds, whoever drew it."""
    kept, out = reviews(), []
    ours = {picture.path: name for name, picture in pictures().items() if picture.path}
    if pack:
        for path in sorted((REPO / PACK / "assets/textures/blocks").glob("*.png")):
            image = Image.open(path).convert("RGBA")
            kind = (matters.matter(path.stem) or ("", "face"))[1]
            out.append(said(path.stem, kind, frame(image), path=str(path.relative_to(REPO)), blocks=[look.block for look in uses(path.stem)],
                            script=ours.get(str(path.relative_to(REPO)))))
        for group in families():
            print(f"{len(group)} of one drawing: {' '.join(group)}")
        print(f"worn by no block file: {' '.join(one['name'] for one in out if not one['blocks'])}")
    else:
        for name, picture in pictures().items():
            where, why, image = state(name, picture, kept)
            out.append(said(name, picture.kind, image, state=where, why=why, path=picture.path, script=picture.draw.__module__,
                            excused=[vars(excuse) for excuse in picture.excused], review=kept.get(name)))
        print("\n".join(f"{one['state']:20} {one['name']}" + "".join(f"\n{'':20}   {text}" for text in one["why"]) for one in out))
    told = Counter((fault["gravity"], fault["rule"]) for one in out for fault in one["faults"])
    print("\n".join(f"{many:4} {gravity:6} {rule}" for (gravity, rule), many in sorted(told.items())))
    if file:
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(json.dumps({"rules": VERSION, "pictures": out}, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
        print(file)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for alone in ("list", "check", "rules"):
        commands.add_parser(alone)
    one = commands.add_parser("sheet")
    one.add_argument("names", nargs="*")
    one.add_argument("--file", type=Path)
    one.add_argument("--top", type=Path)
    one.add_argument("--kind", choices=KINDS)
    commands.add_parser("rounds").add_argument("name")
    commands.add_parser("layers").add_argument("name")
    commands.add_parser("views").add_argument("name")
    commands.add_parser("catalogue").add_argument("modules", nargs="*")
    one = commands.add_parser("variants")
    one.add_argument("name")
    one.add_argument("--many", type=int, default=8)
    one.add_argument("--hold", nargs="*", default=[])
    one.add_argument("--quiet", action="store_true")
    one = commands.add_parser("report")
    one.add_argument("--pack", action="store_true")
    one.add_argument("--json", type=Path)
    commands.add_parser("film").add_argument("names", nargs="+")
    commands.add_parser("together").add_argument("names", nargs="+")
    one = commands.add_parser("install")
    one.add_argument("names", nargs="+")
    one.add_argument("--seen", required=True)
    one.add_argument("--notes", required=True)
    one.add_argument("--once", help="why the first drawing of a new picture was right")
    asked = parser.parse_args()
    if asked.command == "list":
        print("\n".join(f"{name:24} {p.kind:6} {p.path or '(a study)'}" for name, p in pictures().items()))
    elif asked.command == "rules":
        print("\n".join(f"{rule.gravity:6} {name:22} {', '.join(rule.of)}: {rule.why}" for name, rule in RULES.items()))
    elif asked.command == "check":
        sys.exit(check())
    elif asked.command == "report":
        report(asked.pack, asked.json)
    elif asked.command == "layers":
        draw_layers(asked.name)
    elif asked.command == "views":
        draw_views(asked.name)
    elif asked.command == "catalogue":
        draw_catalogue(asked.modules)
    elif asked.command == "variants":
        draw_variants(asked.name, asked.many, asked.hold, asked.quiet)
    elif asked.command == "rounds":
        draw_rounds(asked.name)
    elif asked.command == "install":
        if len(asked.names) == 1:
            install(asked.names[0], asked.seen, asked.notes, asked.once)
        else:
            install_all(asked.names, asked.seen, asked.notes, asked.once)
    elif asked.command == "film":
        draw_film(asked.names)
    elif asked.command == "together":
        draw_together(asked.names)
    elif asked.file:
        if not asked.kind:
            parser.error("--file needs --kind")
        write_sheet(asked.file.stem, Image.open(asked.file).convert("RGBA"), asked.kind, top=Image.open(asked.top).convert("RGBA") if asked.top else None)
    elif asked.names:
        draw_sheets(asked.names)
    else:
        parser.error("name a picture, or give --file")


if __name__ == "__main__":
    main()
