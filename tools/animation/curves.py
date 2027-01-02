"""The curves of a movement: how a value goes from one key to the next, and how few keys tell it.

Between two keys the game goes straight (`runtime.py`). So what is drawn here by a few poses and a curve through them is written
as the keys that a straight line needs to follow it within an error that is chosen (`thinned`)."""
import numpy as np


def hermite(a, b, leaves, lands, s):
    """From `a` to `b` as `s` goes from 0 to 1, with the speeds `leaves` and `lands` at its ends."""
    return (2 * s ** 3 - 3 * s ** 2 + 1) * a + (s ** 3 - 2 * s ** 2 + s) * leaves + (3 * s ** 2 - 2 * s ** 3) * b + (s ** 3 - s ** 2) * lands


def slopes(times, values):
    """The speed at each key of a curve through them that never goes past one (Fritsch and Carlson): still where it turns back, and at
    both its ends."""
    times, values = np.asarray(times, float), np.asarray(values, float)
    spans = np.diff(times)[:, None]
    steps = np.diff(values, axis=0) / spans
    out = np.zeros_like(values)
    if len(times) > 2:
        before, after = steps[:-1], steps[1:]
        w0, w1 = 2 * spans[1:] + spans[:-1], spans[1:] + 2 * spans[:-1]
        same = before * after > 0
        safe = lambda v: np.where(same, v, 1.0)
        out[1:-1] = np.where(same, (w0 + w1) / (w0 / safe(before) + w1 / safe(after)), 0.0)
    return out


def through(keys, t):
    """The value at `t` of the curve through `keys`, [(time, numbers)]: each pose is held exactly, at its moment."""
    times = [k for k, _ in keys]
    if t <= times[0] or len(keys) == 1:
        return tuple(map(float, keys[0][1]))
    if t >= times[-1]:
        return tuple(map(float, keys[-1][1]))
    values = np.array([v for _, v in keys], float)
    speeds = slopes(times, values)
    k = int(np.searchsorted(times, t, side="right")) - 1
    span = times[k + 1] - times[k]
    return tuple(map(float, hermite(values[k], values[k + 1], speeds[k] * span, speeds[k + 1] * span, (t - times[k]) / span)))


def rounded(loop, waves):
    """A loop, sampled evenly, kept to its first `waves` harmonics: what is heavy has no corner in its way."""
    parts = np.fft.rfft(loop)
    parts[waves + 1:] = 0
    return np.fft.irfft(parts, len(loop))


def over(need, waves, most=60):
    """A loop of `waves` harmonics that is never under `need`, and as near to it as that lets it."""
    out = rounded(need, waves)
    for _ in range(most):
        short = need - out
        if short.max() < 1e-3:
            return out
        out = out + rounded(np.maximum(short, 0.0) * 1.6, waves)
    return out + max(0.0, float((need - out).max()))


def _off(path, a, b):
    """How far each of the values of `path`, (time, number), between `a` and `b` is from the straight line of the game from one to the
    other: in degrees for turns, in units for places."""
    times, values, turns = path
    part = ((times[a + 1:b] - times[a]) / (times[b] - times[a]))[:, None]
    straight = values[a] + (values[b] - values[a]) * part
    if not turns:
        return np.linalg.norm(straight - values[a + 1:b], axis=1)
    straight /= np.linalg.norm(straight, axis=1)[:, None]
    return np.degrees(2 * np.arccos(np.clip(np.abs((straight * values[a + 1:b]).sum(axis=1)), 0, 1)))


def thinned(keys, most, turns):
    """The fewest of `keys` that a straight line from one to the next needs to stay within `most` of them all (degrees for the quaternions of
    `turns`, units else); its first and its last are always there."""
    if len(keys) < 3:
        return keys
    path = np.array([t for t, _ in keys]), np.array([v for _, v in keys], float), turns
    kept, open_ = {0, len(keys) - 1}, [(0, len(keys) - 1)]
    while open_:
        a, b = open_.pop()
        if b - a < 2:
            continue
        off = _off(path, a, b)
        if off.max() > most:
            at = a + 1 + int(np.argmax(off))
            kept.add(at)
            open_ += [(a, at), (at, b)]
    return [keys[k] for k in sorted(kept)]


def lighter(tracks, degrees=0.2, units=0.008):
    """`tracks` without the keys nobody would miss: none of its joints is ever `degrees` nor `units` from where it was."""
    return {bone: {path: thinned(keys, units if path == "position" else degrees, path == "quat") for path, keys in said.items()} for bone, said in tracks.items()}


def flowing(tracks, length, every=1 / 30):
    """Tracks written as a few poses, each a turn in degrees or a place, as the curve through them: nothing starts nor stops at once, as it
    does on the straight lines between them. A pose keeps its moment: a blow lands when it did."""
    out = {}
    for bone, said in tracks.items():
        out[bone] = {}
        for path, keys in said.items():
            if path not in ("rotation", "position") or len(keys) < 3:
                out[bone][path] = keys
                continue
            times = sorted({*(float(t) for t, _ in keys), *np.round(np.arange(0.0, length, every), 5)})
            out[bone][path] = [(t, through(keys, t)) for t in times]
    return out

