"""What a block's face is made of, and how the faces of that matter measure: a rock, a flower and an ore are not asked the same.

`RANGES` holds, for each matter, between what and what eight drawings out of ten of it lie, in our packs and in Faithful's (numbers
alone: no picture is kept). Out of them is a warning, never a fault: it may be right, and the notes say why. They are written again
by `python tools/pixel_art/matters.py FOLDER...`, over folders of block textures."""
import json
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image

import alike
from clusters import clusters
from tiling import lightness

HERE = Path(__file__).resolve().parent
KEPT = HERE / "ranges.json"
# The first that fits the name wins. A matter goes on from block to block (`block`), or is a `face` or a `plant`.
MATTERS = [
    ("plant", "plant", r"coral(?!_block)|plants_|reeds|kelp|seagrass|sapling|flower|tulip|fern|grass$|vine|cobweb|torch|lever|redstone_dust|crop|stage\d|roots|sprout|mushroom$|ladder|rail|dead_bush|lily|dripleaf|bamboo_stalk|candle|_fan"),
    ("drawn", "face", r"_front|_back|piston|barrel|door|furnace|crafting|table|bookshelf|comparator|repeater|observer|hopper|dropper|dispenser|conveyor|fan_|lamp|shelf|loom|smoker|anvil|cauldron|lantern|beacon|command|structure|jigsaw|glass|_glow|overlay|lectern|composter|campfire|bell|chest|amber_block|redstone_block|sandstone|log_top|stem_top|chiseled|melon|pumpkin|hay|cactus|tnt|sponge|glazed|spike|grate|bulb|portal|rod|cake|egg|froglight|target|lodestone|note|juke|spawner|vault|cut_"),
    ("ore", "block", r"_ore$"),
    ("planks", "block", r"planks"),
    ("bark", "block", r"log(_side)?$|stem(_side)?$|wood$|hyphae"),
    ("leaves", "block", r"leaves"),
    ("masonry", "block", r"brick|cobble|tiles|polished|smooth_stone"),
    ("crystal", "block", r"amethyst|crystal|prismarine|diamond_block|emerald_block|lapis_block|quartz_block"),
    ("metal", "block", r"(iron|gold|copper|netherite|coal)_block|raw_\w+_block"),
    ("ice", "block", r"ice|snow"),
    ("soil", "block", r"dirt|mud|podzol|soul_s|clay|mycelium|farmland|path|peat|terracotta"),
    ("grain", "block", r"sand|gravel|powder"),
    ("growth", "block", r"moss|grass_block|coral_block|sculk|wart|nylium|shroomlight|slime|honey|mushroom"),
    ("liquid", "face", r"water|lava|magma"),
    ("cloth", "block", r"wool|concrete|carpet"),
    ("rock", "block", r"stone|andesite|diorite|granite|tuff|calcite|basalt|deepslate|obsidian|bedrock|netherrack|rock"),
]
# The measure, and the rule that says it is too low, and too high.
JUDGED = {"contrast": ("insufficient_contrast", "excessive_contrast"), "marks": ("inconsistent_density", "inconsistent_density"),
          "way": ("directional_bias", "directional_bias")}
# Fewer drawings than this say nothing of a matter: fourteen planks that are one plank in fourteen colours are one.
ENOUGH = 6
# Past a bound by this share of it, a warning: a bound is not an edge one falls from.
SLACK = 0.15


def matter(name):
    """(the matter, its kind) of a texture by its name; `None` for one no matter is known of."""
    return next(((matter, kind) for matter, kind, says in MATTERS if re.search(says, name)), None)


def measures(image):
    """The numbers of a face, as it lies beside itself."""
    image = image.convert("RGBA")
    light = np.array(lightness(image))
    seen = np.array(image)[..., 3] > 0
    if not seen.any():
        return {"light": 0.0, "contrast": 0.0, "marks": 0.0, "way": 0.0, "slope": 0.0, "far": 0.0}
    inside = light[seen]
    across, down = np.abs(light - np.roll(light, 1, 1)), np.abs(light - np.roll(light, 1, 0))
    sizes = np.array([len(group) for group in clusters(image, wrap=True)])
    halves = [light[:, :len(light) // 2].mean() - light[:, len(light) // 2:].mean(), light[:len(light) // 2].mean() - light[len(light) // 2:].mean()]
    eighth = light[:light.shape[0] // 4 * 4, :light.shape[1] // 4 * 4].reshape(light.shape[0] // 4, 4, light.shape[1] // 4, 4).mean((1, 3))
    return {
        "light": float(inside.mean()),
        "contrast": float(inside.std()),
        # How many pixels the mark has that a pixel taken at random is in, as a power of two.
        "marks": float(np.log2((sizes ** 2).sum() / sizes.sum())),
        # Above 0 its marks lie level, below 0 they stand; 1 is twice as long one way.
        "way": float(np.log2(max(down.mean(), 1e-4) / max(across.mean(), 1e-4))),
        # Between one half and the other, against its contrast.
        "slope": float(max(map(abs, halves)) / max(inside.std(), 1e-4)),
        # What of its contrast is left when four by four pixels are one.
        "far": float(eighth.std() / max(inside.std(), 1e-4)),
    }


def ranges():
    return json.loads(KEPT.read_text(encoding="utf-8")) if KEPT.exists() else {}


def write(folders):
    held = {}
    for path in sorted(path for folder in folders for path in Path(folder).rglob("*.png")):
        known = matter(path.stem)
        image = Image.open(path).convert("RGBA")
        if not known or known[1] != "block" or image.width != 32 or image.height != 32:
            continue
        drawing, others = alike.pattern(image), held.setdefault(known[0], [])
        # Those that are plain are one drawing too.
        same = (lambda other: other is None) if drawing is None else (lambda other: other is not None and alike.alike(drawing, other) >= alike.SAME)
        if not any(same(other) for other, _ in others):
            others.append((drawing, measures(image)))
    held = {name: [m for _, m in of] for name, of in held.items() if len(of) >= ENOUGH}
    kept = {name: {"drawings": len(of), **{key: [round(float(v), 3) for v in np.quantile([m[key] for m in of], (0.1, 0.5, 0.9))]
                                        for key in of[0]}} for name, of in sorted(held.items())}
    KEPT.write_text(json.dumps(kept, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    return kept


if __name__ == "__main__":
    for name, says in write(sys.argv[1:]).items():
        print(f"{name:10} {says.pop('drawings'):4} drawings  " + "  ".join(f"{key} {low:.2f} {middle:.2f} {high:.2f}" for key, (low, middle, high) in says.items()))
