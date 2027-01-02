"""What a kind does: its gaits and how it carries itself (`manner`), how it stands, and the small things it does by itself now and then
(`fidgets`), each a clip of its own that the game plays at times of its own (`fidgets` of a look), so that no two of a herd do them
together."""
import math
from dataclasses import dataclass, replace

import numpy as np

from . import breathing, curves, foot_ik, foot_lock, gaits, leaps
from .body_motion import Style
from .skeleton import turn


@dataclass(frozen=True)
class Manner:
    """How a kind goes."""
    walk: gaits.Gait = gaits.WALK
    run: gaits.Gait = gaits.GALLOP
    walks: Style = Style()
    runs: Style = Style(bounce=0.9, sway=0.1, roll=0.8, yaw=0.0, flex=5.0, nod=5.0, head=6.0, leap=0.9)
    hurried: float = 1.0      # its steps beside those of others of its size
    rushed: float = 1.0       # the same as it runs
    does: tuple = ()          # of `FIDGETS`, beside those that all do
    tail: float = -6.0        # how it carries its tail as it runs
    leap: leaps.Leap = None   # how it goes up the steps of the land; `None`: as it stands
    flows: bool = False       # what was written as a few poses goes through them by a curve, not by straight lines


_heavy = Style(bounce=0.55, sway=0.75, roll=2.6, yaw=4.0, nod=5.5)
_lumber = Style(bounce=1.0, sway=0.3, roll=1.6, flex=4.0, nod=7.0, leap=0.3)
_light = Style(bounce=0.45, sway=0.2, roll=0.9, yaw=2.6, nod=3.0, head=3.0)
_bounds = Style(bounce=1.3, sway=0.05, roll=0.4, flex=8.0, nod=5.0, head=9.0, leap=2.6)
_supple = Style(bounce=1.0, sway=0.05, roll=0.6, flex=12.0, nod=4.0, head=-3.0, leap=0.7, sink=0.03)
_trots = Style(bounce=0.55, sway=0.1, roll=0.8, yaw=3.0, nod=1.8)
_low = Style(bounce=0.45, sway=0.45, roll=2.0, yaw=4.5, nod=3.0, sink=0.02)
_hops = Style(bounce=1.4, sway=0.0, roll=0.0, flex=15.0, nod=4.0, leap=2.4, sink=0.05)
_struts = Style(bounce=0.35, sway=0.35, roll=2.4, nod=0.0)

HERD = Manner(walks=_heavy, run=gaits.CANTER, runs=_lumber, does=("swish", "shake", "sniff", "shift"), tail=-22)
DOG = Manner(walk=gaits.TROT, run=gaits.ROTARY, walks=_trots, runs=_supple, does=("sniff", "look", "stretch"), tail=-10)
CAT = Manner(walk=gaits.WALK, run=gaits.ROTARY, walks=replace(_light, sink=0.03, yaw=4.5, head=-3.0), runs=replace(_supple, flex=14.0), does=("look", "stretch", "sniff"))
DEER = Manner(walks=_light, run=gaits.GALLOP, runs=_bounds, does=("alert", "sniff", "shake", "paw"), tail=-34)
HORSE = Manner(walks=replace(_heavy, sway=0.35, roll=1.6, nod=6.5), runs=Style(bounce=0.9, sway=0.05, roll=0.8, flex=5.0, nod=7.0, head=6.0, leap=0.9),
               does=("swish", "shake", "paw", "shift", "sniff"), tail=-30)
FLOCK = Manner(walk=gaits.AMBLE, walks=replace(_light, bounce=0.5, roll=1.4), run=gaits.GALLOP, runs=replace(_bounds, leap=1.1, flex=5.0), hurried=1.3, rushed=1.12,
               does=("shake", "sniff", "look"), tail=-10)
BEAR = Manner(walks=replace(_heavy, sway=1.0, roll=3.2, yaw=5.5, head=-4.0), run=gaits.ROTARY, runs=replace(_lumber, flex=8.0), does=("sniff", "look", "shake"))
BOAR = Manner(walk=gaits.TROT, walks=replace(_trots, sink=0.03, head=-5.0, bounce=0.4), run=gaits.GALLOP, runs=replace(_lumber, bounce=0.7, head=-10.0, sink=0.05, nod=5.0),
              hurried=0.95, rushed=1.1, does=("sniff", "shake", "swish"), tail=-26)
SMALL = Manner(walk=gaits.AMBLE, walks=_low, run=gaits.BOUND, runs=replace(_hops, flex=10.0, leap=1.2), does=("sniff", "look"))
WADDLE = Manner(walk=gaits.WALK, walks=replace(_low, sway=1.0, roll=4.0, yaw=6.0), run=gaits.TROT, runs=replace(_trots, roll=3.0, bounce=0.6), does=("sniff", "look", "shake"))
HOPPER = Manner(walk=replace(gaits.BOUND, name="hop", duty=0.34, swings=36), walks=replace(_hops, leap=1.1, flex=10.0), run=gaits.BOUND, runs=_hops, does=("sniff", "alert"))
BIRD = Manner(walk=gaits.STRIDE, walks=_struts, run=gaits.DASH, runs=replace(_struts, bounce=0.6, leap=0.6, head=-8.0), does=("look", "preen", "scratch"))
LITTLE_BIRD = Manner(walk=gaits.HOP, walks=Style(bounce=0.9, nod=0.0, leap=1.6), run=gaits.LEAP, runs=Style(bounce=1.1, nod=0.0, leap=2.4), does=("look", "preen"))

