"""The sea: five corals, each as a branch, a fan and a block, the weeds, and the two fluids.

Each coral is what its name says. The brain is a dome with winding valleys, the tube a row of organ pipes, the bubble a heap of beads, the fire a bush of thin forks
whose tips glow, the horn a broad antler. Weeds and fluids move in a loop that has no beginning. Water is grey: its block tints it."""
import math
import random

import numpy as np

import relief as R
from growth import Growth, curve, gathered, maze, painted, strip, waves
from picture import Picture
from rules import Excuse

BLOCKS = "content/mossholm_survival/assets/textures/blocks/"
SIDE = R.SIDE

BRAIN = ("#6e1f4c", "#8f2c63", "#b03d7a", "#cb548f", "#e072a5", "#f095bd", "#fbc0d8")
TUBE = ("#131c52", "#1d2d7a", "#2841a3", "#365bc6", "#4b7ae0", "#6f9ff0", "#a5c8fb")
BUBBLE = ("#4a0f5e", "#68187f", "#8a24a0", "#ab35bd", "#c84fd4", "#de7ae6", "#f5b8f7")
FIRE = ("#4d0d14", "#70141c", "#961d24", "#ba2a2b", "#d9443a", "#ee6c4f", "#ffa57a")
HORN = ("#7a5814", "#9f7a1c", "#c29e26", "#ddbf34", "#edd548", "#f8e76e", "#fff6a8")


def _brain():
    """A large dome, and two small ones at its foot, cut by valleys that wind."""
    plant, valleys = Growth(), maze(404, 5.0)
    for x, y, r, tone in ((16.5, 18.5, 11.2, 3.6), (6.8, 25.2, 5.6, 3.9), (25.8, 26, 5.2, 3.9)):
        plant.limb([(x, y), (x, 33)], (r, r * 0.62), tone, 1.9, 0.9)
    at, there = plant.numbers()
    groove = np.clip(1.5 * valleys.reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3)), -1, 1)
    # A wall is lit where it turns up and left, and its valley is dark.
    slope = 2 * groove - np.roll(groove, 1, 0) - np.roll(groove, 1, 1)
    return gathered(painted(at + 1.0 * groove + 0.45 * slope, BRAIN, there))


def _brain_fan():
    """A plate with a wavy edge, its valleys running out from where it is held."""
    plant = Growth()
    for k, turn in enumerate((-80, 80, -48, 48, -16, 16, -64, 64, -32, 32, 0)):
        near = k >= 6
        long = (18.5 if near else 20.5) - (1.5 if abs(turn) > 60 else 0)
        plant.limb(curve(16, 33, turn, long, 14 if k % 4 < 2 else -14), (0.7, 1.0, 1.4, 1.7, 2.0, 2.2, 1.9), 4.0 if near else 2.0, 2.0, 1.2, (-1.3, 0.9))
    return gathered(plant.image(BRAIN))


def _brain_block():
    """One valley without end."""
    light = R.lit(R.soft(1.5 * maze(405, 5.6), 0.5), 0, 0.75, 0.9, 0.9)
    return R.toned(light, BRAIN[:6], (8, 19, 24, 24, 17, 8)).image()


def _tube():
    """Pipes of every height, the far ones darker, each with its mouth."""
    plant = Growth()
    pipes = ((7, 11, 2.3, -3, 1.6), (17.5, 5, 2.5, 2, 1.9), (25.5, 10, 2.3, 4, 1.6), (12, 8.5, 2.7, -2, 2.9), (22, 13, 2.7, 3, 2.9), (4.5, 19, 2.5, -5, 3.3), (17, 15.5, 3.1, 0, 3.9),
             (27.5, 20, 2.5, 5, 3.3), (10.5, 20, 3.0, -2, 4.0), (23, 23, 2.8, 3, 4.1))
    for x, y, r, lean, tone in pipes:
        plant.limb([(x, y), (x - lean * 0.25, (y + 34) / 2), (x - lean * 0.6, 34)], (r, r * 0.92, r * 0.8), tone, 1.9, 0.8, (0.3, -0.9))
        plant.spot(x, y - 0.2, r * 0.98, r * 0.62, tone + 2.0).spot(x, y, r * 0.62, r * 0.34, 0)
    return gathered(plant.image(TUBE))


