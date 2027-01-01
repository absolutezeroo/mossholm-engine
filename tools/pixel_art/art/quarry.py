"""What is quarried, and the blocks a mineral is kept in: mossy cobblestone, the sandstones, obsidian, bedrock, dripstone and the spikes, magma; iron, gold,
copper, coal, amethyst; slime.

Each is known by how it was made. Sandstone is dunes laid one over the other, so its beds lie aslant between level ones; obsidian is glass, so it breaks in
shells with an edge of light; bedrock is shards. The three metals are one plate each worked another way: iron is brushed, gold is polished, copper is
hammered: they are told from one another without their colour."""
import numpy as np
from PIL import Image

import relief as R
import soil
from art.machines import FIELD
from picture import Picture
from workshop import SIDE, TONES, Work, X, Y, cobbles, uneven, within

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"


def _bend(much, wide, seed):
    return [much * R.rough(seed + k, wide) for k in (1, 2)]


def _small(field):
    return field.reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3))


def _of(tones, at):
    rgb = np.array([[int(tone[k:k + 2], 16) for k in (1, 3, 5)] for tone in tones], np.uint8)[np.clip(np.round(at), 0, len(tones) - 1).astype(int)]
    return Image.fromarray(np.dstack([rgb, np.full((SIDE, SIDE), 255, np.uint8)]))


MOSS = ("#3b4a24", "#48592b", "#586b34", "#687c3f", "#798e4d", "#8ca05f")


def _mossy(seed=420):
    """Our cobblestone, where moss has grown from the joints over the stones: on top of them more than under."""
    stone = cobbles(3, FIELD, tone=3.75, much=1.85, goes_on=True)
    under = np.clip(np.where(stone < 2, 2 - (2 - stone) * 0.55, stone), 0.6, 7)
    patch = uneven(seed, 2.3, 1.7) + 0.5 * uneven(seed + 1, 0.9, 0.8) - 0.2 * (stone - 3.5)
    moss = patch > np.percentile(patch, 50)
    tuft = R.lit(R.soft(2.2 * np.kron(moss, np.ones((R.FINE, R.FINE))), 0.5) + 0.55 * R.rough(209, 0.9, 0.7), 0, 0.8, 0.6, 0.6)
    tuft = 2.5 + 1.25 * (tuft - tuft[moss].mean()) / tuft[moss].std() + 0.25 * (stone - 3.5)
    shade = np.roll(np.roll(moss, 1, 0), 1, 1) & ~moss
    # The tones of the stone, then those of the moss: one row, so that a pixel alone joins what is round it.
    both = np.where(moss, 8 + np.clip(tuft, 0, 5), np.where(shade, np.clip(stone - 1.4, 0, 7), under)).round().astype(int)
    at = soil.gathered(both.tolist(), 1)
    return soil.of_tones([[at[x, y] for x in range(SIDE)] for y in range(SIDE)], TONES["stone"] + MOSS)


SAND = {"": ("#b99f6d", "#c9b080", "#d6c292", "#e0cfa3", "#e9dbb3", "#f2e8c9"), "red_": ("#8a4315", "#a2521b", "#b66123", "#c5702d", "#d2813c", "#e29b58")}


def _beds(seed):
    """Flat slabs laid one on the other, each worn round at its edge, with the beds of the sand faint in it. Long strokes alone are planks."""
    hump, which, joint = R.lumps(R.seeds(seed, 3, 6, 0.4), turn=-4, flat=2.5, corners=2.4, bend=_bend(0.8, 2.6, seed))
    own = np.random.default_rng(seed).uniform(-0.2, 0.2, 18)[which]
    sand = 0.35 * R.lenses(seed + 5, 170, (1.8, 3.8), (0.5, 0.9), -7, (0, 0.6 * R.rough(seed + 3, 3))) + 0.22 * R.rough(seed + 9, 0.8, 0.6)
    return R.lit(R.soft(2.0 * np.minimum(joint, 1.1) + 1.1 * hump, 0.4) + sand, own, 0.6, 0.8, 0.9)


def _sandstone(kind):
    """Four tiles: the bottom end, the middle, the top end, alone. The top end is worn to a smooth ledge."""
    tones, seed = SAND[kind], 443 if not kind else 415
    middle = np.array(R.toned(_beds(seed), tones, (8, 19, 31, 27, 12, 3)).image().convert("RGBA"))
    top = middle.copy()
    ledge = 3.4 + 0.55 * uneven(seed + 20, 4, 0.8) + 1.1 * (Y == 0) - 1.0 * (Y == 4)
    top[:5] = np.array(_of(tones, ledge))[:5]
    top[5] = np.array(_of(tones, 0.3 + 0.4 * uneven(seed + 21, 3, 1)))[5]
    return _strip([Image.fromarray(tile) for tile in (middle, middle, top, top)])


