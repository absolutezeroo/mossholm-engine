"""How a picture is made, in numbers: what people who draw at this size look for, measured so that it does not rest on a tired eye.

`jagged` follows Kuo, Chu and Yang, "Feature-Aware Pixel Art Animation" (2016): along an outline, the slopes of three steps that follow one another must not go
up and down again. `stacked` follows "Pixel Fixer" (TU Delft): two runs of two tones, one against the other, that begin and end at the same place. What the
numbers are worth was measured on pictures of every kind before any became a rule: see `docs/specs/drawing-engine.md`."""
import colorsys

import numpy as np

from drawing.shape import Shape
from tiling import lightness


def _runs(line):
    """[(start, end)] of the stretches of one value, the clear ones (-1) left out."""
    cuts = np.flatnonzero(np.diff(line)) + 1
    edges = [0, *cuts.tolist(), len(line)]
    return [(a, b) for a, b in zip(edges, edges[1:]) if line[a] != -1]


def tones(image):
    """Each pixel's tone by a number, -1 where it is clear."""
    px = np.asarray(image.convert("RGBA")).astype(int)
    return np.where(px[..., 3] > 0, (px[..., 0] << 16) + (px[..., 1] << 8) + px[..., 2], -1)


def stacked(image, least=3):
    """Pairs of runs of `least` pixels or more that lie one against the other and end together, for a hundred pixels: the eye reads the grid, not the thing."""
    grid, pairs = tones(image), 0
    for way in (grid, grid.T):
        rows = [{run for run in _runs(line) if run[1] - run[0] >= least} for line in way]
        for k in range(len(rows) - 1):
            pairs += sum(way[k][a] != way[k + 1][a] for a, _ in rows[k] & rows[k + 1])
    return 100 * pairs / max(1, (grid != -1).sum())


def steps(shape):
    """Its outline seen from each of the four sides, cut where it turns back: lists of (long, high) of the steps that go one way."""
    out = []
    for mask in (shape.mask, shape.mask[::-1], shape.mask.T, shape.mask.T[::-1]):
        has = mask.any(0)
        first = np.where(has, mask.argmax(0), -99)
        edges = [0, *(np.flatnonzero(np.diff(first)) + 1).tolist(), len(first)]
        runs = [(b - a, int(first[a])) for a, b in zip(edges, edges[1:])]
        line, way = [], 0
        for (long, at), (_, after) in zip(runs, [*runs[1:], (0, -99)]):
            turn = 0 if -99 in (at, after) or abs(after - at) > 2 else int(np.sign(after - at))
            line.append((long, abs(after - at) if turn else 0))
            if turn == 0 or way and turn != way:
                out.append(line)
                line = []
            way = turn
    return [line for line in out if len(line) > 3]


def jagged(image):
    """The share of its steps whose slope goes against the two beside it by more than one pixel: a curve that stutters."""
    bad = all_ = 0
    for line in steps(Shape(tones(image) != -1)):
        longs = [long for long, _ in line[1:-1]]
        for a, b, c in zip(longs, longs[1:], longs[2:]):
            all_ += 1
            bad += (b - a) * (c - b) < 0 and max(abs(b - a), abs(c - b)) > 1
    return bad / max(1, all_)


def crumbs(image, most=2):
    """The share of its pixels in patches of one tone no larger than `most`, the corners counted: they say nothing of a form."""
    grid, small = tones(image), 0
    for tone in np.unique(grid[grid != -1]):
        small += sum(len(part) for part in Shape(grid == tone).parts() if len(part) <= most)
    return small / max(1, (grid != -1).sum())


def light(image):
    """(the darkest, the lightest, how many steps of a tenth between two neighbours) of its lightness, from 0 to 1."""
    px = np.asarray(image.convert("RGBA")) / 255.0
    on = px[..., 3] > 0
    value = px[..., :3] @ (0.299, 0.587, 0.114)
    inside = Shape(on).shrunk().mask
    hard = [abs(value[:, 1:] - value[:, :-1])[inside[:, 1:] & inside[:, :-1]], abs(value[1:] - value[:-1])[inside[1:] & inside[:-1]]]
    hard = np.concatenate(hard)
    return float(value[on].min()), float(value[on].max()), float((hard > 0.25).mean()) if len(hard) else 0.0


def turned(ramp):
    """How far the hue goes from the darkest tone to the lightest, in degrees: towards yellow above 0. Greys have none."""
    first, last = (colorsys.rgb_to_hsv(*(int(tone[k:k + 2], 16) / 255 for k in (1, 3, 5))) for tone in (ramp[1], ramp[-2]))
    return ((last[0] - first[0]) * 360 + 180) % 360 - 180


def counted(image):
    """How much the eye finds to count from block to block: of all the contrast of a face that goes round, the share that lies in marks of 4 to 12 pixels, large
    enough to be known again and small enough to be one thing. 0 for an even ground."""
    rows = np.array(lightness(image))
    down, across = (np.fft.fftfreq(size) for size in rows.shape)
    far = np.hypot(down[:, None], across[None, :])
    power = np.abs(np.fft.fft2(rows - rows.mean())) ** 2
    return float(power[(far > 1 / 33) & (far < 1 / 7)].sum() / max(power.sum(), 1e-9))


def running(image):
    """The longest dark or pale line that leaves by one side where it comes in by the other, as a share of the side: laid in a wall it has no end. Rows, then columns."""
    rows = np.array(lightness(image))
    off = rows - rows.mean()
    return max(float(abs(off.mean(1)).max()), float(abs(off.mean(0)).max())) / max(float(off.std()), 1e-6)