def _tube_fan():
    """Pipes laid out like the fingers of a hand."""
    plant = Growth()
    for k, turn in enumerate((-72, 72, -50, 50, -29, 29, -10, 10)):
        long = (16, 15, 19, 18, 20, 21, 17, 22)[k]
        line = curve(16, 33, turn, long, 8 if turn < 0 else -8)
        plant.limb(line, (1.3, 1.5, 1.7, 1.9, 2.0, 2.1, 2.1), 3.2 + 0.1 * k, 1.8, 0.9, (-1.2, 0.8))
        plant.spot(*line[-1], 1.25, 1.1, 0.3)
    return gathered(plant.image(TUBE))


def _mouths(points, seed):
    """Pipes seen from above, crowded: a rim, a wall, and the dark inside."""
    at = np.full((R.N, R.N), 1.0) + 0.3 * R.rough(seed, 1.5)
    for x, y, r in points:
        dx, dy = R.near(x, y)
        far = np.hypot(dx, dy) / r
        side = -(0.55 * dx + 0.85 * dy) / r
        tone = np.select([far < 0.42, far < 0.58, far < 0.82, far < 1], [0.2 - 0.9 * side, 2.2 - 1.3 * side, 4.6 + 1.1 * side, 3.0 + 1.9 * side], 0)
        at = np.where(far < 1, tone, np.where((far < 1.2) & (side < 0), np.minimum(at, 0.4), at))
    return at.reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3))


def _tube_block():
    return painted(_mouths(((5, 5, 4.4), (15.5, 3.5, 3.9), (25.5, 6.5, 4.7), (10, 13, 4.1), (19, 13.5, 4.3), (30, 15.5, 3.9), (4, 21, 4.5), (14, 22, 4.2), (24, 22.5, 4.6), (9, 29.5, 3.7),
                            (19, 30, 3.8), (29.5, 29.5, 3.9)), 411), TUBE)


def _bubble():
    """A heap of beads, each with its glint."""
    plant = Growth()
    beads = ((9, 15, 3.4, 2.0), (17, 10.5, 3.6, 2.1), (24, 15, 3.5, 2.0), (4.5, 22, 3.5, 2.6), (28, 22.5, 3.4, 2.6), (13, 17, 3.8, 3.2), (21, 17.5, 3.7, 3.2), (8.5, 25, 4.0, 3.7),
             (24.5, 26, 4.0, 3.7), (16.5, 23.5, 4.4, 4.1), (12, 30, 3.8, 3.9), (20.5, 30.5, 3.8, 3.9), (3.5, 29.5, 3.2, 3.2), (29, 30, 3.0, 3.2))
    for x, y, r, tone in beads:
        plant.limb([(x, y), (x + 0.1, y)], (r, r), tone, 2.0, 0.8).spot(x - r * 0.35, y - r * 0.42, r * 0.3, r * 0.25, tone + 2.3)
    return gathered(plant.image(BUBBLE))


def _bubble_fan():
    """Strings of beads that grow larger on their way out."""
    plant = Growth()
    for k, turn in enumerate((-78, 78, -52, 52, -26, 26, 0)):
        for j, (x, y) in enumerate(curve(16, 32.5, turn, 21 if k % 4 < 2 else 18.5, 0, 5)):
            r = 0.9 + 0.38 * j
            plant.limb([(x, y), (x + 0.1, y)], (r, r), 2.3 + 0.35 * j, 1.9, 1.1)
            if j > 3:
                plant.spot(x - r * 0.35, y - r * 0.4, 0.8, 0.7, 6)
    return gathered(plant.image(BUBBLE))