MANNERS = {
    "fox": replace(DOG, hurried=1.05), "arctic_fox": DOG, "bramblehound": replace(DOG, runs=replace(_supple, flex=8.0, bounce=1.2)),
    "lynx": CAT, "cow": HERD, "bull": replace(HERD, walks=replace(_heavy, sway=0.95, roll=3.2, head=-4.0), does=("swish", "shake", "paw", "shift")),
    "moose": replace(DEER, run=gaits.TROT, runs=replace(_trots, bounce=1.1, leap=0.8, nod=3.0, head=4.0), walks=replace(_light, bounce=0.6), does=("shake", "sniff", "shift")),
    "doe": DEER, "roe": DEER, "roebuck": DEER, "reindeer": replace(DEER, run=gaits.TROT, runs=replace(_trots, bounce=1.0, leap=1.0)),
    "elder": replace(DEER, walks=replace(_heavy, sway=0.6, roll=1.6), run=gaits.CANTER, runs=replace(_lumber, leap=0.6), does=("shake", "shift")),
    "horse": HORSE, "donkey": replace(HORSE, hurried=1.08), "pack_donkey": replace(HORSE, hurried=1.08, runs=replace(HORSE.runs, leap=0.4)),
    "sheep": FLOCK, "ram": replace(FLOCK, does=("shake", "paw", "sniff")), "sheep_shorn": FLOCK, "ram_shorn": replace(FLOCK, does=("shake", "paw", "sniff")),
    "goat": FLOCK, "ibex": FLOCK, "ibex_doe": FLOCK, "pig": replace(BOAR, walk=gaits.AMBLE, walks=replace(_low, sway=0.6)), "boar": BOAR,
    "polar_bear": BEAR, "stonehide": replace(BEAR, run=gaits.TROT, runs=replace(_lumber, flex=0.0, leap=0.0), does=("sniff", "shake")),
    "thornback": replace(WADDLE, run=gaits.TROT), "badger": WADDLE, "hedgehog": WADDLE, "beaver": replace(WADDLE, run=gaits.BOUND, runs=replace(_hops, flex=6.0, leap=0.5)),
    "raccoon": replace(SMALL, run=gaits.BOUND), "marmot": SMALL, "rat": SMALL, "mouse": SMALL, "otter": replace(SMALL, runs=replace(_hops, flex=16.0)),
    "squirrel": HOPPER, "rabbit": HOPPER, "salamander": Manner(walk=replace(gaits.TROT, lift=0.3, swings=34), walks=replace(_low, yaw=14.0, nod=0.0), run=gaits.TROT,
                                                                  runs=replace(_trots, yaw=16.0), does=("look",)),
    "songbird": LITTLE_BIRD, "woodpecker": LITTLE_BIRD, "crow": BIRD, "gull": BIRD, "rooster": replace(BIRD, does=("look", "scratch", "preen")),
    "duck": replace(BIRD, walks=replace(_struts, sway=0.9, roll=6.0), does=("look", "preen")), "heron": replace(BIRD, hurried=0.8, does=("look", "preen")),
    "eagle": replace(BIRD, walks=replace(_struts, sway=0.7, roll=5.0), does=("look", "preen")), "owl": replace(BIRD, does=("look", "preen")),
}
YOUNG = {"wolf_pup": "wolf", "fox_cub": "fox", "arctic_fox_cub": "arctic_fox", "calf": "cow", "fawn": "doe", "roe_fawn": "roe", "foal": "horse", "donkey_foal": "donkey",
         "lamb": "sheep", "kid": "goat", "ibex_kid": "ibex", "piglet": "pig", "boarlet": "boar", "bear_cub": "bear", "polar_cub": "polar_bear", "lynx_kitten": "lynx",
         "raccoon_kit": "raccoon", "badger_cub": "badger", "marmot_pup": "marmot", "moose_calf": "moose", "moose_cow": "moose", "reindeer_calf": "reindeer", "kit": "rabbit",
         "snowy_owl": "owl"}
MANNERS["frog"] = replace(HOPPER, walk=replace(HOPPER.walk, lift=0.1), run=replace(HOPPER.walk, lift=0.1), walks=replace(_hops, leap=2.6, flex=0.0, sink=0.0, head=0.0), runs=replace(_hops, leap=3.6, flex=0.0, sink=0.0), hurried=0.62, rushed=0.95, does=())
YOUNG["chick"] = "hen"
GROWN = {"moose_cow", "snowy_owl"}


# Those that go as no other does.
MANNERS |= {
    # At a trot its back is a level line, its head no higher, and nothing of it is lost up and down; it runs with all its back.
    "wolf": replace(DOG, walk=gaits.TROTS, walks=Style(bounce=0.6, sway=0.15, roll=1.4, yaw=4.5, twist=3.5, arch=0.01, nod=1.2, head=-7.0, steady=0.95, gaze=0.7, gives=0.85, waves=4),
                    run=gaits.COURSE, runs=Style(bounce=0.8, sway=0.05, roll=0.8, flex=15.0, arch=0.4, nod=3.0, head=-8.0, leap=1.1, sink=0.02, steady=0.9, gaze=0.6, gives=0.85, thrown=1.0, waves=3),
                    hurried=0.95, rushed=1.0, tail=-16, leap=leaps.Leap(rears=18, trails=0.5), flows=True),
    # It picks up its feet and sets them down; as it runs it is thrown, and its antlers hardly know.
    "stag": replace(DEER, walk=gaits.STEPS, walks=Style(bounce=0.45, sway=0.2, roll=0.9, yaw=3.0, twist=2.0, arch=0.01, nod=3.5, head=2.0, steady=0.95, gaze=0.3, waves=4),
                    run=gaits.SPRINGS, runs=Style(bounce=0.55, sway=0.05, roll=0.4, flex=10.0, arch=0.35, nod=2.0, head=2.0, leap=2.8, steady=1.0, gaze=0.5, thrown=1.0, waves=2),
                    hurried=0.85, rushed=0.9, leap=leaps.Leap(rears=22, dives=9, tucks=0.62, trails=0.55, gives=0.16, bends=4), flows=True),
    # All its weight is on one side, then on the other, its head low and swung after it; slow to come down, slow to rise.
    "bear": replace(BEAR, walk=gaits.SIDES, walks=Style(bounce=0.8, sway=1.5, roll=4.5, yaw=7.0, twist=6.0, arch=0.01, nod=5.0, head=-12.0, steady=0.6, gives=0.7, waves=3),
                    run=gaits.LUMBERS, runs=Style(bounce=1.3, sway=0.25, roll=2.0, flex=12.0, arch=0.4, nod=8.0, head=-6.0, leap=0.5, sink=0.02, steady=0.6, gives=0.7, thrown=1.0, waves=2),
                    hurried=0.78, rushed=0.78, leap=leaps.Leap(rears=12, dives=5, tucks=0.34, trails=0.32, gives=0.3, bends=5, rolls=0.6), flows=True),
}
# Its feet are picked up and folded, and set down without a sound; its head, as before, stays behind and then is thrown forward.
MANNERS["hen"] = replace(BIRD, walk=replace(gaits.STRIDE, lift=0.23, throws=1.6, softly=0.5), walks=replace(_struts, bounce=0.45, sway=0.55, roll=3.6, waves=3),
                         run=replace(gaits.DASH, lift=0.34, throws=1.6, softly=0.2), runs=replace(_struts, bounce=0.7, sway=0.7, roll=5.0, leap=0.5, head=-8.0, waves=3, thrown=1.0), flows=True)
