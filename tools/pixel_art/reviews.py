"""What was seen of each picture, kept beside the scripts: only what nothing else says. Its colours, its faults, its path and its
state are worked out again each time (`studio.py report`), so that no file says what is no longer true; who changed it and when is
in git. The pictures tried on the way are in `target/pixel_art/rounds/`, never in the repository."""
import json
from pathlib import Path

# 1 was the pictures alone, without a number. 2: `{"format": 2, "pictures": {name: {...}}}`.
FORMAT = 2


def load(path):
    path = Path(path)
    if not path.exists():
        return {}
    said = json.loads(path.read_text(encoding="utf-8"))
    if "format" not in said:
        return said
    if said["format"] > FORMAT:
        raise SystemExit(f"{path}: written by a later version of this tool ({said['format']}, here {FORMAT})")
    return said["pictures"]


def keep(path, pictures):
    Path(path).write_text(json.dumps({"format": FORMAT, "pictures": pictures}, indent=2, sort_keys=True, ensure_ascii=False) + "\n", encoding="utf-8")


class Rounds:
    """The pictures a script drew one after the other: one file each time it drew another."""

    def __init__(self, folder):
        self.folder = Path(folder)

    def all(self, name):
        return sorted((self.folder / name).glob("*.png"))

    def add(self, name, image, digest):
        known = self.all(name)
        if known and known[-1].stem.split("-")[1] == digest[:12]:
            return
        (self.folder / name).mkdir(parents=True, exist_ok=True)
        image.save(self.folder / name / f"{len(known) + 1:03}-{digest[:12]}.png")

    def since(self, name, installed=None):
        """Those drawn since the one that is in the pack, all of them for a new one."""
        known = self.all(name)
        at = [k for k, path in enumerate(known) if installed and path.stem.split("-")[1] == installed[:12]]
        return known[at[-1] + 1:] if at else known
