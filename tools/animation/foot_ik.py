"""A leg of two parts and a foot, turned so that its ankle is where it must be. Exact, never a search: one answer for a place,
so that a leg never flickers."""
import math

import numpy as np

from .skeleton import turn

NEVER_STRAIGHT = 0.985   # of its length: a leg that is quite straight snaps as it bends again


def _ahead(y, z):
    """How far forward a part that hangs is turned, in degrees."""
    return math.degrees(math.atan2(-z, -y))


def reach(leg, hangs, ankle, sole, straight=NEVER_STRAIGHT, slid=(0.0, 0.0, 0.0)):
    """The turns of `leg`, whose parent is at `hangs` (4 x 4), for its ankle to be at `ankle` and its foot turned as `sole` in the
    model: {bone: rotation}, and how much too far the ankle was, in units. `slid`: how far its hip is from where it hangs at rest."""
    thigh, bend, low, foot = leg.bones()
    at = np.linalg.inv(hangs) @ np.append(ankle, 1.0)
    # Its hip is `top - joint of the parent` from what it hangs from.
    v = at[:3] - leg.hangs_at - slid
    # A foot taken up to its hip does not throw the leg aside.
    aside = math.degrees(math.atan2(v[0], max(-v[1], 0.4 * leg.long)))
    y, z = v[1] * math.cos(math.radians(aside)) - v[0] * math.sin(math.radians(aside)), v[2]
    one, two = leg.knee - leg.top, leg.ankle - leg.knee
    a, b, far = np.linalg.norm(one), np.linalg.norm(two), math.hypot(y, z)
    most = straight * (a + b)
    missed = max(0.0, far - most)
    d = min(max(far, abs(a - b) + 0.05 * (a + b)), most)
    y, z = y * d / far, z * d / far
    inside = math.degrees(math.acos(max(-1.0, min(1.0, (a * a + d * d - b * b) / (2 * a * d)))))
    upper = _ahead(y, z) + leg.bends * inside
    knee_y, knee_z = -a * math.cos(math.radians(upper)), -a * math.sin(math.radians(upper))
    lower = _ahead(y - knee_y, z - knee_z)
    first = upper - _ahead(one[1], one[2])
    second = (lower - _ahead(two[1], two[2])) - first
    second = (second + 180) % 360 - 180
    whole = turn(0, 0, aside) @ turn(first)
    flat = (hangs[:3, :3] @ whole @ turn(second)).T @ sole
    return {thigh: whole, bend: turn(second / 2), low: turn(second), foot: flat}, missed


def knee(leg, hangs, turned, slid=(0.0, 0.0, 0.0)):
    """How high the lowest corner of its knee is, and of what its thigh carries."""
    thigh, bend, _, _ = leg.bones()
    at = hangs[:3, :3] @ (leg.hangs_at + slid + turned[thigh] @ (leg.knee - leg.top)) + hangs[:3, 3]
    ring = hangs[:3, :3] @ turned[thigh] @ turned[bend]
    low = at[1] - abs(ring[1][0]) * leg.half[0] - abs(ring[1][2]) * leg.half[1]
    if len(leg.ham):
        hip = hangs[:3, :3] @ (leg.hangs_at + slid) + hangs[:3, 3]
        low = min(low, float((leg.ham @ (hangs[:3, :3] @ turned[thigh])[1]).min() + hip[1]))
    return low


def glides(leg):
    """How much of a step its hip makes, 0 to 1: a shoulder blade goes over the ribs, and a leg as thick as it is long hardly swings, it slides under
    the body, where nobody sees its top."""
    thick = 2 * leg.half[1] / leg.long
    return min(0.6, (0.22 if leg.back else 0.32) + max(0.0, 0.9 * (thick - 0.35)))


def _least(enough, n=14):
    """The least of 0 to 1 that is `enough`, or 1: found by halves, so that it goes smoothly with what it is asked for."""
    if enough(0.0):
        return 0.0
    low, high = 0.0, 1.0
    for _ in range(n):
        middle = (low + high) / 2
        low, high = (low, middle) if enough(middle) else (middle, high)
    return high


