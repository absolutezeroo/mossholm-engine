"""Wood: soft steps of tone that run along the grain, no glint. Boards, bark and the end of a log; handles for tools."""
import math
import random

import numpy as np

import relief as R
from drawing.face import Face, cut, merged, over, picture, small, strokes
from items import rod
from tiling import Tile

# The handle of every wooden tool of the pack: lit edge, plain, light, shade, dark edge.
HANDLE = ("#493615", "#684e1e", "#896727", "#493615", "#281e0b")


def shaft(image, foot, length, row=HANDLE):
    """A round stick, its light broken every few steps so that it reads as wood and not as a stripe."""
    return rod(image, foot, length, row, broken=(6, 4, row[1]))


def _smooth(rng, knots, side=32):
    """A line that goes up and down over `side` pixels and comes back where it began, from -1 to 1."""
    held = [rng.uniform(-1, 1) for _ in range(knots)]

    def at(x):
        x = x % side * knots / side
        k, t = int(x), x % 1
        t = t * t * (3 - 2 * t)
        return held[k % knots] * (1 - t) + held[(k + 1) % knots] * t
    return at


def planks(tones, boards, seed, wave=0.6, bends=3, calm=0.35, flecks=0):
    """Boards laid level. `boards`: from the top, (height, where it ends, its tone more or less, its grain, its knots): the grain is a
    text of one tone a line of the wood, as `4434543`, which runs the length of the board, bends, and goes round the knots, each (x, y,
    half width); an end is where a board stops, and the grain with it. `wave`: how far the grain bends. `calm`: how much of it fades
    into the plain tone, in long parts. `flecks`: short dark marks of some woods. `tones`: eight, the joint the darkest, 4 the plain one."""
    tile, rng = Tile(tones, fill=4), random.Random(seed)
    top = 0
    for high, ends, lift, grain, knots in boards:
        cuts = sorted(ends) or [0]
        for part, start in enumerate(cuts):
            long = (cuts[(part + 1) % len(cuts)] - start) % 32 or 32
            bend, lay = _smooth(rng, bends), rng.randrange(len(grain))
            # A board with no end goes on past the edge of the face: its lines fade in and out there, they do not stop.
            fade = [[_smooth(rng, 5), rng.uniform(-calm, calm)] for _ in range(len(grain))]
            for i in range(long):
                x = (start + i) % 32
                for y in range(high - 1):
                    # Each line steps a little after the one over it: all at one place, the grain would be a chequer.
                    line = y + wave * bend(x - 3.7 * y) + 0.5
                    eye = None
                    for kx, ky, wide in knots:
                        dx, dy = (x + 0.5 - kx + 16) % 32 - 16, y + 0.5 - ky
                        near = (dx / (2.2 * wide)) ** 2 + (dy / wide) ** 2
                        line -= math.copysign(wide * math.exp(-near * 0.7), dy)
                        if (dx / (1.25 * wide)) ** 2 + (dy / wide) ** 2 <= 1:
                            eye = 2 if wide < 1.2 or (dx / (1.25 * wide)) ** 2 + (dy / wide) ** 2 > 0.3 else 3
                    k = int(line + lay) % len(grain)
                    tone = int(grain[k])
                    if fade[k][0](x) + fade[k][1] * 2 > 1 - 2 * calm:
                        tone = 4
                    tile.put(x, top + y, eye if eye is not None else max(2, tone + lift))
            if ends:
                # Where a board stops: thinner than a joint, or the wall is of bricks.
                for y in range(high - 1):
                    tile.put(start, top + y, 1 if y in (0, high - 2) else 2)
        # Between two boards: a joint that is not as dark all along, the edge of the next one lit under it.
        dark = _smooth(rng, 7)
        for x in range(32):
            tile.put(x, top + high - 1, 0 if dark(x) < 0.1 else 1)
        top += high
    top = 0
    for high, *_ in boards:
        # The lit edge of a board, in long parts.
        lit = _smooth(rng, 5)
        for x in range(32):
            if lit(x) > -0.15 and tile.get(x, top) > 2:
                tile.put(x, top, tile.get(x, top) + 1)
        top += high
    for _ in range(flecks):
        x, y = rng.randrange(32), rng.randrange(32)
        for i in range(rng.randint(2, 3)):
            if tile.get(x + i, y) in (4, 5):
                tile.put(x + i, y, tile.get(x + i, y) - 1)
    return tile


