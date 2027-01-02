"""What people make: wood, iron, cut stone, copper and glass put together in one face. Each pixel has a height, a matter and a tone of that matter;
the light comes last, from the upper left, so a part can be turned with its block and is still lit from where the others are.

A plate is a height, not a drawn edge: where it stands over what is round it, its upper and left sides take the light and its other sides, and
what lies under them, the shade."""
import math

import numpy as np
from PIL import Image

import relief as R

SIDE = R.SIDE
Y, X = np.mgrid[:SIDE, :SIDE]
MIDDLE = (SIDE - 1) / 2

# Eight tones of each matter, the darkest first. What glows is a matter of its own.
TONES = {
    "stone": ("#35363a", "#47484b", "#5a5b5e", "#6c6d6f", "#7e7f80", "#908f8f", "#a3a29f", "#b9b8b3"),
    "pale": ("#6b6c70", "#7d7e82", "#8f9093", "#9d9ea0", "#a8a9aa", "#b3b3b2", "#c1c0bd", "#d2d1cc"),
    "wood": ("#3b2612", "#5a3d1e", "#7d5a30", "#8a6538", "#966f3f", "#a47c48", "#b58e58", "#cba86f"),
    # The oak of `art/woods.py`, its joints darker; and the old wood of what holds things.
    "oak": ("#4a361b", "#6b5029", "#7f6034", "#8e6e42", "#9c7c4b", "#a98a55", "#b89e6c", "#c8b283"),
    "old wood": ("#2c1e10", "#432e18", "#5a4023", "#6d4f2c", "#7e5d36", "#8f6d42", "#a27f51", "#b99767"),
    "iron": ("#1b1d21", "#2f3237", "#484c52", "#6a6f75", "#8c9299", "#b3b9be", "#d5dadd", "#ffffff"),
    "dark": ("#121316", "#1d1f23", "#292c31", "#363a40", "#454a51", "#585e66", "#737a83", "#98a0a8"),
    "copper": ("#2e110b", "#54200f", "#7b3320", "#954127", "#b04f2e", "#cf6a40", "#e88d60", "#ffc6a2"),
    "cold": ("#1c0b08", "#2e110b", "#411910", "#542216", "#6a2c1b", "#803721", "#9a4a30", "#b9684a"),
    "hot": ("#8c2a0c", "#b83c10", "#e05a16", "#f57a26", "#ff9a3e", "#ffbc62", "#ffdd97", "#fff6d8"),
    "flame": ("#a8480c", "#d8690f", "#f58a14", "#fda91f", "#ffc938", "#ffe062", "#fff3a0", "#fffde6"),
    "ember": ("#4d1207", "#6c1c09", "#8e290b", "#b0370d", "#d24a10", "#ec6218", "#ff7e28", "#ffa550"),
    "slime": ("#1f5a2a", "#2f7a38", "#439a48", "#5ab85a", "#74cf70", "#93e28b", "#bcf3b0", "#f0ffe8"),
    "gold": ("#8e5910", "#b57814", "#d3941c", "#e8ad29", "#f6c338", "#fdd858", "#ffec94", "#fffbd8"),
    "bright copper": ("#6e2b1a", "#8d3d25", "#a84d31", "#bf6040", "#d07551", "#de8c69", "#eda98a", "#fdd0b8"),
    "pale iron": ("#6b7178", "#8b9198", "#a5abb1", "#b9bec3", "#cacfd3", "#d9dde0", "#e9ecee", "#ffffff"),
    "void": ("#08090b", "#0e0f12", "#15171a", "#1e2024", "#282b30", "#34383e", "#454a51", "#5b616a"),
    "glass": ("#0d1a24", "#16303f", "#22495c", "#326a80", "#4b8fa5", "#77b6c7", "#b3dde6", "#f3fdff"),
    "lead": ("#15100e", "#221a16", "#31261f", "#43352b", "#57463a", "#6e5a4b", "#8a7463", "#b09a87"),
    "amber": ("#2b180f", "#4a2a16", "#68391b", "#824a22", "#94582c", "#a8693a", "#c08653", "#dcae86"),
    "lit amber": ("#7a3208", "#b4560f", "#e07f1c", "#f5a233", "#fdc055", "#ffd980", "#ffedb4", "#fffbe8"),
    # Cloth, paint and paper: what a stall is known by from afar.
    "cream": ("#6e5a3c", "#93794f", "#b89c6c", "#d3ba8a", "#e4cfa3", "#efdfba", "#f7ecd0", "#fffaea"),
    "ochre": ("#5c3208", "#85490c", "#ad6613", "#ca801c", "#de9a2c", "#eeb548", "#f8cf72", "#ffe9a8"),
    "green": ("#0f2e22", "#17452f", "#22603f", "#2f7a4e", "#41935f", "#5cab75", "#82c496", "#b4dfbf"),
    "plum": ("#33102c", "#501b44", "#6d2a5c", "#883a73", "#a04e89", "#b8689f", "#cf8bb8", "#e8b9d6"),
    "blue": ("#12203f", "#1c3260", "#284881", "#365f9f", "#4a78b9", "#6793cd", "#8fb2e0", "#c0d6f0"),
    "violet": ("#241440", "#382060", "#4e3082", "#6643a0", "#7e5bb8", "#9879cb", "#b59ddd", "#d8caf0"),
}
# The most colours of a face: four or five tones of each matter, and a machine is made of four or five.
MOST = 24
_OF = {name: k for k, name in enumerate(TONES)}
_COLOURS = np.array([[[int(tone[k:k + 2], 16) for k in (1, 3, 5)] for tone in tones] for tones in TONES.values()], np.uint8)


