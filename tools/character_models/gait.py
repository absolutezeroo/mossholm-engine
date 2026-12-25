"""Walk cycles whose feet hold the ground (ADR 0074).

A foot that carries the body goes back under it at the ground's own speed, its sole on the ground;
the clip gives the angles that put it there. So a cycle goes one stride forward, whatever the speed
it is played at, and the game moves it on by the distance travelled. Units: texels, degrees; `p` is
the share of the cycle done, the right foot landing at 0 and the left one half a cycle later.
"""
import math
from dataclasses import dataclass, field

THIGH = 5.5  # hip to knee, `BONES` in blocky.py
SHIN = 5.5   # knee to sole
HIP = THIGH + SHIN
SOLE = 2.0   # half the foot, front to back


@dataclass
class Gait:
    reach: float    # how far a foot goes on the ground, half in front of `middle`, half behind
    carries: float  # share of the cycle a foot is on the ground
    lift: float     # the most a foot is raised on its way forward
    upper: object = field(repr=False)  # p -> what the body, the head and the arms do
    hop: float = 0.0        # how much the hips rise between two feet
    crouch: float = None    # the hips' height on bent legs; None: the leg that carries is straight
    middle: float = 0.0     # what a foot goes back and forth around, in front of the hips

    @property
    def stride(self):
        """Texels travelled in a cycle."""
        return 2 * self.reach / self.carries

    def hips(self, p):
        """The hips' height, the same for both feet. A sole is rigid, on a leg without an ankle: a
        straight leg rolls over its two edges, which keeps the hips nearly level."""
        if self.crouch is not None:
            return self.crouch + 0.12 * math.cos(4 * math.pi * (p - self.carries / 2))
        step = p % 0.5
        z = max(self.foot(step)[0], -self.reach) if step <= self.carries else self.reach
        lean = math.asin(z / HIP)
        height = HIP * math.cos(lean) + SOLE * abs(math.sin(lean))
        if step > self.carries:
            height += self.hop * math.sin(math.pi * (step - self.carries) / (0.5 - self.carries))
        return height

    def foot(self, p):
        """(in front of the hip, above the ground) of the foot landing at 0."""
        p %= 1
        if p <= self.carries:
            return self.middle + self.reach - self.stride * p, 0.0
        away = 1 - self.carries
        t = (p - self.carries) / away
        # From where it left to where it lands, nearly still at both ends (Hermite): a foot thrown past
        # them would snap its knee straight.
        slope = -0.25 * self.stride * away
        z = (-self.reach * (2 * t**3 - 3 * t**2 + 1) + slope * (t**3 - 2 * t**2 + t)
             + self.reach * (3 * t**2 - 2 * t**3) + slope * (t**3 - t**2))
        return self.middle + z, self.lift * math.sin(math.pi * t ** 0.8) ** 1.5

    def leg(self, p, hips):
        """(hip, knee) angles that put the foot there: the knee never bends forward."""
        z, up = self.foot(p)
        straight = self.crouch is None
        # The sole's lowest edge touches, not its middle: on a straight leg it tilts as the leg.
        tilt = math.asin(max(-1.0, min(1.0, z / HIP))) if straight else 0.0
        for _ in range(1 if straight else 60):
            y = hips - up - SOLE * abs(math.sin(tilt))
            d = min(math.hypot(z, y), HIP - 1e-6)
            bend = math.acos((d * d + THIGH**2 - SHIN**2) / (2 * d * THIGH))
            thigh = math.atan2(z, y) + bend
            knee = math.acos((THIGH**2 + SHIN**2 - d * d) / (2 * THIGH * SHIN)) - math.pi
            tilt = 0.5 * tilt + 0.5 * (thigh + knee)
        return math.degrees(thigh), math.degrees(knee)

    def sole(self, p):
        """(in front of the hip, above the ground at its lowest) where the angles put the foot."""
        hips = self.hips(p)
        thigh, knee = (math.radians(a) for a in self.leg(p, hips))
        shin = thigh + knee
        return (THIGH * math.sin(thigh) + SHIN * math.sin(shin),
                hips - THIGH * math.cos(thigh) - SHIN * math.cos(shin) - SOLE * abs(math.sin(shin)))

    def pose(self, p):
        hips = self.hips(p)
        frame = self.upper(p)
        frame["root"] = {"position": (0, hips - HIP, 0)}
        for side, at in (("r", p), ("l", p + 0.5)):
            thigh, knee = self.leg(at, hips)
            frame[f"leg_{side}"] = {"rotation": (thigh, 0, 0)}
            frame[f"shin_{side}"] = {"rotation": (knee, 0, 0)}
        return frame

    def check(self, name):
        """On the ground the sole keeps to it and to its speed; on its way forward it clears it, and
        no joint jumps."""
        before = None
        for k in range(401):
            p = k / 400
            z, y = self.sole(p)
            if p <= self.carries:
                assert abs(z - self.foot(p)[0]) < 0.15, f"{name}: a leg too short at {p:.2f}: {z:.2f}"
                assert abs(y) < 0.3, f"{name}: a foot {y:.2f} above the ground at {p:.2f}"
            assert y > -0.3, f"{name}: a foot {y:.2f} above the ground at {p:.2f}"
            now = self.leg(p, self.hips(p))
            if before:
                assert max(abs(a - b) for a, b in zip(now, before)) < 7, f"{name}: a leg jumps at {p:.3f}"
            before = now


