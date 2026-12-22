"""Puts the separate tiles of a connected texture into the one strip the game reads.

Resource packs ship a connected texture as one PNG a tile, numbered 0.png, 1.png, ...; ours is a
vertical strip of them in the same order, with a `.mossmeta` beside it (ADR 0022, stage C).

    python tools/connected_textures/build.py <folder of tiles> <strip.png> <method>

Methods: full (47 tiles), compact (5), horizontal, vertical (4), top (2). The strip and its
`.mossmeta` are written side by side; a file already there is never overwritten. Needs Pillow.
"""

import sys
from pathlib import Path

from PIL import Image

SIDE = 32
TILES = {"full": 47, "compact": 5, "horizontal": 4, "vertical": 4, "top": 2}


def main() -> None:
    if len(sys.argv) != 4 or sys.argv[3] not in TILES:
        sys.exit(__doc__)
    folder, strip, method = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
    meta = strip.with_suffix(".mossmeta")
    for path in (strip, meta):
        if path.exists():
            sys.exit(f"{path} already exists")
    count = TILES[method]
    image = Image.new("RGBA", (SIDE, SIDE * count))
    for number in range(count):
        path = folder / f"{number}.png"
        if not path.is_file():
            sys.exit(f"{path} is missing: `{method}` has {count} tiles")
        tile = Image.open(path).convert("RGBA")
        if tile.size != (SIDE, SIDE):
            sys.exit(f"{path} is {tile.width}x{tile.height}, not {SIDE}x{SIDE}")
        image.paste(tile, (0, SIDE * number))
    image.save(strip, optimize=True)
    meta.write_text(
        f"// How `{strip.name}` is drawn (ADR 0022 stage C). Format: `TextureMeta` in\n"
        "// crates/game_content/src/texture_meta.rs.\n"
        f"(tiles: {method})\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"{strip}: {count} tiles")


if __name__ == "__main__":
    main()
