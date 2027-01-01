"""Draws the pack's own pictures, and lets none in that was not looked at.

    python tools/pixel_art/studio.py list
    python tools/pixel_art/studio.py sheet NAME...        draws, measures, writes target/pixel_art/NAME.png to look at
    python tools/pixel_art/studio.py sheet --file PNG [--top PNG] --kind block|item     the same of any picture
    python tools/pixel_art/studio.py install NAME --seen CODE --notes "what was seen, what was mended"
    python tools/pixel_art/studio.py check                what is in the packs is what the scripts draw, and was seen

A picture is a function of a module of `art/`, listed in its `PICTURES`: name -> Picture. The code is on the sheet and
nowhere else. `reviews.json` keeps what was seen in each picture."""
import argparse
import hashlib
import importlib
import json
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from preview import code, sheet  # noqa: E402
from validation import faults  # noqa: E402

REPO = HERE.parents[1]
OUT = REPO / "target/pixel_art"
REVIEWS = HERE / "reviews.json"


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
    return json.loads(REVIEWS.read_text(encoding="utf-8")) if REVIEWS.exists() else {}


def write_sheet(name, image, kind, **more):
    OUT.mkdir(parents=True, exist_ok=True)
    notes = faults(image, kind)
    path = OUT / f"{name}.png"
    sheet(name, image, kind, notes, **more).save(path)
    print(f"{path}\n  " + ("\n  ".join(notes) or "no fault measured"))


def draw_sheets(names):
    for name in names:
        picture = chosen(name)
        held = REPO / picture.path if picture.path else None
        write_sheet(name, picture.draw(), picture.kind,
                    before=Image.open(held).convert("RGBA") if held and held.exists() else None,
                    neighbours=[(Path(p).stem, Image.open(REPO / p).convert("RGBA")) for p in picture.beside],
                    top=picture.top() if picture.top else None)


def install(name, seen, notes):
    picture = chosen(name)
    if not picture.path:
        raise SystemExit(f"{name} is a study: it goes in no pack")
    image = picture.draw()
    if seen != code(image, name):
        raise SystemExit(f"{name}: this is not the code of its sheet. Draw the sheet again, look at it, read its code.")
    if len(notes.split()) < 5:
        raise SystemExit("say what you saw on the sheet, and what you mended since the first one")
    wrong = [f for f in faults(image, picture.kind) if not any(f.startswith(k) for k in picture.excused)]
    if wrong:
        raise SystemExit(f"{name} is not clean:\n  " + "\n  ".join(wrong))
    path = REPO / picture.path
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, optimize=True)
    kept = reviews()
    kept[name] = {"picture": digest(image), "notes": notes}
    REVIEWS.write_text(json.dumps(kept, indent=2, sort_keys=True, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{picture.path} written")


def check():
    wrong, kept = [], reviews()
    for name, picture in pictures().items():
        if not picture.path:
            continue
        drawn, path = digest(picture.draw()), REPO / picture.path
        if kept.get(name, {}).get("picture") != drawn:
            wrong.append(f"{name}: what the script draws now was not looked at")
        if not path.exists() or digest(Image.open(path)) != drawn:
            wrong.append(f"{name}: {picture.path} is not what the script draws")
    print("\n".join(wrong) or "every picture is what its script draws, and was looked at")
    return 1 if wrong else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list")
    commands.add_parser("check")
    one = commands.add_parser("sheet")
    one.add_argument("names", nargs="*")
    one.add_argument("--file", type=Path)
    one.add_argument("--top", type=Path)
    one.add_argument("--kind", choices=("item", "block"))
    one = commands.add_parser("install")
    one.add_argument("name")
    one.add_argument("--seen", required=True)
    one.add_argument("--notes", required=True)
    asked = parser.parse_args()
    if asked.command == "list":
        print("\n".join(f"{name:24} {p.kind:6} {p.path or '(a study)'}" for name, p in pictures().items()))
    elif asked.command == "check":
        sys.exit(check())
    elif asked.command == "install":
        install(asked.name, asked.seen, asked.notes)
    elif asked.file:
        if not asked.kind:
            parser.error("--file needs --kind")
        write_sheet(asked.file.stem, Image.open(asked.file).convert("RGBA"), asked.kind,
                    top=Image.open(asked.top).convert("RGBA") if asked.top else None)
    elif asked.names:
        draw_sheets(asked.names)
    else:
        parser.error("name a picture, or give --file")


if __name__ == "__main__":
    main()
