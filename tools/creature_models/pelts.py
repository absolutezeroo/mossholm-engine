"""The coats of hair laid lock over lock (`fur.pelt`): how long it is, and where it parts, on each animal that has one.

`PELTS` are those the animals of the packs wear. `TRIED` are on trial, shown under the coat the animal has (`gallery.py trial NAME...`), and enter no pack before the
owner chooses; then the line goes up into `PELTS`."""
from fur import Lay, pelt

PELTS = {
    # Short and close, but for the mane that hangs under the neck.
    "stag": pelt({"trunk": Lay(3.6, 0.72, 0.45, 0.2, 0.45, 0.08), "neck": Lay(4.0, 0.8, 0.85, 0.35, 0.4, 0.15), "head": Lay(1.6, 0.6, 0.0, 0, 0, 0.05)}, 18),
    # Thick and soft: a full brush, a ruff.
    "fox": pelt({"trunk": Lay(3.4, 0.75, 0.5, 0.3, 0.35, 0.1), "neck": Lay(3.2, 0.8, 0.75, 0.4, 0.3, 0.12), "tail": Lay(3.8, 0.85, 0.8, 0.4, 0.35, 0.15), "head": Lay(1.6, 0.6, 0.0, 0, 0, 0.05)}, 16),
    # Long guard hairs over the shoulders and the back.
    "wolf": pelt({"trunk": Lay(4.4, 0.78, 0.65, 0.3, 0.5, 0.1), "neck": Lay(4.2, 0.9, 0.85, 0.35, 0.35, 0.15), "tail": Lay(4.0, 0.85, 0.75, 0.3, 0.35, 0.12),
                  "head": Lay(1.8, 0.6, 0.1, 0.2, 0, 0.05)}, 20),
}
TRIED = {}
