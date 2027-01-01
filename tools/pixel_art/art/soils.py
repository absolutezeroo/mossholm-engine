"""The ground: grass, sand, gravel. Earth is Faithful's: the owner likes it better than the two that were drawn here. Each has the mean colour
of what it took the place of, for the tint of the biomes and what lies beside it were made for that."""
from PIL import Image

import soil
from palette import rgba
from picture import Picture

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"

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
    "grass_block_top": Picture(f"{BLOCKS}grass_block_top.png", _grass, kind="block", beside=_at("dirt", "sand")),
    "grass_block_side_overlay": Picture(f"{BLOCKS}grass_block_side_overlay.png", _fringe, kind="face", beside=_at("dirt", "stone")),
    "sand": Picture(f"{BLOCKS}sand.png", _sand, kind="block", beside=_at("dirt", "gravel")),
    "gravel": Picture(f"{BLOCKS}gravel.png", _gravel, kind="block", beside=_at("sand", "stone")),
}