# When the walk of each begins, and how much later than in step with it its run does: where its feet slide the least as it sets off and as it goes from
# one to the other (measured over sixteen moments of each, `feel.passage`).
BEGINS = {"wolf": (0.06, 0.125), "stag": (0.0, 0.0), "bear": (0.25, 0.0), "hen": (0.0, 0.0)}
for _name, (_first, _later) in BEGINS.items():
    _walk = gaits.begun(MANNERS[_name].walk, _first)
    MANNERS[_name] = replace(MANNERS[_name], walk=_walk, run=gaits.begun(gaits.in_step(MANNERS[_name].run, _walk), _later))
# The motions on trial, by the animals' own names, and for the young of those: `tools/creature_models/studio.py` shows them beside those of the pack, and
# nothing installs them. One that is approved goes into `MANNERS`, and out of here.
_level = Style(bounce=0.55, sway=0.12, roll=1.0, yaw=4.0, twist=3.0, arch=0.01, nod=1.0, head=-5.0, steady=0.95, gaze=0.7, gives=0.9, waves=4)
_courses = Style(bounce=0.8, sway=0.05, roll=0.7, flex=15.0, arch=0.4, nod=2.5, head=-7.0, leap=1.2, sink=0.02, steady=0.9, gaze=0.6, gives=0.9, thrown=1.0, waves=3)
_plods = Style(bounce=0.55, sway=0.9, roll=3.0, yaw=4.5, twist=3.0, arch=0.01, nod=5.5, steady=0.5, gives=0.75, waves=3)
_heaves = Style(bounce=1.0, sway=0.2, roll=1.4, flex=6.0, arch=0.35, nod=6.0, leap=0.45, steady=0.5, gives=0.75, thrown=1.0, waves=2)
_picks = Style(bounce=0.45, sway=0.18, roll=0.8, yaw=3.0, twist=2.0, arch=0.01, nod=3.5, head=3.0, steady=0.9, gaze=0.45, waves=4)
_springs = Style(bounce=0.55, sway=0.05, roll=0.4, flex=10.0, arch=0.35, nod=2.0, head=5.0, leap=2.8, steady=1.0, gaze=0.5, thrown=1.0, waves=2)
_strides = Style(bounce=0.5, sway=0.3, roll=1.4, yaw=3.5, twist=2.5, arch=0.01, nod=6.0, steady=0.6, gives=0.9, waves=4)
_gallops = Style(bounce=0.8, sway=0.05, roll=0.7, flex=7.0, arch=0.35, nod=7.0, head=3.0, leap=1.1, steady=0.55, gives=0.9, thrown=1.0, waves=3)
_trips = Style(bounce=0.5, sway=0.2, roll=1.5, yaw=3.0, twist=2.0, arch=0.01, nod=2.5, head=2.0, steady=0.8, gaze=0.3, waves=4)
_scurries = Style(bounce=0.45, sway=0.35, roll=2.0, yaw=5.0, twist=3.0, arch=0.01, nod=1.5, sink=0.02, steady=0.8, gaze=0.4, waves=4)
_arches = Style(bounce=1.1, sway=0.0, roll=0.3, flex=13.0, arch=0.35, nod=3.0, leap=1.6, sink=0.03, steady=0.8, thrown=1.0, waves=3)
_waddles = Style(bounce=0.5, sway=1.1, roll=4.2, yaw=6.5, twist=4.5, arch=0.01, nod=2.5, sink=0.02, steady=0.6, gives=0.8, waves=3)
_steps = replace(_struts, bounce=0.45, sway=0.5, roll=3.2, waves=3)
_dashes = replace(_struts, bounce=0.7, sway=0.6, roll=4.5, leap=0.5, head=-8.0, waves=3, thrown=1.0)

_amble = replace(gaits.AMBLE, throws=2.0, softly=0.5)
_heavy_walk = replace(gaits.WALK, lift=0.12, throws=1.9, softly=0.4)
_gallop = replace(gaits.GALLOP, throws=2.8, softly=0.5)
_bound = replace(gaits.BOUND, throws=3.0, softly=0.4)
_foot = replace(gaits.STRIDE, lift=0.23, throws=1.6, softly=0.5)
_dash = replace(gaits.DASH, throws=1.6, softly=0.2)

_dog = dict(walk=gaits.TROTS, walks=_level, run=gaits.COURSE, runs=_courses, leap=leaps.Leap(rears=20, dives=8, tucks=0.5, trails=0.5, gives=0.18), flows=True)
_herd = dict(walk=_heavy_walk, walks=_plods, run=replace(gaits.CANTER, throws=2.2, softly=0.5), runs=_heaves,
             leap=leaps.Leap(rears=11, dives=5, tucks=0.36, trails=0.3, gives=0.26, bends=3, rolls=0.6), flows=True)
_deer = dict(walk=gaits.STEPS, walks=_picks, run=gaits.SPRINGS, runs=_springs, leap=leaps.Leap(rears=23, dives=9, tucks=0.62, trails=0.55, gives=0.16, bends=4), flows=True)
_horse = dict(walk=replace(gaits.WALK, lift=0.13, throws=2.0, softly=0.5), walks=_strides, run=_gallop, runs=_gallops,
              leap=leaps.Leap(rears=20, dives=8, tucks=0.6, trails=0.5, gives=0.18, bends=3), flows=True)