def _strip(tiles):
    out = Image.new("RGBA", (SIDE, SIDE * len(tiles)))
    for k, tile in enumerate(tiles):
        out.paste(tile, (0, SIDE * k))
    return out


def _sandstone_top(kind):
    """One bed seen from above: grains pressed together, the ripples of the wind hardly seen."""
    seed = 231 if not kind else 251
    ripples = R.lenses(seed, 70, (4, 9), (1.0, 1.9), -22, (0, R.rough(seed + 3, 4))) + 0.45 * R.rough(seed + 1, 0.9, 0.7)
    return R.toned(R.lit(ripples, 0, 0.5, 0.8, 1), SAND[kind][1:], (6, 24, 42, 23, 5)).image()


def _sandstone_bottom(kind):
    """Where the bed below came away: rough, and pitted."""
    seed = 261 if not kind else 271
    hump, which, joint = R.lumps(R.seeds(seed, 4, 5, 0.42), turn=-20, flat=1.5, bend=_bend(1.1, 2, seed))
    return R.toned(R.lit(R.soft(1.0 * np.minimum(joint, 1.5) + 1.8 * hump, 0.5) + 0.25 * R.rough(seed + 9, 0.8), 0, 0.6, 0.9, 1), SAND[kind], (7, 21, 33, 25, 11, 3)).image()


OBSIDIAN = ("#07050b", "#0e0a16", "#171022", "#221832", "#322449", "#4c386c", "#7a65a0")


def _shells(seed):
    """Glass breaks in shells: each a hollow with ripples round where it was struck, and a sharp edge that takes the light."""
    hump, which, joint = R.lumps(R.seeds(seed, 3, 4, 0.45), turn=-35, flat=1.5, corners=1.6, bend=_bend(1.0, 3, seed))
    return R.lit(R.soft(2.6 * hump, 0.35) + 0.16 * np.sin(hump * 16), np.random.default_rng(seed).uniform(-0.25, 0.25, 12)[which], 0.9, 0.5, 1)


def _obsidian():
    return R.toned(_shells(283), OBSIDIAN, (22, 27, 22, 14, 9, 4.5, 1.5)).image()


TEARS = (((-2, 9), (4, 6), (9, 8), (15, 4), (20, 6)), ((9, 8), (8, 14), (12, 19), (10, 25)), ((15, 4), (17, -1), (22, -4)), ((12, 19), (19, 17), (24, 20), (30, 18), (35, 21)),
         ((24, 20), (23, 26), (27, 31), (25, 36)), ((24, 10), (29, 7), (30, 9)), ((2, 20), (5, 24), (3, 28)))


def _crying():
    """The same glass, cracked, and what is under it shows."""
    out = np.array(_of(OBSIDIAN, 0 * X))
    plain = np.array(R.toned(_shells(283) - 0.25 * _small(R.soft(R.cracks(TEARS, 0.9), 0.8)), OBSIDIAN[:6], (26, 29, 22, 13, 8, 2)).image().convert("RGBA"))
    heat = _small(R.cracks(TEARS, 0.85, _bend(0.5, 1.6, 291))) * np.clip(0.72 + 0.3 * uneven(292, 2.6, 2.6), 0.2, 1.1)
    out[:] = plain
    for least, colour in ((0.12, "#260d4a"), (0.26, "#4a158a"), (0.48, "#7a28d2"), (0.74, "#b06bfa")):
        out[heat > least] = tuple(int(colour[k:k + 2], 16) for k in (1, 3, 5)) + (255,)
    return Image.fromarray(out)


def _bedrock(seed=440):
    """Shards driven into one another."""
    hump, which, joint = R.lumps(R.seeds(seed, 5, 7, 0.48), turn=-12, flat=2.0, corners=1.1, bend=_bend(0.7, 1.4, seed))
    own = np.random.default_rng(seed).permutation(np.linspace(-0.75, 0.75, 35))[which]
    return R.toned(R.lit(R.soft(2.4 * hump + 0.5 * np.minimum(joint, 1), 0.35), own, 0.85, 0.7, 1), ("#202023", "#2f2f33", "#414145", "#56565a", "#6e6e71", "#8a8a8b", "#a8a8a7"),
                   (11, 18, 22, 20, 15, 10, 4)).image()


