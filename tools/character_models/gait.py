"""Steps whose feet hold the ground (ADR 0074), for what no motion of `motions/` does: sneaking.

A foot that carries the body goes back under it at the ground's own speed, its sole flat on it; the clip
gives the angles that put it there. So a cycle goes one stride forward, whatever the speed it is played
at, and the game moves it on by the distance travelled. Units: texels, degrees; `p` is the share of the
cycle done, the right foot landing at 0 and the left one half a cycle later.
"""
import math
from dataclasses import dataclass, field

THIGH = 5.5  # hip to knee, `BONES` in blocky.py
SHIN = 3.5   # knee to ankle
ANKLE = 2.0  # ankle to sole
HIP = THIGH + SHIN + ANKLE


@dataclass
class Gait:
    reach: float    # how far a foot goes on the ground, half in front of `middle`, half behind
    carries: float  # share of the cycle a foot is on the ground
    lift: float     # the most a foot is raised on its way forward
    crouch: float   # the hips' height, on bent legs
    upper: object = field(repr=False, default=None)  # p -> what the trunk, the head and the arms do
    middle: float = 0.0  # what a foot goes back and forth around, in front of the hips

    @property
    def stride(self):
        """Texels travelled in a cycle."""
        return 2 * self.reach / self.carries

    def hips(self, p):
        return self.crouch + 0.12 * math.cos(4 * math.pi * (p - self.carries / 2))

    def foot(self, p):
        """(in front of the hip, above the ground, how far its toes hang) of the foot landing at 0."""
        p %= 1
        if p <= self.carries:
            return self.middle + self.reach - self.stride * p, 0.0, 0.0
        away = 1 - self.carries
        t = (p - self.carries) / away
        # From where it left to where it lands, nearly still at both ends (Hermite): a foot thrown past
        # them would snap its knee straight.
        slope = -0.25 * self.stride * away
        z = (-self.reach * (2 * t**3 - 3 * t**2 + 1) + slope * (t**3 - 2 * t**2 + t)
             + self.reach * (3 * t**2 - 2 * t**3) + slope * (t**3 - t**2))
        up = math.sin(math.pi * t ** 0.8)
        return self.middle + z, self.lift * up ** 1.5, 22 * up ** 1.5 * (1 - t)

    def leg(self, p, hips):
        """(hip, knee, ankle) angles that put the foot there: the knee never bends forward."""
        z, up, hangs = self.foot(p)
        # Hanging toes would go through the ground: the ankle is higher by as much.
        y = hips - up - ANKLE - 2 * math.sin(math.radians(hangs))
        d = min(math.hypot(z, y), THIGH + SHIN - 1e-6)
        thigh = math.atan2(z, y) + math.acos((d * d + THIGH**2 - SHIN**2) / (2 * d * THIGH))
        knee = math.acos((THIGH**2 + SHIN**2 - d * d) / (2 * THIGH * SHIN)) - math.pi
        thigh, knee = math.degrees(thigh), math.degrees(knee)
        return thigh, knee, -thigh - knee - hangs

    def sole(self, p):
        """(in front of the hip, above the ground) where the angles put the foot's middle."""
        hips = self.hips(p)
        thigh, knee, foot = (math.radians(a) for a in self.leg(p, hips))
        shin, sole = thigh + knee, thigh + knee + foot
        return (THIGH * math.sin(thigh) + SHIN * math.sin(shin) + ANKLE * math.sin(sole),
                hips - THIGH * math.cos(thigh) - SHIN * math.cos(shin) - ANKLE * math.cos(sole))

    def legs(self, at, hips):
        frame = {"root": {"position": (0, hips - HIP, 0)}}
        for side, p in (("r", at), ("l", at + 0.5)):
            for bone, angle in zip(("leg", "shin", "foot"), self.leg(p, hips)):
                frame[f"{bone}_{side}"] = {"rotation": (angle, 0, 0)}
        return frame

    def pose(self, p):
        return {**self.upper(p), **self.legs(p, self.hips(p))}

    def check(self, name):
        """On the ground the sole keeps to it and to its speed, and no joint jumps."""
        before = None
        for k in range(401):
            p = k / 400
            z, y = self.sole(p)
            if p <= self.carries:
                assert abs(z - self.foot(p)[0]) < 0.05, f"{name}: a leg too short at {p:.2f}: {z:.2f}"
                assert abs(y) < 0.05, f"{name}: a foot {y:.2f} above the ground at {p:.2f}"
            assert y > -0.05, f"{name}: a foot {y:.2f} above the ground at {p:.2f}"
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
        turn = (-lean / 2, -twist * s / 2, roll / 2 * math.sin(2 * math.pi * p))  # each half of the back
        return {"body": {"rotation": turn}, "chest": {"rotation": turn},
                "head": {"rotation": (lean + head_up, twist * s, -0.8 * roll * math.sin(2 * math.pi * p))},
                "arm_r": {"rotation": (lean / 2 - arm * s, 0, out + 3 * back(-s))},
                "arm_l": {"rotation": (lean / 2 + arm * s, 0, -out - 3 * back(s))},
                "forearm_r": {"rotation": (elbow + elbow_swing * back(-s), 0, 0)},
                "forearm_l": {"rotation": (elbow + elbow_swing * back(s), 0, 0)}}
    return at


GAITS = {
    "sneak": Gait(3.4, 0.625, 1.0, 9.3, upper(20, 4, 1, 16, 24, 8, 4, -5), middle=1.4),
}


def cycle(name):
    """(length, tracks) of a gait. Its length means nothing, the game going on with the distance; but each
    key falls on a sample of the game's (240 a second, `RATE` in `animation/clips.rs`), and one on each
    landing and leaving: between two of them the game goes straight."""
    steps = 24
    gait = GAITS[name]
    assert abs(gait.carries * steps % 1) < 1e-9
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
        hips = 9.3 - 0.12 * breath
        frame = {"root": {"position": (0, hips - HIP, 0)}}
        for side, z in (("r", 3.0), ("l", 0.6)):
            angles = Gait(0.0, 1.0, 0, hips, middle=z).leg(0, hips)
            for bone, angle in zip(("leg", "shin", "foot"), angles):
                frame[f"{bone}_{side}"] = {"rotation": (angle, 0, 0)}
        lean = 20 - 1.2 * breath
        frame.update({"body": {"rotation": (-lean / 2, 0, 0)}, "chest": {"rotation": (-lean / 2, 0, 0)},
                      "head": {"rotation": (lean - 5, 0, 0)},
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
            print(f"  {k / 12:.2f} hips {hips:5.2f} sole %5.2f %5.2f  hip %6.1f knee %6.1f ankle %6.1f"
                  % (*gait.sole(k / 12), *gait.leg(k / 12, hips)))
