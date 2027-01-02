"""A block's face, which goes round: what runs off one side comes back on the other. It is built as a thing is, the large before the small:

    masses   what it is made of, each a body with a plane of its own, and where they meet
    breaks   cracks that leave those joints, and smaller ones that leave the cracks
    marks    what a hand adds last, few, laid along a way, never where the eye should rest

The first two are a relief that light falls on, worked out finer than it is drawn; then the face is cut in the tones of its matter, and marks are laid on the tones. So
a mark never hides a mass, and a mass is never lost in marks. Light comes from above and a little from the left, softly: the game lights the block too."""
import math
import random

import numpy as np
from PIL import Image

import relief as R

SIDE = R.SIDE
AROUND = [(dx, dy) for dx in (-1, 0, 1) for dy in (-1, 0, 1) if dx or dy]


def round_about(mask, ways=((1, 0), (-1, 0), (0, 1), (0, -1))):
    """`mask` and the pixels beside it, past the edges too."""
    out = mask.copy()
    for dx, dy in ways:
        out |= np.roll(mask, (dy, dx), (0, 1))
    return out


def patches(at, mask=None, corners=False):
    """Its patches of one tone, the smallest first: [the pixels of each, as (y, x)]. They go on past the edges."""
    high, wide = at.shape
    left, out = (np.ones(at.shape, bool) if mask is None else mask.copy()), []
    ways = AROUND if corners else ((1, 0), (-1, 0), (0, 1), (0, -1))
    for y, x in np.argwhere(left):
        if left[y, x]:
            left[y, x], group = False, [(int(y), int(x))]
            for b, a in group:
                for dx, dy in ways:
                    near = (b + dy) % high, (a + dx) % wide
                    if left[near] and at[near] == at[y, x]:
                        left[near] = False
                        group.append(near)
            out.append(group)
    return sorted(out, key=len)


def merged(at, least=3, held=None):
    """`at`, numbers of tones, without a patch smaller than `least`: each goes to the tone it touches most among those near its own. `held`: what is meant to be small."""
    at = at.copy()
    for _ in range(400):
        small = next((group for group in patches(at) if len(group) < least and not (held is not None and any(held[place] for place in group))), None)
        if small is None:
            break
        own, inside = at[small[0]], set(small)
        near = [int(at[(y + dy) % SIDE, (x + dx) % SIDE]) for y, x in small for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)) if ((y + dy) % SIDE, (x + dx) % SIDE) not in inside]
        kin = [tone for tone in near if abs(tone - own) < 2] or near
        for place in small:
            at[place] = max(sorted(set(kin)), key=kin.count)
    return at


