"""Which pixels a part covers. A `Sheet` makes shapes of its size; shapes are added (`|`), cut (`-`), crossed (`&`), grown, hollowed. None is ever changed:
each operation gives a new one, so that a part can be used twice."""
import math

import numpy as np

SIDES = ((1, 0), (-1, 0), (0, 1), (0, -1))
CORNERS = ((1, 1), (-1, 1), (1, -1), (-1, -1))


def slid(mask, dx, dy, empty=False):
    """`mask` moved; what leaves the sheet is lost, and nothing comes back by the other side."""
    out = np.full_like(mask, empty)
    high, wide = mask.shape[:2]
    if abs(dx) < wide and abs(dy) < high:
        out[max(0, dy):high + min(0, dy), max(0, dx):wide + min(0, dx)] = mask[max(0, -dy):high + min(0, -dy), max(0, -dx):wide + min(0, -dx)]
    return out


class Shape:
    def __init__(self, mask):
        self.mask = np.asarray(mask, bool)
        self.mask.flags.writeable = False

    def _with(self, other, how):
        if self.mask.shape != other.mask.shape:
            raise ValueError(f"two shapes of two sheets: {self.mask.shape[::-1]} and {other.mask.shape[::-1]}")
        return Shape(how(self.mask, other.mask))

    def __or__(self, other):
        return self._with(other, np.logical_or)

    def __and__(self, other):
        return self._with(other, np.logical_and)

    def __sub__(self, other):
        return self._with(other, lambda one, two: one & ~two)

    def __xor__(self, other):
        return self._with(other, np.logical_xor)

    def __invert__(self):
        return Shape(~self.mask)

    def __eq__(self, other):
        return isinstance(other, Shape) and np.array_equal(self.mask, other.mask)

    __hash__ = None

    def __bool__(self):
        return bool(self.mask.any())

    def __len__(self):
        return int(self.mask.sum())

    def __contains__(self, at):
        x, y = at
        high, wide = self.mask.shape
        return 0 <= x < wide and 0 <= y < high and bool(self.mask[y, x])

    def __str__(self):
        return "\n".join("".join("#" if on else "." for on in row) for row in self.mask)

    @property
    def box(self):
        """(left, top, right, bottom), the last ones in it; None when it is empty."""
        rows, columns = np.flatnonzero(self.mask.any(1)), np.flatnonzero(self.mask.any(0))
        return (int(columns[0]), int(rows[0]), int(columns[-1]), int(rows[-1])) if len(rows) else None

    def grown(self, by=1, corners=False):
        """Wider by so many pixels on every side; `corners`: squarely, not as a lozenge."""
        mask = self.mask
        for _ in range(by):
            mask = np.logical_or.reduce([mask, *(slid(mask, *way) for way in (SIDES + CORNERS if corners else SIDES))])
        return Shape(mask)

    def shrunk(self, by=1, corners=False):
        """Narrower on every side; the edge of the sheet is an edge."""
        mask = self.mask
        for _ in range(by):
            mask = np.logical_and.reduce([mask, *(slid(mask, *way) for way in (SIDES + CORNERS if corners else SIDES))])
        return Shape(mask)

    def opened(self, by=1):
        """Without what is thinner than `by` pixels on each side."""
        return self.shrunk(by).grown(by) & self

    def closed(self, by=1):
        """With its narrow gaps filled: the crotch of two branches."""
        return self.grown(by).shrunk(by) | self

    def trimmed(self):
        """Without the pixels that stand out alone: those with one of its own beside them at most, the corners not counted. A thin line would lose its ends."""
        beside = sum(slid(self.mask, *way).astype(int) for way in SIDES)
        return Shape(self.mask & (beside > 1))

    def rim(self, by=1, corners=False):
        """Its own pixels beside its edge."""
        return self - self.shrunk(by, corners)

    def halo(self, by=1, corners=False):
        """The pixels round it, not its own."""
        return self.grown(by, corners) - self

    def edge(self, dx, dy):
        """Its pixels with none of it beside them that way: `edge(0, -1)`, those seen from above."""
        return Shape(self.mask & ~slid(self.mask, -dx, -dy))

    def moved(self, dx, dy):
        return Shape(slid(self.mask, dx, dy))

    def mirrored(self):
        """Left for right."""
        return Shape(self.mask[:, ::-1])

    def upside_down(self):
        return Shape(self.mask[::-1])

    def turned(self, quarters=1):
        """A quarter of a turn to the left, or several: the only turns that keep every pixel."""
        return Shape(np.rot90(self.mask, quarters))

    def parts(self, corners=True):
        """Its pieces that do not touch, the largest first."""
        left, out = {(int(x), int(y)) for y, x in np.argwhere(self.mask)}, []
        while left:
            todo, mask = [min(left, key=lambda at: (at[1], at[0]))], np.zeros_like(self.mask)
            left.discard(todo[0])
            while todo:
                x, y = todo.pop()
                mask[y, x] = True
                for dx, dy in SIDES + CORNERS if corners else SIDES:
                    if (x + dx, y + dy) in left:
                        left.discard((x + dx, y + dy))
                        todo.append((x + dx, y + dy))
            out.append(Shape(mask))
        return sorted(out, key=len, reverse=True)

    def holes(self):
        """What it closes off: clear pixels that no way leads to from outside."""
        high, wide = self.mask.shape
        round_ = np.ones((high + 2, wide + 2), bool)
        round_[1:-1, 1:-1] = ~self.mask
        outside = next(part for part in Shape(round_).parts(corners=False) if (0, 0) in part)
        return Shape((round_ & ~outside.mask)[1:-1, 1:-1])

    def filled(self):
        return self | self.holes()

    def ends(self):
        """Its pixels that touch only one other: the tips of thin lines."""
        beside = sum(slid(self.mask, *way).astype(int) for way in SIDES + CORNERS)
        return Shape(self.mask & (beside == 1))

    def deep(self):
        """How far each of its pixels is from the nearest clear one: 1 on its edge, 0 out of it. The outside of the sheet is clear."""
        high, wide = self.mask.shape
        clear = np.ones((high + 2, wide + 2), bool)
        clear[1:-1, 1:-1] = ~self.mask
        return far_from(Shape(clear))[1:-1, 1:-1]