_flock = dict(walk=_amble, walks=_trips, run=_gallop, runs=replace(_springs, flex=7.0, leap=1.4, bounce=0.7, steady=0.8), leap=leaps.Leap(rears=18, dives=8, tucks=0.5, trails=0.42, gives=0.2, bends=4), flows=True)
_boar = dict(walk=gaits.TROTS, walks=replace(_trips, head=-5.0, sink=0.02, gaze=0.5), run=_gallop, runs=replace(_heaves, flex=8.0, head=-8.0, leap=0.6, waves=3),
             leap=leaps.Leap(rears=12, dives=6, tucks=0.35, trails=0.32, gives=0.24, bends=4, rolls=0.6), flows=True)
_small = dict(walk=_amble, walks=_scurries, run=_bound, runs=_arches, leap=leaps.Leap(rears=15, dives=6, tucks=0.34, trails=0.28, gives=0.16, bends=7, rolls=0.4), flows=True)
_waddle = dict(walk=replace(gaits.WALK, throws=1.8, softly=0.4), walks=_waddles, run=replace(gaits.TROT, throws=2.0, softly=0.4), runs=replace(_waddles, roll=2.6, yaw=5.0, sway=0.3, bounce=0.6),
               leap=leaps.Leap(rears=9, dives=4, tucks=0.28, trails=0.22, gives=0.24, bends=4, rolls=0.4), flows=True)
_hopper = dict(walk=replace(HOPPER.walk, throws=2.2, softly=0.5), walks=replace(_arches, leap=1.0, flex=10.0), run=_bound, runs=replace(_arches, flex=16.0, leap=2.6, bounce=1.3),
               leap=leaps.Leap(rears=24, dives=12, tucks=0.45, trails=0.6, gives=0.16, bends=9, rolls=0.5), flows=True)
_bird = dict(walk=_foot, walks=_steps, run=_dash, runs=_dashes, flows=True)
_little_bird = dict(walks=replace(LITTLE_BIRD.walks, thrown=1.0, waves=3), runs=replace(LITTLE_BIRD.runs, thrown=1.0, waves=3), flows=True)

