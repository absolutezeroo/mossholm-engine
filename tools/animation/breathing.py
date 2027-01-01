"""Breath: slow in large animals and quick in small ones, in through half of the time it takes to go out."""
import math


def each(long):
    """Seconds a breath takes at rest, for legs `long` units long (after the breaths of mammals by their weight)."""
    return min(max(1.1 * (long / 5) ** 0.75, 0.45), 4.0)


def chest(t):
    """How full, 0 to 1, at `t` of a breath: in, out, and a rest before the next."""
    t %= 1.0
    if t < 0.36:
        return 0.5 - 0.5 * math.cos(math.pi * t / 0.36)
    if t < 0.86:
        return 0.5 + 0.5 * math.cos(math.pi * (t - 0.36) / 0.5)
    return 0.0
