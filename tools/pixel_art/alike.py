"""Which textures of the packs have the same drawing, whatever their colours: eight woods cut from one plank look like one wood.

Two faces are compared by their lights and darks alone, slid over one another every way. 1 is the same drawing, 0.2 two that
have nothing in common; what is asked to match (a lamp lit and not, a door's two sides) is known by its name."""
import functools

import numpy as np
from PIL import Image

from catalogue import PACK, REPO
from tiling import lightness

SAME = 0.8
FRAME = 4
# Ends of names that say the same thing in another state, or another side of it.
STATES = ("_on", "_off", "_sticky", "_back", "_top", "_bottom", "_side", "_base", "_middle", "_tip", "_filled", "_glow", "_flow", "_still")


def pattern(image, name=""):
    """The lights and darks of a face, its mean taken away and its contrast made one; `None` for a plain one. A hole has
    the mean tone: what is compared is what is drawn round it. Of a face with a frame, by its `name`, the inside alone: two machines, two
    ends of a log have the same frame and are not the same."""
    image = image.convert("RGBA")
    if image.height > image.width:
        # Of a strip, its first frame.
        image = image.crop((0, 0, image.width, image.width))
    if image.width != 32 or image.height != 32 or not image.getchannel("A").getextrema()[1]:
        return None
    light = np.array(lightness(image))
    import matters  # it measures matters with this module
    if (matters.matter(name) or ("", ""))[1] == "face":
        inside = light[FRAME:-FRAME, FRAME:-FRAME].mean()
        light = np.pad(light[FRAME:-FRAME, FRAME:-FRAME], FRAME, constant_values=inside)
    return None if light.std() < 0.004 else np.fft.fft2((light - light.mean()) / light.std())


def alike(one, other):
    return float(np.fft.ifft2(one * np.conj(other)).real.max() / one.size)


def root(name):
    for end in STATES:
        name = name.removesuffix(end)
    return name


@functools.lru_cache(maxsize=None)
def patterns(pack=PACK):
    found = {}
    for path in sorted((REPO / pack / "assets/textures/blocks").glob("*.png")):
        if (made := pattern(Image.open(path), path.stem)) is not None:
            found[path.stem] = made
    return found


def nearest(image, name, most=4):
    """[(how alike, the texture)] of the pack, the most alike first, but for other states of itself."""
    made = pattern(image, name)
    if made is None:
        return []
    return sorted(((alike(made, other), near) for near, other in patterns().items() if root(near) != root(name)), reverse=True)[:most]


def families(least=SAME):
    """The groups of textures that are one drawing, the largest first."""
    all_, groups = patterns(), {}
    names = list(all_)
    of = {name: name for name in names}

    def head(name):
        while of[name] != name:
            name = of[name]
        return name

    for i, one in enumerate(names):
        for other in names[i + 1:]:
            if root(one) != root(other) and alike(all_[one], all_[other]) >= least:
                of[head(one)] = head(other)
    for name in names:
        groups.setdefault(head(name), []).append(name)
    return sorted((sorted(group) for group in groups.values() if len(group) > 1), key=len, reverse=True)


if __name__ == "__main__":
    for group in families():
        print(f"{len(group)} of one drawing: {' '.join(group)}")
