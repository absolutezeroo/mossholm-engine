"""Coats on trial: animals of the packs in hair laid another way (`fur.pelt`), beside how they are. Nothing of it enters a pack before the owner chooses
(`gallery.py trial NAME...`); then the animal's own line in `beasts.py` or `wilds.py` takes it, and its line here goes."""
from fur import Lay, pelt

TRIED = {
    # Short and close, but for the mane that hangs under the neck.
    "stag": pelt({"trunk": Lay(3.6, 0.72, 0.45, 0.2, 0.45, 0.08), "neck": Lay(4.0, 0.8, 0.85, 0.35, 0.4, 0.15), "head": Lay(1.6, 0.6, 0.0, 0, 0, 0.05)}, 18),
    # Thick and soft: a full brush, a ruff.
    "fox": pelt({"trunk": Lay(3.4, 0.75, 0.5, 0.3, 0.35, 0.1), "neck": Lay(3.2, 0.8, 0.75, 0.4, 0.3, 0.12), "tail": Lay(3.8, 0.85, 0.8, 0.4, 0.35, 0.15), "head": Lay(1.6, 0.6, 0.0, 0, 0, 0.05)}, 16),
    # Long guard hairs over the shoulders and the back.
    "wolf": pelt({"trunk": Lay(4.4, 0.78, 0.65, 0.3, 0.5, 0.1), "neck": Lay(4.2, 0.9, 0.85, 0.35, 0.35, 0.15), "tail": Lay(4.0, 0.85, 0.75, 0.3, 0.35, 0.12),
                  "head": Lay(1.8, 0.6, 0.1, 0.2, 0, 0.05)}, 20),
}