def _bubble_block():
    """Beads pressed together."""
    hump, which, joint = R.lumps(R.seeds(417, 4, 5, 0.38), sizes=list(np.random.default_rng(417).uniform(0.85, 1.15, 20)))
    light = R.lit(R.soft(3.6 * np.sqrt(np.clip(joint / 3.5, 0, 1)) + 1.6 * hump, 0.45), 0.9 * (hump > 0.8), 0.7, 0.4, 0.8)
    return R.toned(light, BUBBLE, (9, 19, 25, 23, 14, 7, 3)).image()


def _bush(plant, x, y, turn, long, wide, depth, rng, tone, spread, forks=2, shrink=0.74, gain=0.5, bend=18):
    """A stem that forks, and forks again."""
    line = curve(x, y, turn, long, rng.uniform(-bend, bend), 4)
    last = depth == 0
    widths = np.linspace(wide, wide * (0.55 if last else 0.8), 5)
    if not last:
        for k in range(forks):
            way = spread * (k / (forks - 1) * 2 - 1) if forks > 1 else 0
            _bush(plant, *line[-1], turn + way * rng.uniform(0.75, 1.2) - turn * 0.12, long * shrink * rng.uniform(0.85, 1.12), wide * 0.8, depth - 1, rng, tone + gain, spread * 0.95, forks,
                  shrink, gain, bend)
    plant.limb(line, widths, tone, 1.5, 0.7, (0, gain * (2.2 if last else 1)))


def _fire():
    """Thin forks, and each tip pale as a flame."""
    plant, rng = Growth(), random.Random(9)
    for turn, long, x in ((-34, 8, 14), (32, 8.5, 18), (-3, 9.5, 16)):
        _bush(plant, x, 32.5, turn, long, 1.55, 3, rng, 1.3, 27, gain=0.85)
    return gathered(plant.image(FIRE))


def _fire_fan():
    plant, rng = Growth(), random.Random(4)
    for turn in (-72, 72, -44, 44, -16, 16):
        _bush(plant, 16, 32.5, turn, 7.6, 1.35, 2, rng, 1.5, 20, gain=1.0, shrink=0.86)
    return gathered(plant.image(FIRE))


def _fire_block():
    """Tongues every way, one over the other: the block is turned at random, and tongues that all stand make a parquet of it."""
    at, rng = np.full((R.N, R.N), 0.6), random.Random(421)
    places = R.seeds(421, 7, 7, 0.45)
    rng.shuffle(places)
    for x, y in places:
        dx, dy = R.near(x, y)
        way, wide, high, lean = rng.uniform(0, 2 * math.pi), rng.uniform(1.9, 2.7), rng.uniform(6, 8.5), rng.uniform(-0.6, 0.6)
        along, across = dx * math.cos(way) + dy * math.sin(way), dy * math.cos(way) - dx * math.sin(way)
        up = np.clip((along + high / 2) / high, 0, 1)
        side = (across - lean * up * 3) / np.maximum(wide * np.clip(1 - up ** 1.8, 0, 1), 0.05)
        here = (abs(side) < 1) & (abs(along) < high / 2)
        # The side of it that is turned to the upper left is the lit one, whichever way it lies.
        lit = side * (math.sin(way) * 0.55 - math.cos(way) * 0.85)
        at = np.where(here, 1.2 + 3.1 * up + 1.3 * lit - 1.1 * (abs(side) > 0.72), at)
    return painted(at.reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3)), FIRE)


def _horn():
    """Broad and flat, as an antler: few forks, blunt ends."""
    plant = Growth()
    limbs = (((16, 33), (15, 27), (9, 22), (4, 20)), ((9, 22), (5.5, 16), (4.5, 11)), ((11, 23), (10.5, 15), (11.5, 8)), ((16, 33), (17, 26), (22, 20), (27.5, 18.5)), ((22, 20), (26, 14), (27, 9)),
             ((18, 25), (18.5, 15), (20.5, 6)), ((18.3, 16), (15.5, 11), (15.5, 7.5)))
    for k, line in enumerate(limbs):
        plant.limb(line, np.linspace(2.7 if k in (0, 3, 5) else 2.1, 1.7, len(line)), 3.0 + 0.15 * k, 1.6, 0.9, (-0.7, 1.3))
    return gathered(plant.image(HORN))