_old = MANNERS
TRIED = {
    # A fox is light on its feet, and springs; a hound of brambles has more weight before than behind.
    "fox": replace(_old["fox"], **_dog), "arctic_fox": replace(_old["arctic_fox"], **_dog),
    "bramblehound": replace(_old["bramblehound"], **{**_dog, "walks": replace(_level, roll=2.0, sway=0.3, head=-9.0, gives=0.8), "runs": replace(_courses, flex=10.0, bounce=1.0, head=-9.0, waves=2)}),
    # Its feet are set down without a sound, its shoulders go up and down under a back that stays, and it lands deep.
    "lynx": replace(_old["lynx"], walk=replace(gaits.WALK, lift=0.13, throws=2.1, softly=0.9), walks=replace(_level, bounce=0.4, yaw=5.5, twist=4.5, roll=1.4, sink=0.03, head=-6.0, gaze=0.8),
                    run=gaits.COURSE, runs=replace(_courses, flex=17.0, leap=1.4), leap=leaps.Leap(rears=23, dives=10, tucks=0.5, trails=0.6, gives=0.28, bends=9), flows=True),
    "cow": replace(_old["cow"], **_herd),
    "bull": replace(_old["bull"], **{**_herd, "walks": replace(_plods, sway=1.1, roll=3.8, twist=4.0, head=-4.0, gives=0.7)}),
    "doe": replace(_old["doe"], **_deer), "roe": replace(_old["roe"], **{**_deer, "runs": replace(_springs, leap=3.2)}), "roebuck": replace(_old["roebuck"], **{**_deer, "runs": replace(_springs, leap=3.2)}),
    # It lifts its feet as out of snow, and goes off at a trot that hardly touches the ground.
    "moose": replace(_old["moose"], **{**_deer, "walk": replace(gaits.STEPS, lift=0.2), "walks": replace(_picks, bounce=0.55, sway=0.4, roll=1.6, nod=4.5, head=0.0, gives=0.85),
                                       "run": replace(gaits.TROTS, lift=0.24, duty=0.38), "runs": replace(_level, bounce=0.9, leap=1.2, roll=0.8, head=3.0, thrown=1.0),
                                       "leap": leaps.Leap(rears=15, dives=6, tucks=0.5, trails=0.42, gives=0.2, bends=3)}),
    "reindeer": replace(_old["reindeer"], **{**_deer, "run": replace(gaits.TROTS, duty=0.38), "runs": replace(_level, bounce=0.75, leap=0.7, roll=0.7, head=2.0, thrown=1.0)}),
    "elder": replace(_old["elder"], **{**_deer, "walks": replace(_picks, bounce=0.6, sway=0.6, roll=1.8, nod=4.0, head=0.0, steady=0.8, gives=0.75, waves=3), "run": replace(gaits.CANTER, throws=2.4, softly=0.5),
                                       "runs": replace(_heaves, flex=7.0, leap=0.8, steady=0.8), "leap": leaps.Leap(rears=14, dives=6, tucks=0.5, trails=0.42, gives=0.24, bends=3)}),
    "horse": replace(_old["horse"], **_horse), "donkey": replace(_old["donkey"], **{**_horse, "runs": replace(_gallops, flex=6.0, leap=0.8, nod=5.0)}),
    "pack_donkey": replace(_old["pack_donkey"], **{**_horse, "runs": replace(_gallops, flex=4.0, leap=0.4, nod=5.0, bounce=0.7)}),
    **{name: replace(_old[name], **_flock) for name in ("sheep", "ram", "sheep_shorn", "ram_shorn")},
    # At home where nothing is level: thrown higher, feet gathered under them.
    **{name: replace(_old[name], **{**_flock, "run": gaits.SPRINGS, "runs": replace(_springs, flex=8.0, leap=1.9), "leap": leaps.Leap(rears=24, dives=9, tucks=0.62, trails=0.5, gives=0.18, bends=5)})
       for name in ("goat", "ibex", "ibex_doe")},
    "pig": replace(_old["pig"], **{**_boar, "walk": _amble, "walks": replace(_trips, sway=0.5, roll=2.4, yaw=4.5, gaze=0.3)}), "boar": replace(_old["boar"], **_boar),
    # As a bear goes, on longer legs and with a longer neck that swings.
    "polar_bear": replace(MANNERS["bear"], walks=replace(MANNERS["bear"].walks, twist=7.0, head=-14.0, sway=1.3), runs=replace(MANNERS["bear"].runs, flex=9.0, sink=0.0), hurried=0.95, rushed=0.9),
    "stonehide": replace(_old["stonehide"], walk=_heavy_walk, walks=replace(_plods, sway=0.9, roll=3.0, bounce=0.7, gives=0.65), run=replace(gaits.TROT, throws=1.7, softly=0.3),
                         runs=replace(_waddles, sway=0.5, roll=3.0, bounce=1.0, gives=0.65, waves=2), leap=leaps.Leap(rears=8, dives=4, tucks=0.28, trails=0.22, gives=0.3, bends=0, rolls=0.5), flows=True),
    **{name: replace(_old[name], **_waddle) for name in ("badger", "hedgehog")},
    "thornback": replace(_old["thornback"], **{**_waddle, "run": gaits.TROT, "walks": replace(_waddles, sway=0.8, roll=3.4, yaw=5.0)}),
    "beaver": replace(_old["beaver"], **{**_waddle, "run": _bound, "runs": replace(_arches, flex=7.0, leap=0.6)}),
    **{name: replace(_old[name], **_small) for name in ("raccoon", "marmot", "rat")},
    # Its feet go no farther than it is long.
    "mouse": replace(_old["mouse"], **{**_small, "run": gaits.BOUND, "runs": replace(_arches, flex=8.0, leap=1.2, sink=0.0, waves=4)}),
    # All back.
    "otter": replace(_old["otter"], **{**_small, "runs": replace(_arches, flex=18.0, leap=1.3, sink=0.04)}),
    "squirrel": replace(_old["squirrel"], **_hopper), "rabbit": replace(_old["rabbit"], **_hopper),
    "salamander": replace(_old["salamander"], walks=replace(_old["salamander"].walks, waves=3), runs=replace(_old["salamander"].runs, waves=3),
                          leap=leaps.Leap(rears=6, dives=3, tucks=0.25, trails=0.25, gives=0.1, bends=0, rolls=0.4), flows=True),
    "frog": replace(_old["frog"], walks=replace(_old["frog"].walks, thrown=1.0, waves=3), runs=replace(_old["frog"].runs, thrown=1.0, waves=3),
                    leap=leaps.Leap(rears=18, dives=7, tucks=0.3, trails=0.55, gives=0.04, bends=0, rolls=0.0), flows=True),
    **{name: replace(_old[name], **_little_bird) for name in ("songbird", "woodpecker")},
    "crow": replace(_old["crow"], **{**_bird, "walks": replace(_steps, sway=0.8, roll=4.5)}), "gull": replace(_old["gull"], **_bird),
    # Every step of his is shown.
    "rooster": replace(_old["rooster"], **{**_bird, "walk": replace(_foot, lift=0.3, softly=0.7), "walks": replace(_steps, bounce=0.55, roll=3.0, head=3.0)}),
    "duck": replace(_old["duck"], **{**_bird, "walks": replace(_steps, sway=1.0, roll=7.0), "runs": replace(_dashes, sway=0.9, roll=7.0)}),
    "heron": replace(_old["heron"], **{**_bird, "walk": replace(_foot, lift=0.32, throws=2.0, softly=0.8), "walks": replace(_steps, bounce=0.35, sway=0.35, roll=1.8)}),
    "eagle": replace(_old["eagle"], **{**_bird, "walks": replace(_steps, sway=0.8, roll=5.5)}), "owl": replace(_old["owl"], **_bird),
}
# As `BEGINS`, for those: measured over eight moments of each, as they set off, run, walk again and stop.
TRIED_BEGINS = {"cow": (0, 0.875), "bull": (0, 0.875), "fox": (0.625, 0.125), "arctic_fox": (0, 0.5), "lynx": (0.875, 0.125), "doe": (0, 0.625),
                "roebuck": (0.5, 0.875), "moose": (0.25, 0.875), "elder": (0.5, 0.875), "horse": (0.25, 0), "donkey": (0, 0.875), "pack_donkey": (0, 0.875),
                "sheep": (0.125, 0), "ram": (0.125, 0), "sheep_shorn": (0.125, 0), "ram_shorn": (0.125, 0), "goat": (0.875, 0.25), "ibex": (0.625, 0),
                "ibex_doe": (0.875, 0.25), "pig": (0, 0.875), "boar": (0.625, 0.75), "polar_bear": (0.125, 0), "stonehide": (0.5, 0),
                "thornback": (0.375, 0.875), "badger": (0.75, 0.875), "hedgehog": (0.25, 0), "beaver": (0.5, 0.625), "raccoon": (0.875, 0.75),
                "rat": (0.625, 0.75), "mouse": (0.5, 0.625), "otter": (0.625, 0.25), "rabbit": (0, 0.875), "salamander": (0.375, 0), "frog": (0.125, 0.875),
                "crow": (0.125, 0), "gull": (0.125, 0), "rooster": (0.875, 0.875), "duck": (0.125, 0), "heron": (0.75, 0), "eagle": (0.125, 0),
                "owl": (0.5, 0), "songbird": (0.375, 0), "woodpecker": (0.375, 0.375)}
for _name, _how in TRIED.items():
    _first, _later = TRIED_BEGINS.get(_name, (0.0, 0.0))
    _walk = gaits.begun(_how.walk, _first)
    TRIED[_name] = replace(_how, walk=_walk, run=gaits.begun(gaits.in_step(_how.run, _walk), _later))