def upper(lean, twist, roll, arm, elbow, elbow_swing, out, head_up):
    """The body leaning by `lean`, its shoulders turning against the hips, an arm forward with the
    leg of the other side."""
    def at(p):
        s = math.cos(2 * math.pi * (p - 0.03))  # the right leg in front
        back = lambda v: max(0.0, v)
        return {"body": {"rotation": (-lean, -twist * s, roll * math.sin(2 * math.pi * p))},
                "head": {"rotation": (lean + head_up, twist * s, -0.8 * roll * math.sin(2 * math.pi * p))},
                "arm_r": {"rotation": (lean / 2 - arm * s, 0, out + 3 * back(-s))},
                "arm_l": {"rotation": (lean / 2 + arm * s, 0, -out - 3 * back(s))},
                "forearm_r": {"rotation": (elbow + elbow_swing * back(-s), 0, 0)},
                "forearm_l": {"rotation": (elbow + elbow_swing * back(s), 0, 0)}}
    return at


GAITS = {
    "walk": Gait(5.6, 0.35, 1.7, upper(3, 6, 1.5, 32, 14, 20, 3, 0), hop=0.25),
    "run": Gait(6.0, 0.25, 3.2, upper(13, 9, 1, 50, 72, 14, 6, -1), hop=0.35),
    "sneak": Gait(3.5, 0.625, 1.0, upper(20, 4, 1, 16, 24, 8, 4, -5), crouch=9.7, middle=1.6),
}


def cycle(name):
    """(length, tracks) of a gait. Its length means nothing, the game going on with the distance;
    but each key falls on a sample of the game's (240 a second, `RATE` in `animation/clips.rs`), and
    one on each landing and leaving: between two of them the game goes straight."""
    steps = {"walk": 20, "run": 24, "sneak": 24}[name]
    assert abs(GAITS[name].carries * steps % 1) < 1e-9 and steps % 2 == 0
    gait = GAITS[name]
    gait.check(name)
    length = 0.5
    assert length * 240 / steps % 1 == 0
    tracks = {}
    for k in range(steps + 1):
        for bone, chans in gait.pose((k % steps) / steps).items():
            for chan, value in chans.items():
                tracks.setdefault(bone, {}).setdefault(chan, []).append((round(k * length / steps, 5), value))
    return length, tracks


def crouched():
    """Sneaking and standing still, breathing: one foot a little in front of the other."""
    def at(breath):
        hips = 9.7 - 0.12 * breath
        frame = {"root": {"position": (0, hips - HIP, 0)}}
        for side, z in (("r", 3.6), ("l", 1.4)):
            thigh, knee = Gait(0.0, 1.0, 0, None, crouch=hips, middle=z).leg(0, hips)
            frame[f"leg_{side}"] = {"rotation": (thigh, 0, 0)}
            frame[f"shin_{side}"] = {"rotation": (knee, 0, 0)}
        lean = 20 - 1.2 * breath
        frame.update({"body": {"rotation": (-lean, 0, 0)}, "head": {"rotation": (lean - 5, 0, 0)},
                      "arm_r": {"rotation": (12, 0, 5 + breath)}, "arm_l": {"rotation": (12, 0, -5 - breath)},
                      "forearm_r": {"rotation": (26, 0, 0)}, "forearm_l": {"rotation": (26, 0, 0)}})
        return frame
    return [(0.0, at(0)), (1.1, at(1)), (1.6, at(0.8)), (2.5, at(0))]


if __name__ == "__main__":
    for name, gait in GAITS.items():
        gait.check(name)
        print(f"{name}: {gait.stride / 16:.3f} blocks a cycle")
        for k in range(12):
            hips = gait.hips(k / 12)
            print(f"  {k / 12:.2f} hips {hips:5.2f} sole %5.2f %4.2f  hip %6.1f knee %6.1f" % (*gait.sole(k / 12), *gait.leg(k / 12, hips)))
