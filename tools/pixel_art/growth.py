"""What grows: stems, branches and blades as round limbs that taper, each over those behind it, lit from the upper left; and what never stops moving: water,
lava, weeds in a current. What moves goes round: its last picture leads to its first."""
import math

import numpy as np
from PIL import Image

import relief as R

SIDE, FINE = R.SIDE, R.FINE


class Growth:
    """Limbs on a clear ground, `high` pixels high. A limb is a line of discs that touch; the nearer ones are laid last."""

    def __init__(self, high=SIDE):
        self.high = high
        self.y, self.x = (np.mgrid[:high * FINE, :SIDE * FINE] + 0.5) / FINE
        self.tone = np.full(self.x.shape, np.nan)

    def limb(self, points, widths, tone, round_=1.6, edge=1.0, along=None):
        """`points`: [(x, y)], a curve; `widths`: half of it at each; `tone`: of its middle; `round_`: how much its sides turn from the light;
        `edge`: how much darker its rim is, which tells it from the one behind; `along`: tones added from its first point to its last."""
        points, widths = np.array(points, float), np.array(widths, float)
        best, mine = np.full(self.x.shape, np.inf), np.zeros(self.x.shape)
        count = len(points) - 1
        for k in range(count):
            (x0, y0), (x1, y1) = points[k], points[k + 1]
            long = max((x1 - x0) ** 2 + (y1 - y0) ** 2, 1e-9)
            t = np.clip(((self.x - x0) * (x1 - x0) + (self.y - y0) * (y1 - y0)) / long, 0, 1)
            wide = np.maximum(widths[k] + (widths[k + 1] - widths[k]) * t, 0.05)
            dx, dy = (self.x - x0 - t * (x1 - x0)) / wide, (self.y - y0 - t * (y1 - y0)) / wide
            far = np.hypot(dx, dy)
            near = far < best
            best = np.where(near, far, best)
            lit = tone - round_ * (0.62 * dx + 0.78 * dy) - edge * np.clip(far - 0.55, 0, 1) * 2.0
            if along is not None:
                lit = lit + along[0] + (along[1] - along[0]) * (k + t) / count
            mine = np.where(near, lit, mine)
        self.tone = np.where(best <= 1, mine, self.tone)
        return self

    def spot(self, x, y, wide, high, tone):
        """A flat oval over what is there: a mouth, a glint."""
        here = ((self.x - x) / wide) ** 2 + ((self.y - y) / high) ** 2 <= 1
        self.tone = np.where(here, tone, self.tone)
        return self

    def numbers(self):
        """(the tone of each pixel, whether it is there)."""
        four = self.tone.reshape(self.high, FINE, SIDE, FINE).transpose(0, 2, 1, 3).reshape(self.high, SIDE, -1)
        there = (~np.isnan(four)).mean(-1) >= 0.5
        return np.where(there, np.nanmean(np.where(there[..., None], four, 0), -1), 0), there

    def image(self, tones):
        at, there = self.numbers()
        return painted(at, tones, there)


def painted(at, tones, there=None, alpha=255):
    """The picture of a grid of numbers of tones."""
    rgb = np.array([[int(tone[k:k + 2], 16) for k in (1, 3, 5)] for tone in tones], np.uint8)[np.clip(np.round(at), 0, len(tones) - 1).astype(int)]
    cover = np.full(at.shape, alpha, np.uint8) if there is None else np.where(there, alpha, 0).astype(np.uint8)
    return Image.fromarray(np.dstack([np.where(cover[..., None] > 0, rgb, 0), cover]))


def gathered(image, rounds=2):
    """No pixel alone: one that touches none of its colour takes that of most of its neighbours."""
    px = np.array(image)
    high, wide = px.shape[:2]
    for _ in range(rounds):
        for y in range(high):
            for x in range(wide):
                if not px[y, x, 3]:
                    continue
                near = [tuple(px[b, a]) for b in range(max(0, y - 1), min(high, y + 2)) for a in range(max(0, x - 1), min(wide, x + 2)) if (a, b) != (x, y) and px[b, a, 3]]
                if near and tuple(px[y, x]) not in near:
                    px[y, x] = max(sorted(set(near)), key=near.count)
    return Image.fromarray(px)


def curve(x, y, turn, long, bend=0.0, steps=6):
    """Points of a stem from (x, y): `turn` in degrees from straight up, to the right; `bend`: how much it turns on its way."""
    out = [(x, y)]
    for k in range(steps):
        way = math.radians(turn + bend * (k + 0.5) / steps)
        x, y = x + math.sin(way) * long / steps, y - math.cos(way) * long / steps
        out.append((x, y))
    return out


def maze(seed, wide, way=(1.0, 1.0), rounds=60):
    """Walls and valleys that wind and never end, `wide` pixels from one to the next: what a brain coral is. About -1 to 1."""
    field = np.random.default_rng(seed).standard_normal((R.N, R.N))
    for _ in range(rounds):
        field = R.soft(field, wide * 0.17 * way[0], wide * 0.17 * way[1]) - R.soft(field, wide * 0.33 * way[0], wide * 0.33 * way[1])
        field = np.tanh(field / field.std() * 1.2)
    return field


def waves(seed, count, across, down, turns=(1, 2), fall=1.0, least_down=0, least_across=0):
    """A ground of waves that moves and comes back to where it was: each wave has a whole number of crests `across` and `down` the tile, and goes round a
    whole number of `turns` in one loop; `fall`: how much lower the finer ones are. Returns the field at a moment from 0 to 1."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[:SIDE, :SIDE] + 0.5
    parts = []
    while len(parts) < count:
        kx, ky = int(rng.integers(-across, across + 1)), int(rng.integers(least_down, down + 1))
        if (kx, ky) != (0, 0) and abs(kx) >= least_across:
            parts.append((kx, ky, int(rng.integers(turns[0], turns[1] + 1)) * int(rng.choice((-1, 1))), rng.uniform(0, 2 * math.pi), rng.uniform(0.6, 1) / math.hypot(kx, ky) ** fall))
    size = math.sqrt(sum(part[-1] ** 2 for part in parts) / 2)

    def at(moment, slide=0.0):
        return sum(much * np.cos(2 * math.pi * ((kx * x + ky * (y - slide)) / SIDE + turn * moment) + start) for kx, ky, turn, start, much in parts) / size
    return at


def strip(frames):
    out = Image.new("RGBA", (frames[0].width, sum(frame.height for frame in frames)))
    y = 0
    for frame in frames:
        out.paste(frame, (0, y))
        y += frame.height
    return out
