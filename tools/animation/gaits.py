"""The order of the feet: when each lands, and for how much of the stride it stays down.

Walks are in lateral sequence, a hind foot then the fore foot of its side, a quarter of a stride apart; a trot is by diagonals; gallops have a
moment with no foot on the ground. Shares of the stride after Hildebrand, and after measures of horses and dogs."""
import math
import re
from dataclasses import dataclass, replace
from pathlib import Path

PACKS = Path(__file__).resolve().parents[2] / "content"


@dataclass(frozen=True)
class Gait:
    name: str
    lands: dict            # (back, side) -> when, 0 to 1
    duty: float            # the share of the stride a foot is down
    springs: bool          # lowest as its feet hold it, as a ball; else highest, as an upturned pendulum
    lift: float = 0.14     # how high a foot is taken, of the length of its leg
    swings: float = 27.0   # how far a leg goes each way, at most, in degrees


def _by(hr, hl, fr, fl):
    return {(True, "r"): hr, (True, "l"): hl, (False, "r"): fr, (False, "l"): fl}


WALK = Gait("walk", _by(0.0, 0.5, 0.25, 0.75), 0.62, False, 0.09, 25)
AMBLE = replace(WALK, name="amble", lands=_by(0.0, 0.5, 0.2, 0.7), duty=0.56, lift=0.11, swings=26)
TROT = Gait("trot", _by(0.0, 0.5, 0.5, 0.0), 0.44, True, 0.14, 25)
CANTER = Gait("canter", _by(0.28, 0.0, 0.52, 0.28), 0.38, True, 0.18, 27)
# The one of horses: both hind feet, then both fore feet on the same leading side; and that of dogs and cats, who change sides.
GALLOP = Gait("gallop", _by(0.13, 0.0, 0.53, 0.38), 0.27, True, 0.24, 31)
ROTARY = Gait("rotary", _by(0.0, 0.11, 0.56, 0.45), 0.25, True, 0.24, 33)
BOUND = Gait("bound", _by(0.0, 0.03, 0.56, 0.49), 0.24, True, 0.28, 36)
STRIDE = Gait("stride", {(False, "r"): 0.0, (False, "l"): 0.5}, 0.60, False, 0.20, 27)   # of two legs
DASH = replace(STRIDE, name="dash", duty=0.40, springs=True, lift=0.34, swings=34)
HOP = Gait("hop", {(False, "r"): 0.0, (False, "l"): 0.0}, 0.34, True, 0.36, 32)
LEAP = replace(HOP, name="leap", duty=0.28, lift=0.42, swings=36)


def speeds(name):
    """How fast its body walks and runs, in blocks a second, as its file in `bodies/` says."""
    name = {"sheep_shorn": "sheep", "ram_shorn": "sheep", "ram": "sheep", "bull": "cow", "rooster": "hen", "ibex_doe": "ibex", "moose_cow": "moose",
            "pack_donkey": "donkey"}.get(name, name)
    for path in sorted(PACKS.glob(f"*/bodies/{name}.ron")):
        said = re.search(r"walk:\s*\(([^)]*)\)", path.read_text(encoding="utf-8"))
        if said:
            walk = float(re.search(r"speed:\s*([\d.]+)", said[1])[1])
            run = re.search(r"sprint:\s*([\d.]+)", said[1])
            return walk, walk * float(run[1] if run else 1.0)
    return 1.3, 3.4


def paced(gait, long, speed, runs, hurried=1.0, glides=0.0):
    """(the gait, its stride in units): as long as the legs allow, for the feet to fall as often as those of an animal of this size do. `long`: of a leg,
    in units; `hurried`: how much more often than others of its size; `glides`: how much of a step its hips
    make."""
    tall = long / 16
    often = hurried * (2.2 * tall ** -0.2 if runs else 1.05 * tall ** -0.5)
    wanted = 16 * speed / often
    reach = 2 * long * math.sin(math.radians(gait.swings)) / (1 - glides)
    if runs and gait.duty * wanted > reach:
        # It is longer in the air.
        gait = replace(gait, duty=max(0.72 * gait.duty, reach / wanted))
    return gait, min(wanted, reach / gait.duty)