class Face:
    def __init__(self, seed=1):
        self.seed, self.height, self.own = seed, np.zeros((R.N, R.N)), np.zeros((R.N, R.N))
        self.joint, self.which, self.points = np.full((R.N, R.N), 9.0), np.zeros((R.N, R.N), int), []
        self.open = np.zeros((R.N, R.N))

    def _dice(self, what):
        return random.Random(f"{self.seed} {what}")

    def masses(self, across=3, down=None, flat=1.3, turn=0.0, corners=1.6, loose=0.42, tilt=0.5, deep=0.9, own=0.25, uneven=1.2, soft=1.6, sizes=(0.75, 1.3)):
        """Bodies side by side. `tilt`: how much each leans its own way, which is what makes planes of them; `deep`: how far down they meet, over `soft` pixels;
        `own`: how much paler one is than another; `uneven`: how crooked their edges; `sizes`: the smallest and the largest beside the others: alike, they are tiles."""
        dice = self._dice("masses")
        self.points = R.seeds(self.seed, across, down, loose)
        bend = [uneven * R.rough(self.seed * 7 + k, 3.0) + 0.4 * uneven * R.rough(self.seed * 11 + k, 1.0) for k in (1, 2)]
        sizes = [dice.uniform(*sizes) for _ in self.points]
        _, self.which, self.joint = R.lumps(self.points, turn=turn, flat=flat, corners=corners, bend=bend, sizes=sizes)
        for k, (x, y) in enumerate(self.points):
            dx, dy = R.near(x, y)
            way = dice.uniform(0, 2 * math.pi)
            here = self.which == k
            self.height[here] += (tilt * 0.22 * (math.cos(way) * dx + math.sin(way) * dy))[here]
            self.own[here] += own * dice.uniform(-1, 1)
        self.height += deep * (np.clip(self.joint / soft, 0, 1) ** 0.6 - 1)
        return self

    def courses(self, rows=4, each=2, joint=1.1, bevel=1.4, deep=1.1, own=0.3, tilt=0.35, uneven=0.35, chipped=0.35):
        """Dressed stones in level courses, each row off the last by half a stone: `each` of them in a row. `joint`: how wide the mortar; `bevel`: over how many pixels
        their edge falls; `chipped`: how often a corner is gone."""
        dice = self._dice("courses")
        high, wide = SIDE / rows, SIDE / each
        bend = [uneven * R.rough(self.seed * 17 + k, 1.6) for k in (1, 2)]
        x, y = (R._X + bend[0]) % SIDE, (R._Y + bend[1]) % SIDE
        row = np.minimum((y / high).astype(int), rows - 1)
        along = (x + (row % 2) * wide / 2) % SIDE
        column = np.minimum((along / wide).astype(int), each - 1)
        inx, iny = along % wide, y % high
        edge = np.minimum(np.minimum(inx, wide - inx), np.minimum(iny, high - iny)) - joint / 2
        for k in range(rows * each):
            here = (row * each + column) == k
            ways = dice.uniform(-tilt, tilt), dice.uniform(-tilt, tilt)
            self.height[here] += (ways[0] * (inx / wide - 0.5) + ways[1] * (iny / high - 0.5))[here]
            self.own[here] += own * dice.uniform(-1, 1)
            for cx, cy in ((0, 0), (wide, 0), (0, high), (wide, high)):
                if dice.random() < chipped / 2:
                    gone = np.hypot(inx - cx, iny - cy) - dice.uniform(2.0, 3.6)
                    edge = np.where(here, np.minimum(edge, gone), edge)
        self.joint, self.which = np.maximum(edge, 0), row * each + column
        self.height += deep * (np.clip(edge / bevel, -0.6, 1) - 1)
        self.points = [(0, 0)]
        return self

    def ridges(self, many=5, sway=1.5, wide=0.7, soft=1.5, deep=1.2, own=0.25, parted=2, slant=35.0):
        """Ridges that run up the face and deep furrows between, as bark splits while the trunk grows: the furrows wander, two come near and part again. `parted`: how
        many times a ridge is broken across, aslant, never at its neighbour's height, so that it reads as plates and not as boards."""
        dice = self._dice("ridges")
        turn = R._Y * 2 * math.pi / SIDE
        lines = []
        for k in range(many):
            a, b = dice.uniform(0, 6.28), dice.uniform(0, 6.28)
            lines.append(SIDE * (k + dice.uniform(-0.22, 0.22)) / many + sway * (0.7 * np.sin(turn + a) + 0.45 * np.sin(2 * turn + b)))
        bend = 0.5 * R.rough(self.seed * 19, 1.1)
        across = [np.abs((R._X + bend - line + SIDE / 2) % SIDE - SIDE / 2) for line in lines]
        gap = np.min(across, axis=0) - wide * (0.75 + 0.5 * R.rough(self.seed * 23, 2.5))
        self.which = np.sum([((R._X - line) % SIDE) < ((R._X - lines[0]) % SIDE) for line in lines[1:]], axis=0)
        level = dice.uniform(0, SIDE)
        for k in range(many):
            here = self.which == k
            self.own[here] += own * dice.uniform(-1, 1)
            level += SIDE * 0.382
            for n in range(parted):
                lean = math.tan(math.radians(dice.choice((-1, 1)) * dice.uniform(0.4, 1) * slant))
                from_it = (R._Y - level - n * SIDE / parted - dice.uniform(-3, 3) + lean * ((R._X - lines[0]) % SIDE) + 0.6 * bend + SIDE / 2) % SIDE - SIDE / 2
                # It overhangs: the plate above ends sharply over the one below.
                self.height[here] += (0.5 * np.exp(-np.clip(-from_it, 0, None) / 2.5) * (from_it < 0))[here]
                gap = np.where(here, np.minimum(gap, np.abs(from_it) - 0.25), gap)
        self.joint = np.maximum(gap, 0)
        self.height += deep * (np.clip(gap / soft, -0.3, 1) - 1)
        self.points = [(0, 0)]
        return self

    def beds(self, many=16, wide=(6, 13), high=(0.8, 1.8), turn=-6.0, much=0.5):
        """Low swellings laid level, one over another: how a rock settled, or how it was pressed."""
        bend = [1.0 * R.rough(self.seed * 5 + k, 2.5) for k in (1, 2)]
        self.height += much * R.lenses(self.seed * 3 + 1, many, wide, high, turn, bend)
        return self

    def rough(self, much=0.12, grain=0.9):
        """Its skin. Little: it roughens an edge of tone, it makes no mark of its own."""
        self.height += much * R.rough(self.seed * 13, grain)
        return self

    def breaks(self, main=2, long=(14, 24), branches=2, wide=0.62, way=None, spread=35.0):
        """Cracks. The `main` ones set out from a joint; `branches` smaller ones leave each, shorter, thinner, aslant; and a third kind, a few pixels long, leaves those.
        `way`: in degrees, the way the matter parts; each goes off it by `spread` at most."""
        dice = self._dice("breaks")
        edge = np.argwhere(self.joint < 0.25) if self.points else None

        def crooked(x, y, way, far):
            path, left = [(x, y)], far
            while left > 0:
                step = min(left, dice.uniform(2.5, 5))
                way += dice.uniform(-28, 28)
                x, y, left = x + step * math.cos(math.radians(way)), y + step * math.sin(math.radians(way)), left - step
                path.append((x, y))
            return path, way
        for _ in range(main):
            y, x = (edge[dice.randrange(len(edge))] / R.FINE) if edge is not None and len(edge) else (dice.uniform(0, SIDE), dice.uniform(0, SIDE))
            heading = (dice.uniform(0, 360) if way is None else way + dice.choice((0, 180))) + dice.uniform(-spread, spread)
            stem, _ = crooked(x, y, heading, dice.uniform(*long))
            self.open = np.maximum(self.open, R.cracks([stem], wide))
            for _ in range(branches):
                k = dice.randrange(1, len(stem))
                twig, last = crooked(*stem[k], heading + dice.choice((-1, 1)) * dice.uniform(35, 75), dice.uniform(0.25, 0.5) * long[0])
                self.open = np.maximum(self.open, 0.8 * R.cracks([twig], wide * 0.8))
                if dice.random() < 0.5:
                    bit, _ = crooked(*twig[-1], last + dice.choice((-60, 60)), 3)
                    self.open = np.maximum(self.open, 0.55 * R.cracks([bit], wide * 0.7))
        return self

    def light(self, steep=0.9, hollow=0.7, even=0.85, crack=1.5):
        """How light each pixel is. `crack`: how dark an open one; its lower lip takes the light."""
        return R.lit(self.height - 0.9 * self.open, self.own - crack * self.open, steep, hollow, even)

    def toned(self, shares, least=3, **light):
        """Numbers of tones, `shares` of a hundred of each, the darkest first; no patch under `least`."""
        seen = self.light(**light)
        return merged(np.digitize(seen, np.percentile(seen, np.cumsum(shares)[:-1] * 100 / sum(shares))), least)


