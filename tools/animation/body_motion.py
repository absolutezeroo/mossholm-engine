"""What the trunk does over the feet: its weight goes from one to the other. Each end of the body is carried by its own pair of
legs; its height, its lean and its roll all follow from which of them hold it."""
import math
from dataclasses import dataclass

import numpy as np

from .foot_ik import NEVER_STRAIGHT

TURN = 2 * math.pi


@dataclass(frozen=True)
class Style:
    """How a kind carries itself. In units, for an animal whose legs are 10 long, and in degrees."""
    bounce: float = 0.5     # how much each end rises and falls
    sway: float = 0.35      # how far it goes over the feet that hold it
    roll: float = 1.6
    yaw: float = 3.0        # of its hips, as each hind leg reaches
    flex: float = 0.0       # its back bends and stretches
    nod: float = 3.5        # its head, with its fore feet
    head: float = 0.0       # how high it is carried, above how it is at rest
    sink: float = 0.0       # how low it goes, in shares of its legs
    leap: float = 0.0       # and how high with no foot on the ground
    arch: float = 0.0       # how much of `flex` its chest takes the other way: a back that bends in its middle, not a rump that wags
    twist: float = 0.0      # of its shoulders, as each fore leg reaches, whatever its hips do
    steady: float = 0.0     # how level its face stays as its body turns under it, 0 to 1; 0: it follows its neck, as before
    gaze: float = 0.0       # how much of the rise and fall of its body its neck takes back, 0 to 1
    gives: float = 1.0      # below 1, it comes down on a foot sooner than it is carried up by it: a weight
    waves: int = 0          # how many harmonics its weight goes by, few for a heavy one: no corner in its way; 0: as its feet say
    straight: float = NEVER_STRAIGHT   # how straight its legs are as they carry it, of their length: near 1, pillars
    thrown: float = 0.0     # 2: a leap twice as long is four times as high, as what is thrown; 0: they are all as high


def holds(t, contact, duty, gives=1.0):
    """How much a foot holds, 0 to 1: nothing as it lands, all in the middle, or before when `gives` is under 1."""
    u = (t - contact) % 1.0
    return math.sin(math.pi * (u / duty) ** gives) if u < duty else 0.0


def _airs(gait, n=400):
    """The longest of the moments of a stride with no foot down, as a share of it."""
    spans = [0]
    for k in range(2 * n):
        spans.append(0 if any((k / n - c) % 1.0 < gait.duty for c in gait.lands.values()) else spans[-1] + 1)
    return max(spans) / n


def aloft(t, gait, thrown=0.0):
    """Of the height of its leap, 0 to 1: a thrown body, from when its last foot leaves to when the next one lands. `thrown`: of its `Style`."""
    lands = list(gait.lands.values())
    if any((t - c) % 1.0 < gait.duty for c in lands):
        return 0.0
    since, until = min((t - c - gait.duty) % 1.0 for c in lands), min((c - t) % 1.0 for c in lands)
    p = since / max(since + until, 1e-6)
    if not thrown:
        return 4 * p * (1 - p)
    # Its legs throw it and take it back: it leaves the ground already rising, without a jolt.
    return (0.5 - 0.5 * math.cos(TURN * p)) * ((since + until) / _airs(gait)) ** thrown


def _carried(t, gait, back, gives=1.0):
    return sum(holds(t, c, gait.duty, gives) for (b, _), c in gait.lands.items() if b == back)


def ends(t, gait, n=48, gives=1.0):
    """How high the fore end and the hind end are carried, -1 to 1, 0 on the whole of a stride."""
    out = []
    for back in (False, True):
        if not any(b == back for b, _ in gait.lands):
            out.append(out[0])
            continue
        all_ = [_carried(k / n, gait, back, gives) for k in range(n)]
        level, most = sum(all_) / n, max(all_) - min(all_)
        out.append((-2.0 if gait.springs else 2.0) * (_carried(t, gait, back, gives) - level) / max(most, 1e-6))
    return out


def leans(t, gait, back):
    """To which side the weight is, -1 to its left, 1 to its right."""
    r, l = gait.lands[back, "r"], gait.lands[back, "l"]
    if abs(((r - l + 0.5) % 1.0) - 0.5) < 0.2:
        return 0.0   # both at once
    return math.cos(TURN * (t - r - gait.duty / 2))


def rounds(gait, style, size, long, n=64):
    """`trunk` at any moment, each of its numbers kept to the harmonics of its style."""
    if not style.waves:
        return lambda t: trunk(t, gait, style, size, long)
    all_ = [trunk(k / n, gait, style, size, long) for k in range(n)]
    parts = {name: np.fft.rfft([one[name] for one in all_])[:style.waves + 1] / n for name in all_[0]}
    return lambda t: {name: float(part[0].real + 2 * sum((part[k] * np.exp(2j * math.pi * k * t)).real for k in range(1, len(part)))) for name, part in parts.items()}


def trunk(t, gait, style, size, long):
    """What the body and the hips do at `t`: {name: number}. `size`: of its legs beside 10 units; `long`: between its shoulders and its hips."""
    fore, hind = ends(t, gait, gives=style.gives)
    four = (True, "r") in gait.lands
    lean_h, lean_f = (leans(t, gait, True) if four else leans(t, gait, False)), leans(t, gait, False)
    up = style.bounce * size
    flight = aloft(t, gait, style.thrown)
    out = {
        "y": up * (fore + hind) / 2 - style.sink * 10 * size + style.leap * size * flight,
        "x": style.sway * size * (lean_h + lean_f) / 2,
        "pitch": math.degrees(math.atan2(up * (fore - hind), max(long, 4.0, 9 * up))) if four else 0.0,
        "roll": style.roll * (lean_f + 0.3 * lean_h) / 1.3,
    }
    if four:
        h = gait.lands[True, "r"]
        pair = abs(((h - gait.lands[True, "l"] + 0.5) % 1.0) - 0.5) < 0.2
        out["hips_roll"] = 1.3 * style.roll * lean_h - out["roll"]
        out["hips_yaw"] = 0.0 if pair else style.yaw * math.cos(TURN * (t - h))
        # Gathered as the hind feet are about to land, stretched as they leave.
        out["hips_pitch"] = style.flex * math.cos(TURN * (t - h + 0.03))
        out["pitch"] -= style.arch * out["hips_pitch"]
        if style.twist:
            # Its hips go where they went, whatever its shoulders do.
            out["yaw"] = style.twist * math.cos(TURN * (t - gait.lands[False, "r"]))
            out["hips_yaw"] -= out["yaw"]
    return out
