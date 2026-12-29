"""The pictures of what is eaten and drunk, of what animals leave, and of the buckets (`assets/textures/items/` of the game pack), from a copy of the
Faithful 32x resource pack: most of them as they are, each potion its bottle over what fills it, tinted, and the
venison a darker beef.

Usage: python tools/item_pictures/consumed.py <folder of Faithful 32x, the one that holds `assets/`>
Credited in the pack's `CREDITS.md`.
"""
import shutil, sys
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parents[2] / "content/mossholm_survival/assets/textures/items"
AS_IT_IS = [
    "apple", "bowl", "bread", "bucket", "dried_kelp", "glass_bottle", "golden_apple", "honey_bottle", "lava_bucket",
    "mushroom_stew", "water_bucket", "beef", "cooked_beef", "mutton", "cooked_mutton", "chicken", "cooked_chicken",
    "leather", "feather",
]
# As they are, under a name of ours.
RENAMED = {
    "pork": "porkchop", "cooked_pork": "cooked_porkchop", "rabbit_meat": "rabbit", "cooked_rabbit_meat": "cooked_rabbit",
}
# Beef through a dark red: Faithful has no meat of a deer.
VENISON = "#b090a0"
# What fills the bottle of each status: ours, near the tint of its look (`assets/statuses/`).
POTIONS = {
    "feather_fall": "#d9e2f0", "fire_resistance": "#f0902e", "leaping": "#4fd67a", "poison": "#6fae3f",
    "regeneration": "#ef6f93", "slowness": "#6d7f9c", "swiftness": "#5cc8f2",
}


def tinted(image, colour):
    r, g, b = (int(colour[i:i + 2], 16) for i in (1, 3, 5))
    image = image.convert("RGBA")
    image.putdata([(p[0] * r // 255, p[1] * g // 255, p[2] * b // 255, p[3]) for p in image.getdata()])
    return image


def main():
    source = Path(sys.argv[1]) / "assets/minecraft/textures/item"
    for name in AS_IT_IS:
        shutil.copyfile(source / f"{name}.png", OUT / f"{name}.png")
    for name, theirs in RENAMED.items():
        shutil.copyfile(source / f"{theirs}.png", OUT / f"{name}.png")
    for name, theirs in (("venison", "beef"), ("cooked_venison", "cooked_beef")):
        tinted(Image.open(source / f"{theirs}.png"), VENISON).save(OUT / f"{name}.png", optimize=True)
    bottle, inside = (Image.open(source / f"{name}.png").convert("RGBA") for name in ("potion", "potion_overlay"))
    for name, colour in POTIONS.items():
        image = Image.alpha_composite(tinted(inside, colour), bottle)
        image.save(OUT / f"potion_of_{name}.png", optimize=True)


if __name__ == "__main__":
    main()