def small(field):
    """A fine field, a number a pixel."""
    return field.reshape(SIDE, R.FINE, SIDE, R.FINE).mean((1, 3))


def seamed(seed, ways=((1, 0), (0, 1)), wide=1.0, uneven=1.0, sway=3.0, gone=0.0):
    """A mineral that came up the cracks: veins that go from one side to the other and are met again in the next block, so that no block shows where it ends. Each of
    `ways` is how many blocks along and down a vein goes before it comes back to where it was. `wide` at most, pinched to nothing in places and swollen in others by
    `uneven`; `gone`: how much of it is missing. (A mask of the pixels, how far each is inside.)"""
    dice, near = random.Random(f"{seed} seamed"), np.full((R.N, R.N), 99.0)
    for dx, dy in ways:
        x, y, long = dice.uniform(0, SIDE), dice.uniform(0, SIDE), math.hypot(dx, dy)
        bends = [(n, dice.uniform(0, 6.28), sway / n ** 0.8) for n in (1, 2, 3, 5)]
        for t in np.linspace(0, 1, int(SIDE * 1.6 * long), endpoint=False):
            off = sum(much * math.sin(2 * math.pi * n * t + at) for n, at, much in bends) / 1.6
            px, py = x + SIDE * dx * t - off * dy / long, y + SIDE * dy * t + off * dx / long
            a, b = R.near(px % SIDE, py % SIDE)
            near = np.minimum(near, a * a + b * b)
    swell = np.clip(0.62 - gone + 0.55 * uneven * R.rough(seed * 41, 2.2), -0.4, 1.5)
    inside = wide * 1.5 * swell + 0.25 * R.rough(seed * 43, 0.8) - np.sqrt(near)
    return small((inside > 0).astype(float)) > 0.45, small(inside)