def furrows(tones, lines, seed, ridge="3443", sway=1.6, breaks=(), bridges=()):
    """Bark split along the trunk. `lines`: the furrows, (x, width, how much of it is closed); each goes down, sways and comes back
    where it began. Between two, a ridge, lit on its left: `ridge` is its tones across, stretched over its width. `breaks`: (x, y,
    long), level cracks that part a ridge into plates. `bridges`: (x, y, long, across), slanting ones from a furrow to the next.
    `tones`: seven, the bottom of a furrow the darkest."""
    tile, rng = Tile(tones, fill=3), random.Random(seed)
    ways = []
    for x, wide, closed in lines:
        slow, quick = _smooth(rng, 3), _smooth(rng, 9)
        shut = _smooth(rng, 5)
        ways.append((x, wide, closed, lambda y, s=slow, q=quick: sway * s(y) + 0.6 * q(y), shut))
    for y in range(32):
        at = sorted(((x + way(y)) % 32, wide if shut(y) > 2 * closed - 1 else 0) for x, wide, closed, way, shut in ways)
        for k, (left, wide) in enumerate(at):
            right = at[(k + 1) % len(at)][0]
            room = (right - left) % 32 or 32
            for i in range(round(room) + 1):
                x = round(left) + i
                part = min(max((i - wide) / max(room - wide, 1), 0), 0.999)
                tone = int(ridge[int(part * len(ridge))])
                if wide and i < wide:
                    tone = 0 if i == 0 or wide > 1.5 and i < wide - 0.5 else 1
                elif not wide and i == 0:
                    tone = 2
                tile.put(x, y, tone)
    # Roughness: strokes that stand, two to five pixels, a tone off.
    for _ in range(46):
        x, y, way = rng.randrange(32), rng.randrange(32), rng.choice((-1, -1, 1))
        for i in range(rng.randint(2, 5)):
            if tile.get(x, y + i) > 1:
                tile.put(x, y + i, max(2, tile.get(x, y + i) + way))
    for x, y, long in breaks:
        for i in range(long):
            down = y + (i * 2 // long)
            tile.put(x + i, down, 1 if i not in (0, long - 1) else 2)
            tile.put(x + i, down + 1, tile.get(x + i, down + 1) + 1)
    for x, y, long, across in bridges:
        for i in range(long):
            tile.put(x + i * across // long, y + i, 0 if 0 < i < long - 1 else 1)
    return tile


def bands(tones, seed, marks, curls=(), strokes=70, long=(5, 12)):
    """Smooth bark that goes round the trunk: level strokes a tone apart. `marks`: the pores, (x, y, long, high), dark with a paler lip
    under them. `curls`: where the bark peels, (x, y, long): a lit edge over a dark line."""
    tile, rng = Tile(tones, fill=4), random.Random(seed)
    for _ in range(strokes):
        x, y, size, tone = rng.randrange(32), rng.randrange(32), rng.randint(*long), rng.choices((3, 4, 5), (4, 3, 3))[0]
        for i in range(size):
            tile.put(x + i, y + (i * 2 // size if size > 8 else 0), tone)
    for x, y, size in curls:
        for i in range(size):
            tile.put(x + i, y, 6)
            tile.put(x + i, y + 1, 2)
    for x, y, size, high in marks:
        for j in range(high):
            inset = abs(2 * j - high + 1) // 2
            for i in range(inset, size - inset):
                tile.put(x + i, y + j, 0 if high > 1 and 0 < i - inset < size - 2 * inset - 1 or high == 1 and size > 3 else 1)
        for i in range(1, size - 1):
            tile.put(x + i, y + high, tile.get(x + i, y + high) + 1)
    return tile


def rings(tones, bark, widths, centre=(16, 16), cracks=(), seed=1, border=2, round_=3.2):
    """The end of a log: rings round a heart that is not in the middle, thick and thin as the years were, with the bark round them.
    `widths`: of each ring from the heart, a light part then a dark line. `cracks`: (angle in degrees, from, to), in pixels from the
    heart. `bark`: three tones, from the dark one."""
    tile, rng = Tile((*bark, *tones)), random.Random(seed)
    shift, rough = len(bark), _smooth(rng, 9)
    edge = [_smooth(rng, 12) for _ in range(4)]
    steps, total = [], 0
    for wide in widths:
        total += wide
        steps.append(total)
    for y in range(32):
        for x in range(32):
            inner = min(x, y, 31 - x, 31 - y)
            side = (x, y, 31 - x, 31 - y).index(inner)
            along = y if side in (0, 2) else x
            if inner < border or inner == border and edge[side](along) > 0.45:
                tile.put(x, y, 0 if inner == border - 1 and edge[side](along) < 0.2 else 1 if edge[side](along + 3) < 0.15 else 2)
                continue
            # How far between the heart and the bark: 0 to 1, round near the heart, square near the bark.
            dx, dy = x + 0.5 - centre[0], y + 0.5 - centre[1]
            wide, high = (32 - border - centre[0] if dx > 0 else centre[0] - border), (32 - border - centre[1] if dy > 0 else centre[1] - border)
            u, v = abs(dx) / wide, abs(dy) / high
            far = (u ** round_ + v ** round_) ** (1 / round_)
            turn = math.degrees(math.atan2(dy, dx)) % 360
            far = far * total + 0.35 * rough(turn * 32 / 360)
            k = next((k for k, step in enumerate(steps) if far < step), len(steps) - 1)
            start = steps[k - 1] if k else 0
            tone = 1 if steps[k] - far < 1.0 and far > 1.2 else 3 if far - start < (steps[k] - start) * 0.5 else 2
            tile.put(x, y, shift + tone)
    for angle, near, far in cracks:
        for i in range(near * 2, far * 2):
            x, y = int(centre[0] + math.cos(math.radians(angle)) * i / 2), int(centre[1] + math.sin(math.radians(angle)) * i / 2)
            tile.put(x, y, shift)
    return tile


def plated(tones, seed=1, many=4, parted=1, sway=1.5, shares=(15, 17, 28, 27, 13)):
    """Ridges that run up the trunk, deep furrows between, each ridge broken aslant into plates that overhang."""
    face = Face(seed).ridges(many, sway, parted=parted).rough(0.16, 0.7)
    at = face.toned(shares, steep=0.8, hollow=0.9)
    return picture(strokes(strokes(at, seed, 9, (3, 7), 90, 1, slack=6), seed + 1, 6, (2, 5), 90, -1, slack=6), tones)


def sawn(heart, bark, seed=1, off=(1.2, -0.8), every=2.6, rim=3.0):
    """The end of a log: its heart is off the middle, its rings wider on one side, two or three checks run out from it, and its bark is that of its side. `heart`: five tones,
    the first for the dark line under the bark; `bark`: those of `plated`."""
    dx, dy = R._X - 16 - off[0], R._Y - 16 - off[1]
    wave = R.rough(seed, 5.0)
    square = (np.abs(R._X - 16) ** 5 + np.abs(R._Y - 16) ** 5) ** 0.2
    round_ = np.hypot(dx, dy) * (1 + 0.05 * np.cos(np.arctan2(dy, dx) - 0.6))
    # Round at the heart, and squarer as they come near the sides of the block.
    far = round_ + (square - round_) * np.clip(square / 16, 0, 1) ** 2 + 0.55 * wave
    at = np.digitize(small(np.sin(2 * np.pi * far / every)), (-0.35, 0.45)) + 1
    at = np.where(small(far) < 1.5, 1, at)
    at[small(far) > 11.2] -= (small(R.rough(seed + 3, 2.0)) > 0.3)[small(far) > 11.2].astype(int)
    checks = Face(seed)
    dice = checks._dice("checks")
    paths = []
    for k in range(3):
        way = 2.1 * k + dice.uniform(0, 1.2)
        long = dice.uniform(6, 10.5)
        paths.append([(16 + off[0] + long * t * np.cos(way + 0.12 * t), 16 + off[1] + long * t * np.sin(way + 0.12 * t)) for t in (0.1, 0.4, 0.7, 1.0)])
    at = np.where(small(R.cracks(paths, 0.55)) > 0.42, 0, at)
    image = picture(merged(np.clip(at, 0, 3), 2), heart[1:5])
    edge = small(np.minimum(np.minimum(R._X, 32 - R._X), np.minimum(R._Y, 32 - R._Y)) + 0.7 * R.rough(seed + 5, 1.6))
    bark_ = edge < rim
    light = R.rough(seed + 7, 1.2)
    over(image, cut(small(light) + 0.4 * edge, bark_, (30, 40, 30)), bark[:3], bark_)
    inner = (edge >= rim) & (edge < rim + 1)
    return over(image, np.zeros((32, 32), int), heart[:1], inner)