def _horn_fan():
    plant = Growth()
    for k, (turn, long, r) in enumerate(((-78, 17, 1.9), (78, 17, 1.9), (-44, 21, 2.1), (45, 20, 2.1), (-13, 21, 2.1), (16, 22, 2.1), (-61, 15, 2.0), (61, 15, 2.0), (-29, 16, 2.1), (31, 16, 2.1), (1, 15, 2.1))):
        plant.limb(curve(16, 33, turn, long, 16 if turn < 0 else -16), np.linspace(1.0, r, 7), 3.7 if k >= 6 else 2.1, 1.7, 1.2, (-1.3, 1.2))
    return gathered(plant.image(HORN))


def _horn_block():
    """Blunt ends side by side."""
    hump, which, joint = R.lumps(R.seeds(431, 4, 5, 0.42), turn=-38, flat=1.3, corners=2.3, bend=[0.6 * R.rough(431 + k, 2.2) for k in (1, 2)])
    return R.toned(R.lit(R.soft(2.9 * np.sqrt(np.clip(joint / 3, 0, 1)) + 1.6 * hump, 0.45) + 0.1 * R.rough(435, 0.8), 0, 0.7, 0.5, 0.9), HORN, (7, 17, 26, 26, 15, 7, 2)).image()


KELP = ("#263a14", "#33501b", "#426a22", "#53852b", "#699f36", "#86ba4b", "#abd46d")
GRASS = ("#123d14", "#1a541b", "#256d22", "#33872b", "#479f38", "#64b94d", "#8cd26c")


def _sway(moment, y, much):
    """How far a weed is carried at the height `y`: the same at the top and at the bottom of a block, so that one goes on in the next."""
    return much * math.sin(2 * math.pi * (moment + y / SIDE)) + 0.35 * much * math.sin(2 * math.pi * (2 * moment - y / SIDE) + 1)


def _stalk(plant, moment, top, tone=2.4):
    line = [(16 + _sway(moment, y, 1.3), y) for y in np.arange(36, top - 0.1, -3)]
    plant.limb(line, [1.35] * len(line), tone, 1.5, 0.5)
    return lambda y: 16 + _sway(moment, y, 1.3)


def _blade(plant, stem, moment, y, way, long, tone, wide=2.5):
    """A leaf from the stalk: it rises, then hangs by its tip, and trails a little after the stalk."""
    x0, line = stem(y), []
    for k in range(9):
        u = k / 8
        lag = 1.7 * u * math.sin(2 * math.pi * (moment + y / SIDE - 0.18 * u - 0.1))
        line.append((x0 + way * long * (u - 0.12 * u * u) + 0.4 * lag, y - long * (1.05 * u - 1.0 * u ** 2.2) + lag))
    plant.limb(line, (0.6, 1.3, 2.0, wide, wide, wide * 0.85, wide * 0.65, wide * 0.4, 0.5), tone, 1.7, 0.5, (-0.6, 1.0))


FRAMES = 20


def _kelp_plant():
    frames = []
    for k in range(FRAMES):
        plant, moment = Growth(), k / FRAMES
        for turn in (-SIDE, 0, SIDE):
            stem = lambda y: 16 + _sway(moment, y, 1.3)
            for y, way, long, tone in ((30, 1, 13, 2.9), (23, -1, 13.5, 2.8), (15.5, 1, 11.5, 3.0), (8.5, -1, 12, 2.9)):
                _blade(plant, stem, moment, y + turn, way, long, tone)
        _stalk(plant, moment, -4)
        frames.append(gathered(plant.image(KELP), 1))
    return strip(frames)