# Young ones on legs too short to be thrown as far as their elders are, and folded as high.
STUBBY = {"wolf_pup", "bear_cub", "polar_cub", "fox_cub", "arctic_fox_cub", "lynx_kitten", "piglet", "boarlet", "raccoon_kit", "badger_cub", "marmot_pup", "kit"}


def manner(name, kinds=MANNERS):
    """How the kind `name` goes; the young go as their elders, more lightly and with their heads higher. `None`: one whose legs are not of these."""
    if name in kinds:
        return kinds[name]
    elder = kinds.get(YOUNG.get(name))
    if elder is None or name in GROWN:
        return elder
    gay = lambda s: replace(s, bounce=1.35 * s.bounce, leap=1.3 * s.leap + 0.2, head=s.head + 4.0, sway=0.6 * s.sway)
    # They play what their elders play, by the same look: they have to have the clips of a leap.
    leap, short = elder.leap, name in STUBBY
    leap = leap and replace(leap, trails=(0.45 if short else 0.8) * leap.trails, tucks=(0.7 if short else 0.9) * leap.tucks, rolls=0.4 if short else min(0.7, leap.rolls))
    return replace(elder, walks=gay(elder.walks), runs=gay(elder.runs), hurried=1.1 * elder.hurried, leap=leap)


def of(beast):
    """How this animal goes: as its kind does, or, when it is `tried`, as is on trial for it."""
    name = getattr(beast, "goes", None) or beast.name
    return manner(name, {**MANNERS, **TRIED}) if getattr(beast, "tried", False) else manner(name)


# ------------------------------------------------------------------ standing
def keyed(length, *said):
    """Keys back to nothing at both ends."""
    zero = (0.0, 0.0, 0.0)
    return [(0.0, zero), *[(t, tuple(v) if isinstance(v, (tuple, list)) else (v, 0.0, 0.0)) for t, v in said], (length, zero)]


def eased(keys, t):
    """Between keys, from rest to rest."""
    for (a, v), (b, w) in zip(keys, keys[1:]):
        if t <= b:
            s = foot_lock.smooth((t - a) / max(b - a, 1e-9))
            return tuple(p + (q - p) * s for p, q in zip(v, w))
    return keys[-1][1]


def moments(length, n, also=()):
    """`n` + 1 moments of a clip, and those of `also` in place of the nearest."""
    also = sorted({float(t) for t in also if 0 < t < length})
    near = 0.35 * length / n
    return sorted([t for t in (length * k / n for k in range(n + 1)) if t in (0.0, length) or all(abs(t - a) > near for a in also)] + also)


def standing(rig, length, moved, feet=None, n=None, free=(), also=()):
    """Tracks of a body moved over feet that stay where they are. `moved(t)`: {bone: (turn in degrees, how far)}; `feet(leg, t)`: another (ankle,
    sole) for a foot that leaves the ground, or `None`; the legs of `free` are left as they are; `also`: moments not to miss."""
    n = n or max(8, round(length * 20))
    tracks = {}
    legs = [leg for leg in foot_ik.prepared(rig) if f"{leg.name}_{leg.side}" not in free]
    for t in moments(length, n, also):
        said = moved(t)
        pose = {b: (turn(*r), p) for b, (r, p) in said.items()}
        for b, (r, p) in said.items():
            tracks.setdefault(b, {}).setdefault("rotation", []).append((round(t, 5), tuple(r)))
            if any(p) or "position" in tracks[b] or b == "body":
                tracks[b].setdefault("position", []).append((round(t, 5), tuple(p)))
        places = rig.places(pose)
        for leg in legs:
            ankle, sole = (feet(leg, t) if feet else None) or foot_lock.planted(leg)[:2]
            _, missed = foot_ik.reach(leg, places[leg.parent], ankle, sole, 0.99995)
            if missed > 0.05 * leg.long:
                # The body is too high for it to reach the ground: it leaves it, and hangs.
                up = foot_lock.smooth((missed / leg.long - 0.05) / 0.4)
                sole = turn(-35 * up)
                ankle = foot_ik.above(leg, ankle + np.array((0, up * (missed + 0.1 * leg.long), 0)), sole, 0.0)
            turned, _, slid = foot_ik.folded(leg, places[leg.parent], ankle, sole, straight=0.99995)
            tracks.setdefault(leg.bones()[0], {}).setdefault("position", []).append((round(t, 5), tuple(map(float, slid))))
            for b, r in turned.items():
                tracks.setdefault(b, {}).setdefault("matrix", []).append((round(t, 5), r))
    return tracks


def size_of(rig):
    return max(rig.legs[0].long, 1.0) / 10 if rig.legs else 0.5


def idle(rig, how):
    """It stands: it breathes, and its weight goes slowly from one side to the other."""
    size, breath = size_of(rig), breathing.each(rig.legs[0].long)
    count = max(2, min(round(8.0 / breath), int(9.4 / breath)))
    length = count * breath
    nod = "neck" if rig.has("neck") else "head"
    small = min(1.0, 0.5 + size / 2)

    def moved(t):
        full, u = breathing.chest(t / breath), 2 * math.pi * t / length
        weight = math.sin(u) + 0.35 * math.sin(2 * u + 1.0)
        out = {"body": ((-0.35 * full, 0, 0.35 * weight), (0.16 * size * weight, 0.05 * size * full - 0.03 * size, 0)),
               nod: ((0.9 * full + 1.2 * math.sin(u + 0.6), 2.0 * math.sin(u + 2.1) * small, 0), (0, 0, 0))}
        if nod == "neck":
            out["head"] = ((-0.8 * full, 1.5 * math.sin(u + 1.2), 0), (0, 0, 0))
        if rig.has("pelvis"):
            out["pelvis"] = ((0.25 * full, 0, 0.7 * weight), (0, 0, 0))
        if rig.has("tail"):
            out["tail"] = ((0.8 * full, 3.5 * math.sin(2 * u) + 2 * math.sin(3 * u + 1), 0), (0, 0, 0))
        return out
    return length, standing(rig, length, moved, n=round(length * 12))