DRIP = ("#5c4540", "#6e5349", "#806354", "#917360", "#a1866d", "#b09a7c")
# The boxes of a spike, of each part: from the bottom up, in sixteenths (`tapered` of their blocks): (low, high, first column, last column).
SPIKE = {"base": ((0, 8, 1, 15), (8, 16, 2, 14)), "middle": ((0, 16, 3, 13),), "tip": ((0, 4, 4, 12), (4, 8, 5, 11), (8, 12, 6, 10), (12, 16, 7, 9))}


def _dripstone(seed=407):
    """Stone that water laid, a skin at a time: folds that run down, rings across them."""
    folds = R.lenses(seed, 70, (2.2, 3.8), (3, 7), 0, (1.6 * R.rough(seed + 1, 3), 0))
    rings = R.lenses(seed + 2, 320, (1.6, 3.8), (0.5, 0.85), 3, (0, 1.3 * R.rough(seed + 3, 2.6)))
    return R.toned(R.lit(0.8 * folds + 0.8 * rings, 0.3 * folds, 0.7, 0.8, 1), DRIP, (8, 21, 30, 24, 13, 4)).image()


def _spike(part, tones, seed):
    """Round: lit on its left, dark on its right, its rings across; a drop of shade where a box stands out over the next."""
    light = np.zeros((SIDE, SIDE))
    for low, high, first, last in SPIKE[part]:
        rows = (Y >= SIDE - 2 * high) & (Y < SIDE - 2 * low)
        at = (X + 0.5 - 2 * first) / (2 * last - 2 * first)
        light[rows] = (4.4 - 3.9 * np.clip(at, 0, 1) ** 0.9 - 0.9 * (at < 0.1))[rows]
        light[rows & (Y == SIDE - 2 * high)] += 0.9
        light[rows & (Y == SIDE - 2 * low - 1)] -= 0.8
    return _of(tones, np.clip(light + 0.75 * uneven(seed, 3.5, 0.7) + 0.35 * uneven(seed + 1, 1.5, 2), 0, len(tones) - 1))


STONE_SPIKE = ("#57575a", "#656568", "#737376", "#808182", "#8f8f90", "#9f9f9e")


def _plate(matter, tone):
    """A plate with its edge: two pixels, lit above and on the left."""
    work = Work(matter, tone, 1.0)
    for place, edge in (((0, 0, 31, 0), 6.2), ((0, 0, 0, 31), 5.6), ((0, 31, 31, 31), 0.8), ((31, 0, 31, 31), 1.4)):
        work.plate(*place, matter, edge, 1, 0)
    return work


def _iron():
    """Brushed: long level strokes, a sheen across, and a rivet at each corner."""
    work = _plate("pale iron", 4)
    face = within(1, 1, 30, 30)
    work.add(face, 0.75 * uneven(323, 7, 0.55)).add(face, 0.5 * uneven(324, 3, 0.5)).add(face, 1.0 * np.cos((X * 0.5 + Y) * 2 * np.pi / 40 - 0.6))
    for x in (3, 27):
        for y in (3, 27):
            work.lay(within(x - 1, y - 1, x + 2, y + 2), "pale iron", 2.2).rivet(x, y)
    return work.image()


def _gold():
    """Polished: wide clean bands of light aslant, and a fillet round the face."""
    work = _plate("gold", 3.9)
    way = (X + Y) * 2 * np.pi / SIDE
    bands = 4.2 + 0.95 * np.cos(way - 1.1) + 0.55 * np.cos(2 * way + 0.4) + 0.3 * uneven(329, 2.4, 2.4)
    work.lay(within(1, 1, 30, 30), "gold", bands)
    fillet = within(3, 3, 28, 28) & ~within(4, 4, 27, 27)
    lit = fillet & ((X == 28) | (Y == 28))
    work.add(fillet & ~lit, -1.7).add(lit, 1.5)
    return work.image()


