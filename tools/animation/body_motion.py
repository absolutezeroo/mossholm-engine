"""What the trunk does over the feet: its weight goes from one to the other. Each end of the body is carried by its own pair of
legs; its height, its lean and its roll all follow from which of them hold it."""
import math
from dataclasses import dataclass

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


def holds(t, contact, duty):
    """How much a foot holds, 0 to 1: nothing as it lands, all in the middle."""
    u = (t - contact) % 1.0
    return math.sin(math.pi * u / duty) if u < duty else 0.0


def aloft(t, gait):
    """Of the height of its leap, 0 to 1: a thrown body, from when its last foot leaves to when the next one lands."""
    lands = list(gait.lands.values())
    if any((t - c) % 1.0 < gait.duty for c in lands):
        return 0.0
    since, until = min((t - c - gait.duty) % 1.0 for c in lands), min((c - t) % 1.0 for c in lands)
    p = since / max(since + until, 1e-6)
    return 4 * p * (1 - p)


def _carried(t, gait, back):
    return sum(holds(t, c, gait.duty) for (b, _), c in gait.lands.items() if b == back)


def ends(t, gait, n=48):
    """How high the fore end and the hind end are carried, -1 to 1, 0 on the whole of a stride."""
    out = []
    for back in (False, True):
        if not any(b == back for b, _ in gait.lands):
            out.append(out[0])
            continue
        all_ = [_carried(k / n, gait, back) for k in range(n)]
        level, most = sum(all_) / n, max(all_) - min(all_)
        out.append((-2.0 if gait.springs else 2.0) * (_carried(t, gait, back) - level) / max(most, 1e-6))
    return out


def leans(t, gait, back):
    """To which side the weight is, -1 to its left, 1 to its right."""
    r, l = gait.lands[back, "r"], gait.lands[back, "l"]
    if abs(((r - l + 0.5) % 1.0) - 0.5) < 0.2:
        return 0.0   # both at once
    return math.cos(TURN * (t - r - gait.duty / 2))


def trunk(t, gait, style, size, long):
    """What the body and the hips do at `t`: {name: number}. `size`: of its legs beside 10 units; `long`: between its shoulders and its hips."""
    fore, hind = ends(t, gait)
    four = (True, "r") in gait.lands
    lean_h, lean_f = (leans(t, gait, True) if four else leans(t, gait, False)), leans(t, gait, False)
    up = style.bounce * size
    flight = aloft(t, gait)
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
    return out
