"""Off the ground and back: `jump_start` as it is thrown, `fall` until it lands, `land` where it stops there. The game has a creature jump at every
step of the land it goes up; without these it does so as it stands, its legs straight under it.

The game moves the body: here is only how it is held. It is off the ground as the first clip begins, so that what would come before a jump, a crouch,
cannot be seen: it goes straight into the push."""
import math
from dataclasses import dataclass

from . import curves, foot_ik, foot_lock
from .skeleton import turn

RISES = 0.30      # seconds of `jump_start`: about as long as a body goes up
HANGS = 0.9       # of a turn of `fall`
LANDS = 0.55      # of `land`


@dataclass(frozen=True)
class Leap:
    """How a kind leaps. In degrees, and in shares of the length of its legs."""
    rears: float = 16.0     # how far its front goes up as it is thrown
    dives: float = 7.0      # and down before it lands
    tucks: float = 0.45     # how high its fore feet are taken under it
    trails: float = 0.45    # how far its hind feet are left behind
    gives: float = 0.2      # how deep it goes as it lands
    bends: float = 6.0      # its back
    rolls: float = 1.0      # how much its feet hang, folded at their ankles


def _keys(pairs, t):
    return curves.through([(at, v if isinstance(v, tuple) else (v,)) for at, v in pairs], t)


def _tracks(standing, rig, leap, length, body, feet, n):
    """`body(t)`: (pitch, bend of its back, how high, its neck); `feet(back, t)`: (up, ahead, turn of the sole) of a fore or of a hind foot."""
    nod = "neck" if rig.has("neck") else "head"
    size = rig.legs[0].long

    def moved(t):
        pitch, bend, up, neck = body(t)
        out = {"body": ((pitch - 0.35 * bend, 0, 0), (0, up * size, 0)), nod: ((neck if nod == "neck" else neck - 0.8 * pitch, 0, 0), (0, 0, 0))}
        if nod == "neck":
            out["head"] = ((-0.8 * (neck + pitch), 0, 0), (0, 0, 0))
        if rig.has("pelvis"):
            out["pelvis"] = ((bend, 0, 0), (0, 0, 0))
        for k, bone in enumerate(b for b in ("tail", "tail_end") if rig.has(b)):
            # It is left behind by what its body does.
            late = body(max(0.0, t - 0.06 * (k + 1)))[0]
            out[bone] = ((-10 - 0.7 * late if k == 0 else -6, 0, 0), (0, 0, 0))
        return out

    def held(leg, t):
        up, ahead, pitch = feet(leg.back, t - (0.03 if leg.side == "l" else 0.0))
        ankle, sole, _ = foot_lock.planted(leg, (0, up * leg.long, -ahead * leg.long), leap.rolls * pitch)
        places = rig.places({b: (turn(*r), p) for b, (r, p) in moved(t).items()})
        return foot_ik.within(leg, places[leg.parent], ankle) if up else ankle, sole
    return standing(rig, length, moved, held, n=n)


def clips(standing, rig, leap):
    """[(name, seconds, loops, tracks)] of an animal on four legs."""
    a, d = leap.rears, leap.dives
    start = _tracks(standing, rig, leap, RISES,
                    lambda t: (*_keys([(0, a), (0.14, 0.8 * a), (RISES, 0.1 * a)], t), *_keys([(0, leap.bends), (0.12, 0.6 * leap.bends), (RISES, -0.5 * leap.bends)], t), 0.0,
                               *_keys([(0, 10), (0.14, 2), (RISES, -4)], t)),
                    # Its hind feet push to the last, then are left behind; its fore feet are folded at once, and go for what comes.
                    lambda back, t: _keys([(0, (0.02, -0.5 * leap.trails, -40)), (0.12, (0.18, -1.15 * leap.trails, -62)), (RISES, (0.42, -0.75 * leap.trails, -48))] if back else
                                          [(0, (0.6 * leap.tucks, 0.10, -30)), (0.12, (leap.tucks, 0.16, -42)), (RISES, (0.62 * leap.tucks, 0.34, -10))], t), 12)
    beat = lambda t: math.sin(2 * math.pi * t / HANGS)
    fall = _tracks(standing, rig, leap, HANGS, lambda t: (-d + 0.8 * beat(t), -0.8 * leap.bends, 0.0, 5 + beat(t)),
                   lambda back, t: (0.38 + 0.03 * beat(t), -0.05, -26) if back else (0.07 + 0.02 * beat(t), 0.30, 4), 12)
    low = leap.gives
    land = _tracks(standing, rig, leap, LANDS,
                   lambda t: (*_keys([(0, -0.5 * d), (0.09, -0.35 * d), (0.30, 0.12 * d), (LANDS, 0)], t), *_keys([(0, -0.5 * leap.bends), (0.1, -0.6 * leap.bends), (0.34, 0), (LANDS, 0)], t),
                              *_keys([(0, -0.35 * low), (0.1, -low), (0.33, 0.06 * low), (LANDS, 0)], t), *_keys([(0, 2), (0.13, -9), (0.36, 2), (LANDS, 0)], t)),
                   lambda back, t: (0.0, 0.0, 0.0), 26)
    return [("jump_start", RISES, False, start), ("fall", HANGS, True, fall), ("land", LANDS, False, land)]