def _copper():
    """Hammered: each blow a round shallow dish, lit on its lower right, where it turns to the light."""
    light = np.zeros((R.N, R.N))
    for k, (x, y) in enumerate(R.seeds(337, 4, 5, 0.3)):
        dx, dy = R.near(x, y)
        far = np.hypot(dx, dy) / (3.5 + 0.5 * (k % 3))
        light += np.where(far < 1, (0.55 * dx + 0.85 * dy) / 3.5 * (1 - far ** 6), 0) * 1.5
    sheen = 0.55 * np.cos((X + Y) * 2 * np.pi / SIDE - 0.8) + 0.25 * uneven(338, 2.5, 2.5)
    return _plate("bright copper", 4).lay(within(1, 1, 30, 30), "bright copper", 3.7 + _small(light) + sheen).image()


def _coal():
    """Lumps that broke in facets, black with a blue shine."""
    hump, which, joint = R.lumps(R.seeds(343, 4, 4, 0.45), turn=30, flat=1.4, corners=1.2, bend=_bend(0.6, 2, 343))
    own = np.random.default_rng(343).permutation(np.linspace(-0.35, 0.35, 16))[which]
    return R.toned(R.lit(R.soft(3.0 * hump, 0.35) + 0.1 * R.rough(345, 1.2), own, 0.9, 0.4, 1), ("#08090c", "#111217", "#1a1b22", "#25272f", "#323540", "#444856", "#666c7e"), (20, 27, 25, 15, 8, 4, 1)).image()


AMETHYST = ("#3f2674", "#543698", "#6b49b6", "#825ecc", "#9a78de", "#b595ee", "#d8c0fb", "#fbeeff")
# (x, y, half width, how far up and how far down it goes, turn in degrees), those behind first.
POINTS = ((4, 7, 4.2, 9, 7, -14), (20, 5, 4.4, 9, 7, 12), (29, 12, 4.0, 8, 7, -6), (12, 12, 4.4, 9, 7, 8), (22, 20, 4.6, 10, 7, -12), (4, 22, 4.4, 9, 7, 14), (13, 26, 4.6, 10, 7, -5),
          (30, 27, 4.2, 9, 7, 9), (17, 15, 2.6, 6, 4, 20), (8, 17, 2.5, 6, 4, -20), (26, 30, 2.6, 6, 4, -16), (26, 8, 2.5, 6, 4, 4))


def _amethyst():
    """Points that grew side by side, the nearer ones over the others: two sides, the left in the light, a ridge between, and a slanting cut at the tip."""
    at = np.full((R.N, R.N), 0.4)
    for x, y, wide, up, down, lean in POINTS:
        dx, dy = R.near(x, y)
        c, s = np.cos(np.radians(lean)), np.sin(np.radians(lean))
        u, v = dx * c + dy * s, dy * c - dx * s
        # Straight sides, and a point over them.
        edge = np.minimum(wide - abs(u), (v + up) * 0.75 - abs(u) * 0.75 + 0.2)
        inside = (edge > 0) & (v < down)
        tip = v + up < 3.2 + abs(u + 0.6) * 0.9
        tone = np.where(u < 0, 4.2, 2.3) + np.where(tip, 1.0, 0) - 0.16 * np.maximum(v, 0)
        tone = np.where((abs(u) < 0.45) & ~tip, 5.3, tone) + np.where(tip & (abs(u + 0.5) < 0.7), 1.4, 0)
        tone = np.where(edge < 0.55, np.where(u < 0, tone - 0.5, 0.7), tone)
        at = np.where(inside, tone, np.where((edge > -0.9) & (v < down), np.minimum(at, at - 0.9), at))
    return _of(AMETHYST, _small(at))


def _slime():
    """Jelly: clearer at its rim, where the light goes round, and a few bubbles."""
    edge = np.minimum(np.minimum(X, Y), np.minimum(SIDE - 1 - X, SIDE - 1 - Y))
    at = 2.0 + 0.6 * uneven(363, 4, 3) + np.select([edge == 0, edge == 1], (1.6, 0.7), 0) - 0.9 * np.clip((X + Y - 34) / 26, -0.6, 1) + 0.35 * uneven(365, 1.6, 1.2)
    for x, y, r in ((9, 9, 2.6), (22, 12, 1.8), (22, 23, 2.4), (11, 21, 1.5)):
        far = np.hypot(X - x, Y - y)
        ring = abs(far - r) < 0.6
        at[ring] = np.where((X - x) + (Y - y) < 0, 5, 0.9)[ring]
        at[y - 1, x - 1] = 5
    image = np.array(_of(("#4f9a4b", "#5fad58", "#6fbd66", "#80cb76", "#97db8c", "#c6f3bb"), at))
    image[..., 3] = 180
    return Image.fromarray(image)