def far_from(shape):
    """How far each pixel of the sheet is from the nearest of `shape`, in pixels."""
    high, wide = shape.mask.shape
    points = np.argwhere(shape.mask)
    if not len(points):
        return np.full((high, wide), np.inf)
    y, x = np.mgrid[:high, :wide]
    return np.sqrt((x[..., None] - points[:, 1]) ** 2 + (y[..., None] - points[:, 0]) ** 2).min(-1)


class Sheet:
    """A ground of `wide` by `high` pixels on which shapes are made. What goes past its edge is not drawn."""

    def __init__(self, wide=32, high=None):
        self.wide, self.high = wide, high or wide
        self.y, self.x = np.mgrid[:self.high, :self.wide]

    def none(self):
        return Shape(np.zeros((self.high, self.wide), bool))

    def where(self, mask):
        """Of a question asked of every pixel: `sheet.where(sheet.x > sheet.y)`."""
        return Shape(np.broadcast_to(mask, (self.high, self.wide)).copy())

    def pixels(self, *places):
        out = np.zeros((self.high, self.wide), bool)
        for x, y in places:
            if 0 <= x < self.wide and 0 <= y < self.high:
                out[y, x] = True
        return Shape(out)

    def box(self, left, top, right, bottom, round_=0):
        """A rectangle, its last pixels in it; `round_`: how far its corners are cut."""
        x, y = self.x, self.y
        cut = np.maximum(left + round_ - x, x - right + round_).clip(0) + np.maximum(top + round_ - y, y - bottom + round_).clip(0)
        return Shape((x >= left) & (x <= right) & (y >= top) & (y <= bottom) & (cut <= round_))

    def oval(self, x, y, wide, high=None, turn=0.0):
        """`wide` and `high` from edge to edge, about (x, y): a whole place for an odd width, a half one for an even one. `turn` in degrees, to the right."""
        c, s = math.cos(math.radians(turn)), math.sin(math.radians(turn))
        dx, dy = self.x - x, self.y - y
        along, across = dx * c + dy * s, dy * c - dx * s
        return Shape((2 * along / wide) ** 2 + (2 * across / (high or wide)) ** 2 <= 1)

    def polygon(self, *points):
        """Any closed outline, concave ones too: the pixels whose middle is in it, or on its edge."""
        x, y = self.x.astype(float), self.y.astype(float)
        inside, on_edge = np.zeros(x.shape, bool), np.zeros(x.shape, bool)
        for (x0, y0), (x1, y1) in zip(points, points[1:] + points[:1]):
            if y0 != y1:
                inside ^= ((y0 > y) != (y1 > y)) & (x < (x1 - x0) * (y - y0) / (y1 - y0) + x0)
            long = math.hypot(x1 - x0, y1 - y0) or 1e-9
            t = np.clip(((x - x0) * (x1 - x0) + (y - y0) * (y1 - y0)) / long ** 2, 0, 1)
            on_edge |= np.hypot(x - x0 - t * (x1 - x0), y - y0 - t * (y1 - y0)) < 1e-6
        return Shape(inside | on_edge)

    def line(self, *points):
        """One pixel wide from point to point, without a doubled corner."""
        from .paths import traced
        return self.pixels(*traced(points))

    def drawn(self, rows, at=(0, 0), letters=None):
        """A grid of letters as a shape: every one but `.` and the blank, or `letters` alone."""
        places = []
        for j, row in enumerate(rows.strip("\n").split("\n")):
            places += [(at[0] + i, at[1] + j) for i, letter in enumerate(row) if (letter in letters if letters else letter not in ". ")]
        return self.pixels(*places)
