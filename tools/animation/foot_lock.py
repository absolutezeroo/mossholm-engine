"""Where a foot is at each moment of a stride. On the ground it goes back at the very speed the body goes on, so that it stays where it
was put; then it rolls over its toe, and comes forward through the air.

The game turns a stride with the distance that is travelled (`stride`, ADR 0074): what is still here is still there, at any speed."""
import math

import numpy as np

from .curves import hermite
from .skeleton import turn

ROLLS = 0.24   # of a stance: the heel leaves before the toe


def smooth(u):
    u = min(max(u, 0.0), 1.0)
    return u * u * (3 - 2 * u)


def step(leg, t, contact, duty, stride, lift, rolls=32.0, wide=1.0, shift=0.0, tuck=0.0, throws=1.5, softly=0.0):
    """(ankle, turn of the sole, whether it is on the ground) at `t`, 0 to 1 of the stride, of a leg that lands at `contact` and
    stays down for `duty`. `stride`, `lift` and `shift`, how far back its steps are, in units; `tuck`: how much its foot is folded in the air;
    `throws` and `softly`: of its gait."""
    u = (t - contact) % 1.0
    half = stride * duty / 2
    arm = leg.ankle - leg.toe
    # A foot as long as its leg, a frog's, would take its ankle up to its hip.
    far = math.degrees(math.asin(min(1.0, 0.55 * leg.long / max(arm[2], 1e-6))))
    share = min(1.0, far / max(rolls + 0.5 * tuck, 1e-6))
    rolls, tuck = rolls * share, tuck * share
    if u < duty:
        s = u / duty
        z, up = -half + stride * u, 0.0
        pitch = -rolls * smooth((s - 1 + ROLLS) / ROLLS) ** 1.5
    else:
        s = (u - duty) / (1 - duty)
        # Hermite, from where it left to where it lands: it leaves and lands with some of the speed of the ground.
        v = min(0.8 * stride * (1 - duty), throws * half)
        z = hermite(half, -half, v, v, s)
        # Up soon, down late and softly.
        up = lift * math.sin(math.pi * s ** 0.85) if 0 < s < 1 else 0.0
        if softly:
            # Highest a third of the way, and hardly falling any more as it lands.
            up += softly * (lift * 6.75 * s * (1 - s) ** 2 - up)
        pitch = -rolls * (1 - smooth(s / 0.55)) - tuck * math.sin(math.pi * s) ** 2 + 9 * math.sin(math.pi * max(0.0, (s - 0.62) / 0.38))
    sole = turn(pitch)
    toe = leg.toe * np.array((wide, 1, 1)) + np.array((0, up, z + shift))
    # Whatever of its foot is lowest as it turns, its heel, a claw, is as high as it is taken, and no lower.
    sunk = float((leg.hoof @ sole[1]).min() + (sole @ arm)[1])
    return toe + sole @ arm - np.array((0, min(0.0, sunk), 0)), sole, u < duty


def planted(leg, moved=(0.0, 0.0, 0.0), pitch=0.0):
    """The same of a foot that stays where it stands at rest, or `moved` from there."""
    sole = turn(pitch)
    return leg.toe + np.asarray(moved, float) + sole @ (leg.ankle - leg.toe), sole, True
