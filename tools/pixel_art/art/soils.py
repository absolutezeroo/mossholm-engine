"""The ground: earth, grass, sand, gravel. Each has the mean colour of what it took the place of, for what lies beside it (the side of podzol,
coarse earth) and the tint of the biomes were made for that."""
from PIL import Image

import soil
from palette import rgba
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"

PEBBLES = {"two": ("ab", "bc"), "flat": (".ab", "bbc"), "long": ("ab.", "bbc", ".c."), "low": ("ab", "cc")}


EARTH = ("#573b26", "#735138", "#886142", "#a0734d", "#ba885c")


def _dirt(seed=29):
    earth = soil.clods(EARTH, (10, 24, 33, 24, 9), seed).image()
    return soil.strewn(earth, PEBBLES, {"a": "#a39a90", "b": "#857c74", "c": "#625a54"},
                       (("two", 5, 5), ("flat", 22, 9), ("long", 12, 19), ("two", 27, 24), ("low", 3, 28)))


# Grey: the block's tint colours it.
GRASS = ("#727272", "#818181", "#8e8e8e", "#9b9b9b", "#aaaaaa", "#bababa")


def _grass(seed=2):
    return soil.of_tones(soil.blades(seed), GRASS)


def _fringe():
    out = Image.new("RGBA", (soil.SIDE, soil.SIDE), (0, 0, 0, 0))
    for at, tone in soil.fringe(soil.blades(2), 5).items():
        out.putpixel(at, rgba(GRASS[tone]))
    return out


def _sand(seed=63):
    return soil.grains(("#cdb688", "#d6c596", "#dccfa3", "#e3dab0", "#ece7c6"), (6, 25, 40, 24, 5), seed).image()


def _gravel():
    return soil.pebbles((("#605c5c", "#726e6d", "#827f7e", "#929090", "#a7a5a4"), ("#625a58", "#756b68", "#877c78", "#988d89", "#ada19d"),
                         ("#5e6164", "#707376", "#808487", "#909496", "#a5a9aa")), (12, 24, 31, 23, 10), 8)


def _at(*names):
    return tuple(f"{BLOCKS}{name}.png" for name in names)


PICTURES = {
    "dirt": Picture(f"{BLOCKS}dirt.png", _dirt, kind="block", beside=_at("stone", "grass_block_top")),
    "grass_block_top": Picture(f"{BLOCKS}grass_block_top.png", _grass, kind="block", beside=_at("dirt", "sand")),
    "grass_block_side_overlay": Picture(f"{BLOCKS}grass_block_side_overlay.png", _fringe, kind="face", beside=_at("dirt", "stone")),
    "sand": Picture(f"{BLOCKS}sand.png", _sand, kind="block", beside=_at("dirt", "gravel")),
    "gravel": Picture(f"{BLOCKS}gravel.png", _gravel, kind="block", beside=_at("sand", "stone")),
}
