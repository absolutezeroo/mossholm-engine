"""What is not moved but follows: ears, tails, a mane. Each is a weight on a spring, shaken by what carries it, so it comes late and
goes on after."""
import numpy as np


def follows(shaken, seconds, hertz, damping=0.28):
    """How a weight on a spring answers `shaken`, a loop sampled evenly over `seconds`: the same loop, later, larger near its own
    beat. Worked out for the loop itself, so that its end is its beginning."""
    shaken = np.asarray(shaken, float)
    n = len(shaken)
    w = 2j * np.pi * np.fft.rfftfreq(n, seconds / n)
    own = 2 * np.pi * hertz
    return np.fft.irfft(np.fft.rfft(shaken) * own ** 2 / (w ** 2 + 2 * damping * own * w + own ** 2), n)


def beat(size):
    """How often what hangs on an animal swings by itself, a second: a large tail is slow."""
    return 1.5 * max(size, 0.15) ** -0.5


def tail(rig, heights, sides, seconds, size, carried, runs):
    """The turns of each bone of a tail, from how its root goes up and down and from side to side: {bone: [(x, y, z)]}."""
    chain = [b for b in ("tail", "tail_high", "tail_end") if rig.has(b)]
    out, up, side = {}, np.asarray(heights, float), np.asarray(sides, float)
    for k, bone in enumerate(chain):
        up = follows(up, seconds, beat(size) * 1.25, 0.34)
        side = follows(side, seconds, beat(size), 0.34)
        base = carried if k == 0 else carried * 0.25
        wave = 5.0 if runs else 3.0
        out[bone] = [(base - min(max(wave * u, -14), 14), min(max(s * (1.0 + 0.5 * k), -16), 16), 0.0) for u, s in zip(up, side)]
    return out


def ears(rig, heights, seconds, size, back, give=6.0):
    """The ears, laid `back` by so many degrees, that flap as the head goes up and down."""
    up = follows(heights, seconds, 2.6 * beat(size), 0.3)
    late = follows(heights, seconds, 2.3 * beat(size), 0.26)
    hold = lambda v: min(max(give * v, -12), 12)
    return {name: [(back + hold(u), 0.0, 0.0) for u in moved] for name, moved in (("flap_r", up), ("flap_l", late)) if rig.has(name)}