# ------------------------------------------------------------------ now and then
@dataclass(frozen=True)
class Fidget:
    length: float
    tracks: dict
    every: tuple            # the least and the most seconds between two
    moving: bool = False    # over its steps too
    fade_ms: int = 250


def blink(rig):
    """Shut in a tenth of a second, and open again."""
    if not rig.beast.blinks:
        return None
    out = {b: {"position": [(0, (0, 0, 0)), (0.03, (0, 0, 0)), (0.05, at), (0.15, at), (0.18, (0, 0, 0)), (0.24, (0, 0, 0))]} for b, at in rig.beast.blinks.items()}
    return Fidget(0.24, out, (2.0, 7.0), True, 0)


def ear(rig, side):
    """One ear turned to a sound, and two flicks."""
    name, way = f"flap_{side}", 1 if side == "r" else -1
    if not rig.has(name):
        return None
    keys = keyed(0.9, (0.10, (6, -way * 26, -way * 8)), (0.34, (4, -way * 24, -way * 7)), (0.42, (16, way * 10, -way * 16)), (0.50, (0, -way * 8, 0)), (0.58, (13, way * 8, -way * 12)), (0.70, (0, 0, 0)))
    return Fidget(0.9, {name: {"rotation": keys}}, (5.0, 16.0) if side == "r" else (6.0, 19.0), True, 60)


def swish(rig, how, down):
    """Its tail after a fly: thrown to one side, then the other, its end late."""
    if not rig.has("tail"):
        return None
    n, ways = 1.8, ((0.22, -10, 30), (0.5, -14, -38), (0.82, -10, 30), (1.12, -5, -16), (1.4, -2, 6))
    out = {"tail": {"rotation": keyed(n, *[(t, (up, side, 0)) for t, up, side in ways])}}
    for k, bone in enumerate(b for b in ("tail_high", "tail_end") if rig.has(b)):
        out[bone] = {"rotation": keyed(n, *[(t + 0.08 * (k + 1), (0, side * 0.7, 0)) for t, _, side in ways])}
    return Fidget(n, out, (6.0, 22.0), True, 150)


def shake(rig, how, down):
    """Its head shaken, its ears flapping after it."""
    nod, n = "neck" if rig.has("neck") else "head", 1.0
    beats = [(0.14 + 0.085 * k, (1 if k % 2 else -1) * 17 * (1 - k / 9)) for k in range(8)]
    out = {"head": {"rotation": keyed(n, *[(t, (-4, 0.5 * v, v)) for t, v in beats])}}
    if nod == "neck":
        out["neck"] = {"rotation": keyed(n, (0.14, -5), (0.6, -5))}
    for side, way in (("r", 1), ("l", -1)):
        if rig.has(f"flap_{side}"):
            out[f"flap_{side}"] = {"rotation": keyed(n, *[(t + 0.05, (0, 0, -1.3 * v)) for t, v in beats])}
    return Fidget(n, out, (14.0, 45.0), False, 120)


def sniff(rig, how, down):
    """Its nose to the ground, which it follows a little way, in small breaths."""
    nod, low, up, slide = down
    n = 3.4
    nose = lambda t: 1.6 * math.sin(2 * math.pi * 3.2 * t) * foot_lock.smooth((t - 0.7) / 0.3) * foot_lock.smooth((2.9 - t) / 0.3)
    side = keyed(n, (0.7, 0), (1.3, (0, 10, 0)), (2.3, (0, -12, 0)), (2.8, 0))
    there = keyed(n, (0.75, 1), (2.75, 1))
    times = [n * k / 56 for k in range(57)]
    out = {nod: {"rotation": [(t, (eased(there, t)[0] * low * 0.94 + nose(t), eased(side, t)[1], 0)) for t in times],
                 "position": [(t, (0, -slide * eased(there, t)[0], 0)) for t in times]}}
    if nod == "neck":
        out["head"] = {"rotation": [(t, (eased(there, t)[0] * up + 0.6 * nose(t), 0.4 * eased(side, t)[1], 0)) for t in times]}
    return Fidget(n, out, (12.0, 40.0), False, 300)


def look(rig, how, down):
    """It looks to one side, then to the other, in quick turns with a stop after each."""
    n = 3.2
    quick = 0.16 if rig.beast.gait.get("biped") else 0.32
    keys = keyed(n, (0.3, 0), (0.3 + quick, (3, 32, 0)), (1.3, (3, 30, 0)), (1.3 + 1.3 * quick, (2, -26, 0)), (2.5, (2, -25, 0)), (2.5 + quick, 0))
    out = {"head": {"rotation": keys}}
    if rig.has("neck"):
        out["neck"] = {"rotation": keyed(n, (0.6, (4, 6, 0)), (1.3, (4, 6, 0)), (1.9, (3, -6, 0)), (2.5, (3, -5, 0)))}
    return Fidget(n, out, (8.0, 26.0), False, 200)


def alert(rig, how, down):
    """Its head up at once, its ears forward: nothing moves but them. Then it is at ease again."""
    n, nod = 3.0, "neck" if rig.has("neck") else "head"
    out = {nod: {"rotation": keyed(n, (0.16, 9), (1.1, 9), (1.3, (9, 16, 0)), (2.3, (8, 16, 0)))}}
    if nod == "neck":
        out["head"] = {"rotation": keyed(n, (0.16, -5), (2.3, -5))}
    for side, way in (("r", 1), ("l", -1)):
        if rig.has(f"flap_{side}"):
            out[f"flap_{side}"] = {"rotation": keyed(n, (0.12, (-9, way * 9, 0)), (1.0, (-9, way * 9, 0)), (1.15, (-6, -way * 18, 0)), (1.7, (-9, way * 9, 0)), (2.3, (-9, way * 9, 0)))}
    return Fidget(n, out, (12.0, 38.0), False, 120)