CRUST, MELT = ("#1f0e0c", "#2c1412", "#3a1b18", "#4a2521", "#5d322b"), ("#8e2408", "#c2400c", "#e9661a", "#fd8f2e", "#ffb957", "#ffe39a")
RAFTS = ((5, 5, 5.6, 4.6, 15), (17, 4, 5.4, 4.0, -20), (27.5, 8, 4.6, 5.2, 10), (10.5, 14.5, 5.8, 4.3, -15), (21.5, 16.5, 4.8, 4.6, 25), (2, 21, 4.2, 4.6, -10), (13, 25, 5.4, 4.6, 20),
         (24.5, 27, 5.8, 4.8, -20), (4, 31, 4.6, 3.4, 10))


def _magma():
    """Rafts of crust over the melt, which breathes: three pictures, each fading into the next."""
    height = cobbles(373, RAFTS, goes_on=True, tone=0, much=1)
    gap = height < -0.7
    far = np.sqrt(((np.stack([Y, X], -1)[:, :, None] - np.argwhere(~gap)[None, None]) ** 2).sum(-1)).min(-1)
    frames = []
    crust = np.array(_of(CRUST, 1.7 + 1.0 * height + 0.5 * uneven(374, 0.8, 0.7)))
    for k in range(3):
        swell = 0.45 * np.roll(uneven(375, 2.2, 2.2), (k * 5, k * 7), (0, 1))
        out = crust.copy()
        out[gap] = np.array(_of(MELT, 1.9 + 0.45 * np.minimum(far, 3) + swell))[gap]
        # The edge of a raft glows where the melt touches it.
        rim = ~gap & (np.roll(gap, 1, 0) | np.roll(gap, -1, 0) | np.roll(gap, 1, 1) | np.roll(gap, -1, 1))
        out[rim] = (110, 38, 20, 255)
        frames.append(Image.fromarray(out))
    return _strip(frames)


DRAWN = {
    "mossy_cobblestone": _mossy, "obsidian": _obsidian, "crying_obsidian": _crying, "bedrock": _bedrock, "dripstone_block": _dripstone, "magma_block": _magma,
    **{f"{kind}sandstone{part}": (lambda draw=draw, kind=kind: draw(kind)) for kind in SAND for part, draw in (("", _sandstone), ("_top", _sandstone_top), ("_bottom", _sandstone_bottom))},
    **{f"dripstone_spike_{part}": (lambda part=part: _spike(part, DRIP, 381)) for part in SPIKE}, **{f"stone_spike_{part}": (lambda part=part: _spike(part, STONE_SPIKE, 391)) for part in SPIKE},
    "iron_block": _iron, "gold_block": _gold, "copper_block": _copper, "coal_block": _coal, "amethyst_block": _amethyst, "slime_block": _slime,
}
TILES = """// How `{name}.png` is drawn (ADR 0022 stage C). Format: `TextureMeta` in
// crates/game_content/src/texture_meta.rs.
// 4 tiles: the bottom end, the middle, the top end, alone.
(tiles: vertical)
"""
BREATH = """// Animation of magma_block.png (`TextureMeta` in crates/game_content/src/texture_meta.rs): 3
// frames, each fading into the next, every block in its own time.
(
    animation: (
        frame_ms: 400,
        interpolate: true,
        start: scattered,
    ),
)
"""
# What has a frame, or is never laid side by side with itself: the others are a matter that goes on.
FACES = {"iron_block", "gold_block", "copper_block", "slime_block", *(f"{kind}_spike_{part}" for kind in ("dripstone", "stone") for part in SPIKE)}
NEAR = {"mossy_cobblestone": ("cobblestone", "stone"), "crying_obsidian": ("obsidian", "stone"), "coal_block": ("iron_block", "stone"), "amethyst_block": ("stone", "calcite"),
        "magma_block": ("stone", "obsidian")}


def _beside(name):
    if "sandstone" in name:
        return ("sand", "red_sandstone_top" if name == "sandstone" else "sandstone")
    if "spike" in name:
        return ("dripstone_block" if name.startswith("drip") else "stone", "cobblestone")
    return NEAR.get(name, ("stone", "cobblestone"))


PICTURES = {name: Picture(f"{BLOCKS}{name}.png", draw, kind="face" if name in FACES else "block", beside=tuple(f"{BLOCKS}{other}.png" for other in _beside(name)),
                          meta=TILES.format(name=name) if name.endswith("sandstone") else BREATH if name == "magma_block" else None) for name, draw in DRAWN.items()}