def _kelp():
    """The end of it: two leaves, and the young one that stands."""
    frames = []
    for k in range(FRAMES):
        plant, moment = Growth(), k / FRAMES
        stem = _stalk(plant, moment, 20)
        _blade(plant, stem, moment, 30, 1, 12.5, 3.0)
        _blade(plant, stem, moment, 25, -1, 12, 2.9)
        x = stem(21)
        plant.limb([(x, 22), (x + 0.6 + 0.6 * _sway(moment, 15, 1), 15), (x + 1.8 + 1.3 * _sway(moment, 9, 1), 9), (x + 2.2 + 1.8 * _sway(moment, 4, 1), 5)], (1.2, 2.3, 1.7, 0.4), 3.3, 1.6, 0.4, (-0.4, 1))
        frames.append(gathered(plant.image(KELP), 1))
    return strip(frames)


def _weed(blades, high, seed):
    """Long blades held at the bottom: still there, and the freer the higher."""
    frames = []
    for k in range(FRAMES):
        plant, moment, rng = Growth(high), k / FRAMES, random.Random(seed)
        for x, top, lean, wide, tone in blades:
            late, line = rng.uniform(0, 0.25), []
            for i in range(9):
                u = i / 8
                line.append((x + lean * u * u + (high / 32) * 2.1 * u ** 1.3 * math.sin(2 * math.pi * (moment + late - 0.45 * u)), high + 1 - (high + 1 - top) * u))
            plant.limb(line, [wide * (1 - 0.15 * i / 8 if i < 6 else 0.8 - 0.35 * (i - 6)) for i in range(9)], tone, 1.5, 0.6, (-1.6, 1.2))
        frames.append(gathered(plant.image(GRASS), 1))
    return frames


def _seagrass():
    return strip(_weed(((9, 11, -3, 1.3, 2.2), (22, 9, 3, 1.3, 2.2), (4.5, 18, -2, 1.3, 2.8), (15, 6, 1, 1.5, 3.0), (27.5, 16, 2, 1.3, 2.8), (11.5, 15, 3, 1.4, 3.6), (19.5, 14, -3, 1.4, 3.6)), 32, 441))


TALL = ((7, 14, -3, 1.6, 2.0), (24.5, 10, 3, 1.6, 2.0), (16, 4, -1, 1.7, 2.5), (4, 30, -1, 1.4, 2.8), (28, 27, 1, 1.4, 2.8), (11, 8, 2, 1.7, 3.1), (21, 18, -2, 1.7, 3.1), (13.5, 33, 2, 1.5, 3.6),
        (18.5, 38, -1, 1.5, 3.6))


def _tall(part):
    """Two blocks high, drawn whole, then cut."""
    return strip([frame.crop((0, SIDE * part, SIDE, SIDE * part + SIDE)) for frame in _weed(TALL, 2 * SIDE, 443)])


WATER = ("#9a9a9a", "#a4a4a4", "#adadad", "#b6b6b6", "#c2c2c2", "#d6d6d6", "#f2f2f2")


def _even(field, shares):
    """Tones by how much of each there is, the same in every frame."""
    edges = np.percentile(field, np.cumsum(shares)[:-1] * 100 / sum(shares))
    return np.digitize(field, edges)


def _water(frames=32):
    """Ripples seen from above: level and thin, and where two meet, a thread of light."""
    low, high = waves(451, 10, 2, 7, (1, 2), 0.0, 3), waves(452, 10, 3, 9, (1, 2), 0.0, 4)
    fields = np.stack([low(k / frames) + 0.6 * high(k / frames) for k in range(frames)])
    return strip([painted(at, WATER, alpha=180) for at in _even(fields, (16, 26, 25, 17, 10, 4.5, 1.5))])