def beside(leg):
    """How far out its thigh is, when it goes where at rest it does not: its side is never in the plane of that of the body."""
    return 0.04 if leg.top[0] > 0 else -0.04


def _shares(leg):
    """How much of a step its hip makes, at least and at most: no more than it takes, so that a leg that reaches is straight."""
    most = glides(leg)
    return max(0.06, most - 0.24), max(most, min(1.0, 0.1 + 1.3 * most))


def short(leg, hangs, ankle, sole, straight=NEVER_STRAIGHT):
    """By how much its hip is too high for its foot to be at `ankle`."""
    far = _shares(leg)[1] * (ankle[2] - leg.ankle[2])
    hip = (hangs @ np.append(leg.hangs_at + np.array((0.0, 0.0, far)), 1.0))[:3]
    aside = hip - ankle
    reaches = math.sqrt(max((straight * leg.long) ** 2 - aside[0] ** 2 - aside[2] ** 2, 0.0))
    return max(0.0, float(aside[1] - reaches))


def _tight(leg, hangs, ankle, slid):
    """Whether its foot is too near its hip for the leg to fold that much."""
    far = np.linalg.norm((np.linalg.inv(hangs) @ np.append(ankle, 1.0))[:3] - leg.hangs_at - slid)
    a, b = np.linalg.norm(leg.knee - leg.top), np.linalg.norm(leg.ankle - leg.knee)
    return far < abs(a - b) + 0.05 * (a + b)


def folded(leg, hangs, ankle, sole, over=0.03, straight=NEVER_STRAIGHT):
    """`reach` of a leg whose hip glides with its foot, farther when the step is too long for it, and goes up into the body rather than its knee into
    the ground: with how far its hip went."""
    far = ankle[2] - leg.ankle[2]
    least, most = _shares(leg)
    solved = lambda up, share: reach(leg, hangs, ankle, sole, straight, slid=np.array((beside(leg), up, share * far)))
    share = least + (most - least) * _least(lambda u: solved(0.0, least + (most - least) * u)[1] <= 1e-6)
    clear = lambda up: not _tight(leg, hangs, ankle, np.array((beside(leg), up, share * far))) and knee(leg, hangs, solved(up, share)[0], np.array((beside(leg), up, share * far))) >= over
    most = 2.5 * leg.long
    up = most * _least(lambda u: clear(most * u))
    turned, missed = solved(up, share)
    if missed > 1e-6:
        # What is left comes down out of the body, by a hair: a foot is where it must be.
        most = missed + 0.5 * leg.long
        up -= most * _least(lambda u: solved(up - most * u, share)[1] <= 1e-6)
        turned, missed = solved(up, share)
    return turned, missed, np.array((beside(leg), up, share * far))


def carried(turned, leg, most):
    """The turn of a thigh that has a bone of its own, a frog's: it goes down with the leg by `most` degrees, and no more."""
    r = turned[leg.bones()[0]]
    down = -math.degrees(math.atan2(r[2][1], r[1][1]))
    down = (down + 90) % 360 - 90
    # Back to none by three quarters of a turn, where the angle begins again.
    return turn(max(0.0, min(down - most, 270.0 - down)))


def above(leg, ankle, sole, over=0.02):
    """`ankle`, or as much higher as it takes for nothing of a foot turned as `sole` to be in the ground."""
    low = float((leg.hoof @ sole[1]).min() + ankle[1])
    return np.asarray(ankle, float) + np.array((0.0, max(0.0, over - low), 0.0))


def within(leg, hangs, ankle):
    """`ankle`, or as much nearer to its hip as it takes for the leg to go there: a foot thrown farther than its leg is long."""
    far = _shares(leg)[1] * (ankle[2] - leg.ankle[2])
    hip = (hangs @ np.append(leg.hangs_at + np.array((0.0, 0.0, far)), 1.0))[:3]
    way = ankle - hip
    return hip + way * min(1.0, 0.97 * leg.long / max(float(np.linalg.norm(way)), 1e-9))


def prepared(rig):
    """The legs of `rig`, each knowing where it hangs."""
    for leg in rig.legs:
        leg.hangs_at = leg.top - rig.joint[leg.parent]
    return rig.legs