def shift(rig, how, down):
    """Its weight taken off a hind leg, which it lifts and puts down again."""
    size, n = size_of(rig), 3.6
    lean = keyed(n, (0.8, -1), (2.5, -1))
    lifted = keyed(n, (0.8, 0), (1.15, 1), (1.5, 0.75), (1.9, 0))

    def moved(t):
        v = eased(lean, t)[0]
        out = {"body": ((0, 0, -0.5 * v), (0.55 * size * v, -0.05 * size * abs(v), 0))}
        if rig.has("pelvis"):
            out["pelvis"] = ((0, 0, -2.4 * v), (0, 0, 0))
        return out

    def feet(leg, t):
        up = eased(lifted, t)[0]
        if leg.back and leg.side == "r" and up > 0:
            return foot_lock.planted(leg, (0, 0.14 * leg.long * up, -0.06 * leg.long * up), -24 * up)[:2]
    return Fidget(n, standing(rig, n, moved, feet), (14.0, 50.0), False, 350)


def paw(rig, how, down):
    """A fore foot scrapes the ground, twice, its head a little down."""
    size, n, nod = size_of(rig), 2.8, "neck" if rig.has("neck") else "head"
    # How high, and how far forward, of the length of the leg.
    way = keyed(n, (0.45, (0.26, 0.30, 0)), (0.62, (0.0, 0.26, 0)), (0.9, (0.0, -0.22, 0)), (1.15, (0.26, 0.28, 0)), (1.32, (0.0, 0.24, 0)), (1.62, (0.0, -0.22, 0)), (1.95, (0.18, 0.05, 0)), (2.2, (0, 0, 0)))
    lean = keyed(n, (0.35, 1), (1.9, 1))

    def moved(t):
        v = eased(lean, t)[0]
        return {"body": ((-0.6 * v, 0, 0.7 * v), (-0.35 * size * v, -0.12 * size * v, 0.3 * size * v)), nod: ((-9 * v, 0, 0), (0, 0, 0))}

    def feet(leg, t):
        up, ahead, _ = eased(way, t)
        if not leg.back and leg.side == "r" and (up or ahead):
            return foot_lock.planted(leg, (0, up * leg.long, -ahead * leg.long), -60 * up)[:2]
    return Fidget(n, standing(rig, n, moved, feet, n=70), (20.0, 70.0), False, 250)


def stretch(rig, how, down):
    """Its fore feet out and its chest down, its rump high; then up."""
    size, n = size_of(rig), 3.6
    bow = keyed(n, (0.8, 1), (2.2, 1), (2.9, 0.1))
    nod = "neck" if rig.has("neck") else "head"

    def moved(t):
        v = eased(bow, t)[0]
        return {"body": ((-13 * v, 0, 0), (0, -2.2 * size * v, 1.2 * size * v)), nod: ((20 * v, 0, 0), (0, 0, 0)),
                **({"tail": ((-16 * v, 6 * math.sin(5 * t) * v, 0), (0, 0, 0))} if rig.has("tail") else {})}

    def feet(leg, t):
        v = eased(bow, t)[0]
        if not leg.back and v > 0:
            return foot_lock.planted(leg, (0, 0.10 * leg.long * math.sin(math.pi * v) if v < 1 else 0, -0.42 * leg.long * v))[:2]
    return Fidget(n, standing(rig, n, moved, feet), (40.0, 120.0), False, 350)


def preen(rig, how, down):
    """Its beak in the feathers of its wing, in small quick pulls."""
    n = 2.8
    pulls = [(0.5 + 0.13 * k, (-16 - (7 if k % 2 else 0), 96 + (4 if k % 2 else 0), 0)) for k in range(13)]
    out = {"head": {"rotation": keyed(n, *pulls, (2.4, (-4, 30, 0)))}}
    if rig.has("neck"):
        out["neck"] = {"rotation": keyed(n, (0.5, (-6, 14, 0)), (2.1, (-6, 14, 0)))}
    return Fidget(n, out, (14.0, 50.0), False, 250)


def scratch(rig, how, down):
    """One foot then the other rakes the ground behind it; a step back, and a look at what came out."""
    size, n = size_of(rig), 2.6
    rake = lambda a: [(a, (0.22, 0.30, 0)), (a + 0.09, (0.0, 0.34, 0)), (a + 0.24, (0.06, -0.55, 0)), (a + 0.36, (0, 0, 0))]
    ways = {"r": keyed(n, *rake(0.25), *rake(0.68)), "l": keyed(n, (1.05, 0), *rake(1.15))}
    lean = keyed(n, (0.2, 1), (0.95, 1), (1.12, -1), (1.5, -1), (1.7, 0))
    look_ = keyed(n, (1.5, 0), (1.72, -34), (1.85, -26), (1.97, -38), (2.25, -8))

    def moved(t):
        v = eased(lean, t)[0]
        return {"body": ((-5 * abs(v), 0, 3.0 * v), (-0.9 * size * v, -0.1 * size, 0)), "head": ((eased(look_, t)[0] + 4 * abs(v), 0, 0), (0, 0, 0))}

    def feet(leg, t):
        up, ahead, _ = eased(ways[leg.side], t)
        if up or ahead:
            return foot_lock.planted(leg, (0, up * leg.long, -ahead * leg.long), -50 * up)[:2]
    return Fidget(n, standing(rig, n, moved, feet, n=78), (12.0, 40.0), False, 200)


FIDGETS = {"swish": swish, "shake": shake, "sniff": sniff, "look": look, "alert": alert, "shift": shift, "paw": paw, "stretch": stretch, "preen": preen, "scratch": scratch}


def fidgets(rig, how, down):
    """{name: `Fidget`} of all this animal does by itself."""
    made = {"blink": blink(rig), "ear_right": ear(rig, "r"), "ear_left": ear(rig, "l")}
    made.update({name: FIDGETS[name](rig, how, down) for name in (how.does if how else ())})
    if how and how.flows:
        # But an eye, which is open or shut.
        made = {name: one if name == "blink" or not one else replace(one, tracks=curves.flowing(one.tracks, one.length)) for name, one in made.items()}
    return {name: one for name, one in made.items() if one}