def _water_flow(frames=32):
    """Strands that run down, and change as they go."""
    ground, fine = waves(461, 10, 7, 1, (1, 1), 0.0, 0, 2), waves(462, 12, 10, 3, (1, 1), 0.0, 1, 4)
    fields = np.stack([ground(k / frames, 2 * k) + 0.6 * fine(k / frames, 2 * k) for k in range(frames)])
    return strip([painted(at, WATER, alpha=180) for at in _even(fields, (16, 27, 25, 17, 9, 4.5, 1.5))])


LAVA = ("#a82706", "#be3708", "#d24a0c", "#e26113", "#ef7d20", "#f89d36", "#ffc25c", "#ffe89a")


def _melt(seed, frames, slide=0):
    """Rock that runs: pools of heat that swell, sink and drift among darker skins. Waves make a lattice of it: what is thick moves in lumps."""
    rng = random.Random(seed)
    bend = [0.5 * R.rough(seed + k, 2.4) for k in (1, 2)]
    lumps = [(x, y, rng.uniform(1.9, 3.3), 1, rng.random(), rng.uniform(0.6, 1.4)) for x, y in R.seeds(seed, 5, 5, 0.4)]
    lumps += [(x, y, rng.uniform(2.4, 3.8), -0.55, rng.random(), rng.uniform(0.6, 1.5)) for x, y in R.seeds(seed + 7, 3, 4, 0.4)]
    grain = 0.10 * R.rough(seed + 3, 0.9)
    fields = []
    for k in range(frames):
        field = grain.copy()
        for x, y, wide, much, late, roam in lumps:
            way = 2 * math.pi * (k / frames + late)
            dx, dy = R.near(x + roam * math.cos(way), y + roam * math.sin(way))
            field += much * (0.75 + 0.35 * math.sin(way * 1.0 + 2)) * np.exp(-((dx + bend[0]) ** 2 + (1.25 * (dy + bend[1])) ** 2) / wide ** 2)
        fields.append(np.roll(field, slide * k * R.FINE, 0).reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3)))
    return strip([painted(at, LAVA) for at in _even(np.stack(fields), (4, 17, 33, 23, 12, 6.5, 3.3, 1.2))])


def _played(name, frames, ms):
    return (f"// How `{name}.png` moves (`TextureMeta` in crates/game_content/src/texture_meta.rs): {frames}\n// frames, the last of which leads to the first.\n"
            f"(\n    animation: (\n        frame_ms: {ms},\n    ),\n)\n")


KINDS = {"brain": (_brain, _brain_fan, _brain_block), "tube": (_tube, _tube_fan, _tube_block), "bubble": (_bubble, _bubble_fan, _bubble_block),
         "fire": (_fire, _fire_fan, _fire_block), "horn": (_horn, _horn_fan, _horn_block)}
# What moves: how it is drawn, its kind, how many frames and how long each is shown.
MOVING = {"kelp": (_kelp, "plant", FRAMES, 100), "kelp_plant": (_kelp_plant, "plant", FRAMES, 100), "seagrass": (_seagrass, "plant", FRAMES, 100),
          "tall_seagrass_top": (lambda: _tall(0), "plant", FRAMES, 100), "tall_seagrass_bottom": (lambda: _tall(1), "plant", FRAMES, 100), "water_still": (_water, "block", 32, 100),
          "water_flow": (_water_flow, "block", 32, 50), "lava_still": (lambda: _melt(500, 20), "block", 20, 100), "lava_flow": (lambda: _melt(535, 16, 2), "block", 16, 150)}


def _picture(name, draw, kind, **more):
    return Picture(f"{BLOCKS}{name}.png", draw, kind=kind, beside=(f"{BLOCKS}sand.png", f"{BLOCKS}stone.png") if kind == "block" else (), **more)


PICTURES = {f"{name}_coral{part}": _picture(f"{name}_coral{part}", draw, "block" if part == "_block" else "plant")
            for name, draws in KINDS.items() for part, draw in zip(("", "_fan", "_block"), draws)} | {
    name: _picture(name, draw, kind, meta=_played(name, frames, ms)) for name, (draw, kind, frames, ms) in MOVING.items()}