def faceted(mask, seed, across=7, own=0.7, proud=2.2):
    """How light each pixel of what stands out of a face is: it breaks in planes, each with its own."""
    bend = [0.5 * R.rough(seed + k, 1.5) for k in (1, 2)]
    points = R.seeds(seed, across)
    hump, which, joint = R.lumps(points, corners=1.4, bend=bend)
    fine = np.kron(mask.astype(float), np.ones((R.FINE, R.FINE)))
    return R.lit(proud * R.soft(fine, 0.7) + np.minimum(joint, 1.0) + 1.5 * hump, own * np.random.default_rng(seed).uniform(-1, 1, len(points))[which], 0.9, 0.4, 0.0)


def shaded(at, mask, by=1, far=1):
    """The ground round what stands out of it: darker where its shadow falls, under it and to its right; and it sits in the ground, so a hair darker all round."""
    at, fallen = at.copy(), np.zeros(at.shape, bool)
    for k in range(1, far + 1):
        fallen |= np.roll(mask, (k, 0), (0, 1)) | np.roll(mask, (k, k), (0, 1)) | np.roll(mask, (0, k), (0, 1))
    at[fallen & ~mask] -= by
    return np.maximum(at, 0)


def cut(light, mask, shares):
    """Numbers of tones of the pixels of `mask` alone, `shares` of a hundred of each."""
    edges = np.percentile(light[mask], np.cumsum(shares)[:-1] * 100 / sum(shares))
    return np.digitize(light, edges)


def over(image, at, tones, mask):
    """What lies on a face, laid on its picture."""
    image.paste(picture(at, tones), (0, 0), Image.fromarray((mask * 255).astype(np.uint8)))
    return image


def strokes(at, seed, many, size, way=0.0, by=1, rest=None, slack=12.0):
    """Marks laid last on numbers of tones: `many`, each `size` (from, to) pixels long along `way` (degrees, or one a pixel), that move what is there by `by` tones.
    None within a mark's length of another, nor where `rest` is: a face needs places where nothing happens."""
    at, dice, taken = at.copy(), random.Random(f"{seed} strokes"), np.zeros(at.shape, bool) if rest is None else rest.copy()
    top = at.max()
    for _ in range(many * 6):
        if many <= 0:
            break
        x, y, long = dice.uniform(0, SIDE), dice.uniform(0, SIDE), dice.randint(*size)
        path, px, py = [], x, y
        for _ in range(long):
            here = int(py) % SIDE, int(px) % SIDE
            angle = math.radians((way[here] if isinstance(way, np.ndarray) else way) + dice.uniform(-slack, slack))
            path.append(here)
            px, py = px + math.cos(angle), py + math.sin(angle)
        if any(taken[place] for place in path):
            continue
        near = np.zeros(at.shape, bool)
        for place in path:
            at[place] = np.clip(at[place] + by, 0, top)
            near[place] = True
        taken |= round_about(round_about(near, AROUND), AROUND)
        many -= 1
    return at


def picture(at, tones):
    """Numbers of tones in their colours."""
    colours = np.array([[int(tone[k:k + 2], 16) for k in (1, 3, 5)] + [255] for tone in tones], np.uint8)
    return Image.fromarray(colours[np.clip(at, 0, len(tones) - 1)])