def uneven(seed, wide, high):
    """`relief.rough`, a number a pixel."""
    return R.rough(seed, wide, high)[R.FINE // 2::R.FINE, R.FINE // 2::R.FINE]


def within(x0, y0, x1, y1):
    return (X >= x0) & (X <= x1) & (Y >= y0) & (Y <= y1)


def round_(radius, x=MIDDLE, y=MIDDLE):
    return (X - x) ** 2 + (Y - y) ** 2 <= radius * radius


def beside(mask, ways=((1, 0), (-1, 0), (0, 1), (0, -1))):
    """`mask` and the pixels that touch it."""
    out = np.zeros_like(mask)
    for dx, dy in ways:
        out |= np.roll(np.roll(mask, dx, 1), dy, 0)
    return out


def from_(mask):
    """How far each pixel is from the nearest of `mask`."""
    points = np.argwhere(mask)
    return np.sqrt(((np.stack([Y, X], -1)[:, :, None] - points[None, None]) ** 2).sum(-1)).min(-1)


class Work:
    def __init__(self, matter="stone", tone=3.5, height=0.0):
        self.height, self.tone = np.full((SIDE, SIDE), height), np.full((SIDE, SIDE), float(tone))
        self.matter = np.full((SIDE, SIDE), _OF[matter])
        # How much of the light falls on it: none where the tones say it all.
        self.takes = np.ones((SIDE, SIDE))
        self.there = np.ones((SIDE, SIDE), bool)

    def lay(self, mask, matter, tone, height=0.0, takes=0.0):
        """Anything over what is there. `tone`: one for all, or one a pixel. `takes`: how much light falls on it, `None` for what fell there before."""
        self.matter[mask] = _OF[matter]
        self.tone[mask] = tone[mask] if isinstance(tone, np.ndarray) else tone
        self.height[mask] = height
        if takes is not None:
            self.takes[mask] = takes
        return self

    def plate(self, x0, y0, x1, y1, matter, tone, height, takes=1.0):
        return self.lay(within(x0, y0, x1, y1), matter, tone, height, takes)

    def is_(self, matter):
        return self.matter == _OF[matter]

    def add(self, mask, much):
        self.tone[mask] += much[mask] if isinstance(much, np.ndarray) else much
        return self

    def rivet(self, x, y, matter="iron"):
        for dx, dy, tone in ((0, 0, 7), (1, 0, 5), (0, 1, 5), (1, 1, 2)):
            self.lay(within(x + dx, y + dy, x + dx, y + dy), matter, tone, self.height[y + dy, x + dx])
        return self

    def corner(self, x, y, long=5, height=2.6):
        """An iron plate over the corner whose last pixel is (x, y): an L, and a rivet in its bend."""
        right, down = (1 if x == 0 else -1), (1 if y == 0 else -1)
        for far_x, far_y in ((x + right * (long - 1), y + down * 2), (x + right * 2, y + down * (long - 1))):
            self.plate(min(x, far_x), min(y, far_y), max(x, far_x), max(y, far_y), "iron", 4.6, height)
        return self.rivet(1 if x == 0 else x - 2, 1 if y == 0 else y - 2)

    def corners(self, long=5):
        for x in (0, SIDE - 1):
            for y in (0, SIDE - 1):
                self.corner(x, y, long)
        return self

    def hung(self, rows, letters, x, y):
        """A small thing drawn by hand, one letter a pixel (`letters`: its matter and tone), and its shade on what is behind it."""
        here = np.zeros_like(self.there)
        for j, row in enumerate(rows):
            for i, letter in enumerate(row):
                here[y + j, x + i] = letter != "."
        self.add(np.roll(np.roll(here, 1, 0), 1, 1) & ~here, -1.7)
        for j, row in enumerate(rows):
            for i, letter in enumerate(row):
                if letter != ".":
                    self.lay(within(x + i, y + j, x + i, y + j), *letters[letter], self.height[y + j, x + i])
        return self

    def image(self, turn=0, mirrored=False):
        """The picture, once its light is laid. `turn`: how many quarters of a turn it makes first, to the left; `mirrored`: seen from behind."""
        height, tone, matter, takes, there = (np.rot90(v[:, ::-1] if mirrored else v, turn) for v in (self.height, self.tone, self.matter, self.takes, self.there))
        wide = np.pad(height, 1, mode="edge")
        left, right, over, under = wide[1:-1, :-2], wide[1:-1, 2:], wide[:-2, 1:-1], wide[2:, 1:-1]
        step = lambda difference: np.clip(difference, 0, 1.6)
        light = (0.75 * step(height - left) + 1.05 * step(height - over) - 0.8 * step(height - right) - 1.1 * step(height - under)
                 - 0.95 * step(over - height) - 0.6 * step(left - height) + 0.25 * step(under - height))
        rgb = _COLOURS[matter, np.clip(np.round(tone + takes * light), 0, 7).astype(int)]
        return Image.fromarray(np.dstack([rgb, (there * 255).astype(np.uint8)]))

    def glowing(self, far, reach, much=0.5):
        """The picture, what is hot in it lighting what is round it, in two strengths. `far`: how far each pixel is from the heat."""
        out = np.array(self.image()).astype(float)
        cold = ~self.is_("hot")
        for limit, part in ((reach, 0.16 * much / 0.5), (reach * 0.62, 0.22 * much / 0.5)):
            on = cold & (far <= limit)
            own = out[on, :3]
            out[on, :3] = own * (1 - part) + np.array([255, 110, 35]) * part * (0.25 + 0.75 * own.mean(1, keepdims=True) / 150)
        return Image.fromarray(fewer(np.clip(out, 0, 255).round().astype(np.uint8), MOST))


def fewer(pixels, most):
    """The same picture in `most` colours: the one seen least goes to the one nearest it, again and again. Light laid over six matters
    makes a tone of its own on each tone, and most are seen by nobody."""
    colours, which, count = np.unique(pixels.reshape(-1, 4), axis=0, return_inverse=True, return_counts=True)
    which, count = which.ravel(), count.astype(float)
    far = ((colours[:, None].astype(float) - colours[None]) ** 2).sum(-1) + np.diag(np.full(len(colours), np.inf))
    while np.isfinite(count).sum() > most:
        least = count.argmin()
        near = np.where(np.isfinite(count), far[least], np.inf).argmin()
        which[which == least] = near
        count[near] += count[least]
        count[least] = np.inf
    return colours[which].reshape(pixels.shape)


def cobbles(seed, stones, turn=0, tone=3.25, much=1.9, goes_on=False):
    """The tones of round stones of (x, y, half width, half height, turn in degrees), each sunk in the shade between them. `turn`: that of the
    picture they will be in, for they are lit as they will stand. `goes_on`: what runs off one side comes back on the other."""
    bend_x, bend_y = 0.55 * R.rough(seed + 1, 2), 0.55 * R.rough(seed + 2, 2)
    fine_y, fine_x = (np.mgrid[:R.N, :R.N] + 0.5) / R.FINE
    far = []
    for x, y, wide, high, lean in stones:
        c, s = math.cos(math.radians(lean)), math.sin(math.radians(lean))
        dx, dy = R.near(x, y) if goes_on else (fine_x - x, fine_y - y)
        dx, dy = dx + bend_x, dy + bend_y
        far.append((np.abs((dx * c + dy * s) / wide) ** 2.4 + np.abs((dy * c - dx * s) / high) ** 2.4) ** (1 / 2.4))
    far = np.array(far)
    first, second = np.sort(far, 0)[:2]
    own = np.random.default_rng(seed).choice((-1, -0.4, 0, 0.4, 1), len(stones))[far.argmin(0)]
    # How far in the stone it is: from the ground round it, and from the stone beside it.
    inside = np.clip(np.minimum((second - first) * 1.5 - 0.06, 1.1 - first), 0, 1)
    hump = np.sqrt(np.clip(1 - (1 - inside) ** 2, 0, 1))
    height = R.soft(4.6 * hump, 0.35) + 0.2 * R.rough(seed + 7, 0.9, 0.75)
    height, own, hump, spots, inside = (np.rot90(v, turn) for v in (height, own, hump, R.rough(seed + 11, 0.55), inside))
    light = R.lit(height, (0.3 * own + 0.26 * spots) * np.clip(inside * 3, 0, 1) + 1.5 * hump, 0.62, 0.25, 0.5)
    return np.rot90(tone + much * (light - light.mean()) / light.std(), -turn)


def boards(work, x0, y0, x1, y1, joints, seed, height, tone=4.4, matter="wood", upright=False):
    """Planks laid level, or `upright`, with their grain. `joints`: the rows, or the columns, between them."""
    here = within(x0, y0, x1, y1)
    work.plate(x0, y0, x1, y1, matter, tone, height)
    own = np.random.default_rng(seed).uniform(-0.45, 0.45, len(joints) + 1)[np.searchsorted(joints, X if upright else Y)]
    way = (lambda long, high: (high, long)) if upright else (lambda long, high: (long, high))
    for grain in (own, 0.55 * uneven(seed, *way(5, 0.55)), 0.35 * uneven(seed + 1, *way(3, 0.5))):
        work.add(here, grain)
    for at in joints:
        work.plate(*((at, y0, at, y1) if upright else (x0, at, x1, at)), matter, 1.2, height - 0.8)
    return work


def panel(stones, seed, top=0, turn=0):
    """Cut stone all round a panel of cobbles that lies a little lower: what every machine of stone is built in."""
    work = Work("stone", 5.2 if top == 0 else 5.1, 2.0)
    work.add(work.there, 0.35 * uneven(3, 2.2, 1.0))
    sunk, far = within(2, top + 2, 29, 29), within(3, top + 3, 28, 28)
    work.lay(sunk, "stone", np.clip(cobbles(seed, stones, turn), *((0.4, 6.6) if top == 0 else (0.5, 6.5))), 0.0, 0.55)
    edge = sunk & ~far
    work.tone[edge] = np.minimum(work.tone[edge] - (1.2 if top == 0 else 1.1), 2.2)
    return work


def inlay(work, mask, matter, tone):
    """Metal let into a slab: a groove, dark above and lit below, then what fills it."""
    groove = beside(mask) & within(1, 1, SIDE - 2, SIDE - 2) & ~mask
    shade = groove & (np.roll(mask, -1, 0) | np.roll(mask, -1, 1))
    return work.lay(shade, "pale", 1.3).lay(groove & ~shade, "pale", 6.2).lay(mask, matter, tone)


def _apart(free):
    """Each place that lines close off, as a mask."""
    left = {(int(y), int(x)) for y, x in np.argwhere(free)}
    while left:
        todo = [min(left)]
        left.discard(todo[0])
        out = np.zeros_like(free)
        while todo:
            y, x = todo.pop()
            out[y, x] = True
            for near in ((y + 1, x), (y - 1, x), (y, x + 1), (y, x - 1)):
                if near in left:
                    left.discard(near)
                    todo.append(near)
        yield out


def leaded(lines, lit, seed=3):
    """Glass held in dark metal, `lines`. Lit, each pane is brightest in its middle, for the light is behind it; unlit, it is one tone with the
    sky aslant over it: shaded as a cushion it looks like leather."""
    work, far = Work("lit amber" if lit else "amber", 0), from_(lines)
    for pane in _apart(~lines):
        cy, cx, most = Y[pane].mean(), X[pane].mean(), far[pane].max()
        deep, aslant = far / most, (X - cx) + (Y - cy)
        if lit:
            tone = 1.6 + 5.6 * np.clip(deep * 1.15, 0, 1) ** 0.75 - 0.55 * aslant / (2 * most)
        else:
            tone = 2.1 + 1.5 * np.clip(deep * 2, 0, 1) + 0.9 * (abs(aslant + most * 0.35) < most * 0.3) - 0.25 * aslant / (2 * most)
        work.tone[pane] = tone[pane]
    work.add(work.there, 0.35 * uneven(seed, 1.6, 1.2))
    under, over = np.roll(~lines, 1, 0) | np.roll(~lines, 1, 1), np.roll(~lines, -1, 0) | np.roll(~lines, -1, 1)
    metal = np.select([~within(0, 0, 30, 30) & (X > 0) & (Y > 0), ~within(1, 1, 30, 30), under, over], [1.2, 3.4, 1.6, 3.9], 3.0)
    work.lay(lines, "lead", metal)
    work.takes[:] = 0
    return work
