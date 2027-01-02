"""Curves, and what follows them: a line of one pixel, a strip of any width, limbs that taper and fork. A limb knows where each of its pixels is on it
(`Grain`): how far along, how far across, and which way it goes there. That is what light, fibres and wear are laid by."""
import math
from dataclasses import dataclass

import numpy as np

from .shape import Shape

# How finely a curve is followed: points a pixel.
FINE = 4


def smooth(points, closed=False):
    """A curve through every point, which never makes a loop between two that are near (Catmull-Rom, centripetal)."""
    points = [np.array(p, float) for p in points]
    if len(points) < 3:
        return straight(points)
    points = [points[-1], *points, points[0], points[1]] if closed else [2 * points[0] - points[1], *points, 2 * points[-1] - points[-2]]
    out = []
    for p0, p1, p2, p3 in zip(points, points[1:], points[2:], points[3:]):
        t0 = 0.0
        t1, t2, t3 = np.cumsum([max(math.sqrt(np.hypot(*(b - a))), 1e-6) for a, b in ((p0, p1), (p1, p2), (p2, p3))])
        steps = max(2, round(float(np.hypot(*(p2 - p1))) * FINE))
        for t in np.linspace(t1, t2, steps, endpoint=False):
            a1, a2, a3 = ((end - t) / (end - start) * a + (t - start) / (end - start) * b for a, b, start, end in ((p0, p1, t0, t1), (p1, p2, t1, t2), (p2, p3, t2, t3)))
            b1, b2 = (t2 - t) / (t2 - t0) * a1 + (t - t0) / (t2 - t0) * a2, (t3 - t) / (t3 - t1) * a2 + (t - t1) / (t3 - t1) * a3
            out.append((t2 - t) / (t2 - t1) * b1 + (t - t1) / (t2 - t1) * b2)
    return np.array([*out, points[-2]])


def straight(points):
    """From point to point, with corners."""
    out = [np.array(points[0], float)]
    for a, b in zip(points, points[1:]):
        a, b = np.array(a, float), np.array(b, float)
        steps = max(1, round(float(np.hypot(*(b - a))) * FINE))
        out += [a + (b - a) * k / steps for k in range(1, steps + 1)]
    return np.array(out)


def bezier(*points):
    """Drawn towards the middle points without reaching them: three points, or four."""
    points = [np.array(p, float) for p in points]
    steps = max(2, round(sum(float(np.hypot(*(b - a))) for a, b in zip(points, points[1:])) * FINE))
    out = []
    for t in np.linspace(0, 1, steps + 1):
        now = points
        while len(now) > 1:
            now = [a + (b - a) * t for a, b in zip(now, now[1:])]
        out.append(now[0])
    return np.array(out)


def arc(x, y, radius, start, end):
    """Part of a circle, from `start` to `end`, degrees clockwise from the right."""
    steps = max(2, round(abs(math.radians(end - start)) * radius * FINE))
    ways = np.radians(np.linspace(start, end, steps + 1))
    return np.stack([x + radius * np.cos(ways), y + radius * np.sin(ways)], -1)


def traced(points):
    """The pixels of a line of one pixel along a curve: each touches the next, and none only fills a corner."""
    points = np.asarray(points, float)
    out = []
    for x, y in np.floor(straight(points) + 0.5).astype(int) if len(points) > 1 else np.floor(points + 0.5).astype(int):
        if not out or out[-1] != (x, y):
            out.append((int(x), int(y)))
    k = 1
    while k < len(out) - 1:
        (x0, y0), (x1, y1), (x2, y2) = out[k - 1:k + 2]
        if (x0 == x1 or y0 == y1) and (x2 == x1 or y2 == y1) and x0 != x2 and y0 != y2:
            del out[k]
        k += 1
    return out


@dataclass
class Grain:
    """Where each pixel of a part is on it. Out of the part the numbers mean nothing."""
    shape: Shape
    # From 0 where it begins to 1 at its tip; and the same in pixels.
    along: np.ndarray
    far: np.ndarray
    # From -1 on its left edge, for who goes along it, to 1 on its right one; and half its width there, in pixels.
    across: np.ndarray
    half: np.ndarray
    # Which way it goes: (x, y), of length 1.
    way: np.ndarray
    # Which limb, by its number.
    limb: np.ndarray


def _between(widths, t):
    """A width at each place from 0 to 1, without a break where two parts meet."""
    return np.interp(t, np.linspace(0, 1, len(widths)), widths)


class Limb:
    """A curve with a width: a branch, a handle, a blade of grass. `points`: what it goes through; `widths`: from its foot to its tip, spaced
    evenly; `sawn`: both its ends are cut across, as a handle's, and not round."""

    def __init__(self, points, widths, bend=smooth, sawn=False):
        self.sawn = sawn
        self.curve = bend(points)
        self.widths = [float(wide) for wide in widths]
        steps = np.hypot(*np.diff(self.curve, axis=0).T)
        self.far = np.concatenate([[0], np.cumsum(steps)])
        self.forks = []

    @property
    def long(self):
        return float(self.far[-1])

    def at(self, t):
        """The point at a share of its length."""
        return np.array([np.interp(t * self.long, self.far, self.curve[:, k]) for k in (0, 1)])

    def way(self, t):
        """Which way it goes there, of length 1."""
        step = self.at(min(1, t + 0.5 / self.long)) - self.at(max(0, t - 0.5 / self.long))
        return step / (np.hypot(*step) or 1)

    def fork(self, at, through, widths):
        """A limb that leaves this one at a share `at` of its length and goes through these points. Gives the new limb, which may fork too."""
        limb = Limb([tuple(self.at(at)), *through], widths)
        self.forks.append(limb)
        return limb

    def limbs(self):
        """This one and all that leave it, from the foot."""
        return [self, *(limb for fork in self.forks for limb in fork.limbs())]

    def _grain(self, sheet, number):
        high, wide = sheet.high, sheet.wide
        best = np.full((high, wide), np.inf)
        out = {name: np.zeros((high, wide)) for name in ("along", "far", "across", "half")}
        way, past = np.zeros((high, wide, 2)), np.zeros((high, wide), bool)
        last = len(self.curve) - 2
        for k in range(len(self.curve) - 1):
            (x0, y0), (x1, y1) = self.curve[k], self.curve[k + 1]
            dx, dy = x1 - x0, y1 - y0
            long = math.hypot(dx, dy)
            if long < 1e-9:
                continue
            free = ((sheet.x - x0) * dx + (sheet.y - y0) * dy) / long ** 2
            t = np.clip(free, 0, 1)
            off_x, off_y = sheet.x - x0 - t * dx, sheet.y - y0 - t * dy
            gone = self.far[k] + t * long
            # To the right of who goes along it is positive, y going down.
            side = (dx * off_y - dy * off_x) / long
            half = _between(self.widths, gone / self.long) / 2
            # A pixel whose middle is on the left edge is in, on the right edge out: a width of 2 is two pixels, not one nor three.
            away = np.hypot(off_x, off_y)
            share = (away + np.where(side > 1e-9, 1e-6, -1e-6)) / np.maximum(half, 1e-6)
            nearer = share < best
            best = np.where(nearer, share, best)
            for name, value in (("along", gone / self.long), ("far", gone), ("across", np.where(side >= 0, 1, -1) * away / np.maximum(half, 1e-6)), ("half", half)):
                out[name] = np.where(nearer, value, out[name])
            way = np.where(nearer[..., None], (dx / long, dy / long), way)
            past = np.where(nearer, (k == 0) & (free * long < -0.5) | (k == last) & ((free - 1) * long > 0.5), past)
        mask = (best < 1) & ~(past & self.sawn)
        if self.sawn:
            mask = Shape(mask).trimmed().mask
        # Where it is thinner than a pixel and a half its width says nothing any more: it is a line.
        thin = _between(self.widths, self.far / self.long) < 1.5
        if thin.any():
            # Each stretch of it by itself: one thin at both its ends is not a bow with its string.
            runs = np.split(np.arange(len(thin)), np.flatnonzero(np.diff(thin)) + 1)
            mask = (mask & (out["half"] >= 0.75)) | sheet.pixels(*(place for run in runs if thin[run[0]] for place in traced(self.curve[run]))).mask
        return best, Grain(Shape(mask), out["along"], out["far"], np.clip(out["across"], -1, 1), out["half"], way, np.full((high, wide), number))

    def drawn(self, sheet, crotch=0):
        """Its `Grain` and that of all that leaves it, as one. Where two meet, a pixel is of the one it lies deeper in. `crotch`: how far the sharp corners
        between them are filled."""
        whole, best = None, None
        for number, limb in enumerate(self.limbs()):
            share, grain = limb._grain(sheet, number)
            share = np.where(grain.shape.mask, np.minimum(share, 0.999), np.maximum(share, 1))
            if whole is None:
                whole, best = grain, share
                continue
            nearer = share < best
            best = np.where(nearer, share, best)
            whole = Grain(whole.shape | grain.shape, *(np.where(nearer[..., None] if one.ndim == 3 else nearer, two, one) for one, two in (
                (getattr(whole, name), getattr(grain, name)) for name in ("along", "far", "across", "half", "way", "limb"))))
        if crotch and len(self.limbs()) > 1:
            whole.shape = whole.shape.closed(crotch)
        return whole


def spun(sheet, shape, foot, tip):
    """The `Grain` of a shape drawn another way (a polygon, a grid), as if it were a limb from `foot` to `tip`: its sides are where it ends across that line."""
    (x0, y0), (x1, y1) = foot, tip
    long = math.hypot(x1 - x0, y1 - y0)
    way = np.array([(x1 - x0) / long, (y1 - y0) / long])
    far = (sheet.x - x0) * way[0] + (sheet.y - y0) * way[1]
    side = way[0] * (sheet.y - y0) - way[1] * (sheet.x - x0)
    across, half = np.zeros(far.shape), np.ones(far.shape)
    for row in np.unique(np.round(far[shape.mask])):
        here = shape.mask & (np.round(far) == row)
        low, high = side[here].min() - 0.5, side[here].max() + 0.5
        across[here], half[here] = 2 * (side[here] - low) / (high - low) - 1, (high - low) / 2
    return Grain(shape, np.clip(far / long, 0, 1), far, across, half, np.broadcast_to(way, (*far.shape, 2)).copy(), np.zeros(far.shape, int))
