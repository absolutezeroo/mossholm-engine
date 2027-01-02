"""That the game is played here as it plays, and what is drawn by curves keeps its promises: `python3 -m unittest discover tools/animation`."""
import math
import os
import re
import sys
import unittest
from unittest import mock

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path[:0] = [os.path.dirname(HERE), os.path.join(HERE, "..", "creature_models"), os.path.join(HERE, "..", "character_models")]
from animation import behaviors, body_motion, clips, curves, feel, gaits, runtime, validation  # noqa: E402
from animation.skeleton import turn  # noqa: E402
import creatures as C  # noqa: E402
import play  # noqa: E402
from climbers import treads  # noqa: E402

CLIENT = "crates/game_client/src/"
PACK = os.path.join(REPO, "content", "mossholm_survival", "assets")


def said(path, pattern):
    """The number that `pattern` finds in a file of the game."""
    with open(os.path.join(REPO, path), encoding="utf-8") as file:
        found = re.search(pattern, file.read())
    assert found, f"{path} no longer says `{pattern}`: see what the game does now, and do the same in `runtime.py`"
    return float(found[1].replace("_", ""))


def model(name):
    return play.Model(os.path.join(PACK, "models", "creatures", f"{name}.glb"))


def strides(name):
    with open(os.path.join(PACK, "creatures", f"{name}.ron"), encoding="utf-8") as file:
        return {clip: float(v) for clip, v in re.findall(r'(walk|run): \(clip: "\w+", stride: ([\d.]+)', file.read())}


WOLF, GOES = model("wolf"), strides("wolf")


class AsTheGame(unittest.TestCase):
    def test_its_numbers_are_those_of_the_game(self):
        poses, creatures = CLIENT + "character/animation", CLIENT + "character/creatures.rs"
        for mine, path, pattern in (
            (runtime.RATE, poses + "/clips.rs", r"const RATE: f32 = ([\d._]+);"),
            (1000 * runtime.FADE, poses + ".rs", r"\n\s+fade_ms: (\d+),"),
            (1000 * runtime.JUMP_FADE, poses + ".rs", r"jump_fade_ms: (\d+),"),
            (runtime.IDLE_MAX_SPEED, poses + ".rs", r"idle_max_speed: ([\d.]+),"),
            (runtime.FALLS, poses + ".rs", r"fall_min_speed: ([\d.]+),"),
            (runtime.SETS_OFF, poses + "/creature.rs", r"const SETS_OFF: f32 = ([\d.]+);"),
            (runtime.TURN_RATE, CLIENT + "creatures.rs", r"\n\s+turn_rate: ([\d.]+),"),
            (runtime.LEADS_FROM, creatures, r"const LEADS_FROM: f32 = ([\d.]+);"),
            (runtime.HEAD[0], "crates/game_content/src/creature_looks.rs", r"fn head_side\(\) -> f32 \{\s+([\d.]+)"),
            (runtime.HEAD[1], "crates/game_content/src/creature_looks.rs", r"fn head_rate\(\) -> f32 \{\s+([\d.]+)"),
            (runtime.TICKS, "crates/game_sim/src/lib.rs", r"pub const TICK_HZ: u32 = (\d+);"),
            (65536 * runtime.GROUND, "crates/game_sim/src/physics/player.rs", r"const GROUND_MOMENTUM: i32 = ([\d_]+);"),
        ):
            self.assertAlmostEqual(mine, said(path, pattern), places=3, msg=pattern)

    def test_a_clip_is_read_as_it_is_drawn(self):
        bones = runtime.Bones(WOLF)
        length = WOLF.clips["run"][0]
        at = np.linspace(0, length, 9)
        all_ = bones.matrices(*bones.sampled("run", at)[:2])
        for k, t in enumerate(at):
            np.testing.assert_allclose(all_[k], np.array([m for _, m in sorted(WOLF.places("run", t).items())]), atol=1e-5)

    def test_a_gait_goes_on_with_the_distance_and_a_foot_holds(self):
        # Once the walk is in, nothing slides but what comes and goes.
        seen = runtime.play(WOLF, GOES, (2.3, 6.9), runtime.Journey("", 2.0, [(0, 2.3, 0, None)]))
        walks = feel.passage(WOLF, seen, 1.0, 1.9)["slides"]
        self.assertLess(walks, 0.35)

    def test_it_does_not_depend_on_the_rate_of_the_frames(self):
        # The speed of a frame is that of its end: as the body speeds up, its steps are off by a frame or so, and by no more as time goes by.
        journey = runtime.Journey("", 3.5, [(0, 2.3, 0, None), (0.7, 6.9, 0, None)])
        fine = runtime.play(WOLF, GOES, (2.3, 6.9), journey, 240)
        for rate in (30, 60, 120):
            one, offs = runtime.play(WOLF, GOES, (2.3, 6.9), journey, rate), []
            for when in (1.4, 3.3):
                k = int(np.argmin(np.abs(one.times - when)))
                near = np.flatnonzero(np.abs(fine.times - one.times[k]) <= 2 / rate + 1e-6)
                turned = np.abs((one.turns[k] * fine.turns[near]).sum(-1)).min(-1)
                self.assertLess(float(np.degrees(2 * np.arccos(min(turned.max(), 1.0)))), 8, f"{rate} frames a second, at {when} s")
                offs.append(fine.times[near[int(np.argmax(turned))]] - one.times[k])
            self.assertLess(abs(offs[1] - offs[0]), 0.01, f"{rate} frames a second")

    def test_it_leaves_the_ground_and_comes_back(self):
        journey = runtime.Journey("", 1.4, [(0, 2.3, 0, None)], {}, 0.5)
        seen = runtime.play(WOLF, GOES, (2.3, 6.9), journey)
        slots = [s for s, before in zip(seen.slots, [None, *seen.slots]) if s != before]
        self.assertEqual(slots[-3:], ["jump_start", "fall", "walk"])
        self.assertEqual(seen.feet[-1][1], 1.0)

    def test_the_gaits_that_show_share_the_step(self):
        bones = runtime.Bones(WOLF)
        clips = {name: bones.table(name, GOES.get(name), True) for name in ("idle", "walk", "run")}
        fades = runtime.Fades(clips, "walk")
        fades.start("run")
        fades.advance(runtime.FADE / 2, 0.0)
        self.assertAlmostEqual(fades.stride(), (GOES["walk"] + GOES["run"]) / 2, places=6)


class Curves(unittest.TestCase):
    keys = [(0.0, (0.0,)), (0.2, (16.0,)), (0.3, (-24.0,)), (0.4, (-26.0,)), (1.0, (0.0,))]

    def test_a_curve_holds_each_pose_at_its_moment_and_never_goes_past(self):
        for t, v in self.keys:
            self.assertAlmostEqual(curves.through(self.keys, t)[0], v[0], places=9)
        for (a, v), (b, w) in zip(self.keys, self.keys[1:]):
            for t in np.linspace(a, b, 40):
                self.assertTrue(min(v[0], w[0]) - 1e-9 <= curves.through(self.keys, t)[0] <= max(v[0], w[0]) + 1e-9)

    def test_it_starts_and_stops_from_rest(self):
        # Straight from key to key it would leave at 80 a second.
        e = 1e-4
        for t in (0.0, 1.0 - e, 0.2):
            self.assertLess(abs(curves.through(self.keys, t + e)[0] - curves.through(self.keys, t)[0]) / e, 2.0)

    def test_fewer_keys_stay_within_the_error_asked_for(self):
        keys = [(t, (10 * math.sin(6 * t), 0.0, 0.0)) for t in np.linspace(0, 1, 200)]
        few = curves.thinned(keys, 0.1, False)
        self.assertLess(len(few), 40)
        self.assertEqual((few[0], few[-1]), (keys[0], keys[-1]))
        times, values = [t for t, _ in few], [v[0] for _, v in few]
        self.assertLess(max(abs(np.interp(t, times, values) - v[0]) for t, v in keys), 0.1 + 1e-9)

    def test_a_round_loop_is_never_under_what_it_is_asked_for(self):
        need = np.zeros(64)
        need[20:30] = 1.0
        out = curves.over(need, 3)
        self.assertGreater(float((out - need).min()), -2e-3)
        self.assertLess(np.abs(np.diff(out)).max(), 0.25)


class Ways(unittest.TestCase):
    def test_what_is_on_trial_is_asked_for(self):
        beast = next(b for b in C.every_beast() if b.name == "cow")
        with mock.patch.dict(behaviors.TRIED, {"cow": behaviors.DOG}):
            self.assertEqual(behaviors.of(beast), behaviors.manner("cow"))
            beast.tried = True
            self.assertIs(behaviors.of(beast), behaviors.DOG)

    def test_the_young_of_one_on_trial_go_as_it_does(self):
        beasts = {b.name: b for b in C.every_beast()}
        for name in ("calf", "fawn", "fox_cub"):
            beasts[name].tried = True
            elder, own = behaviors.TRIED[behaviors.YOUNG[name]], behaviors.of(beasts[name])
            self.assertEqual(own.walk, elder.walk)
            # It plays its elder's look: it has to have the clips of its leap, lower.
            self.assertTrue(0 < own.leap.tucks < elder.leap.tucks)

    def test_a_foot_in_the_air_stays_short_of_a_half_turn(self):
        keys = [(k / 40, turn(-95 + 100 * np.cos(2 * np.pi * k / 40))) for k in range(41)]
        out = clips._short_of_a_half_turn(keys)
        bent = [np.degrees(np.arccos(np.clip((np.trace(m) - 1) / 2, -1, 1))) for _, m in out]
        self.assertAlmostEqual(max(bent), clips.MOST_FOOT, places=3)
        for (_, before), (_, after) in zip(keys[:10], out):
            np.testing.assert_allclose(before, after, atol=1e-9)

    def test_a_foot_of_eight_legs_goes_back_as_fast_as_the_body_goes_on(self):
        ahead = np.array([treads(2 * np.pi * k / 100)[0] for k in range(100)])
        high = np.array([treads(2 * np.pi * k / 100)[1] for k in range(100)])
        self.assertLess(np.ptp(np.diff(ahead[:60])), 1e-9)
        self.assertEqual(high[:60].max(), 0.0)
        self.assertLess(np.abs(np.diff(np.append(ahead, ahead[0]))).max(), 0.2)

    def test_a_run_is_in_step_with_its_walk(self):
        for name in ("stag", "bear"):
            how = behaviors.MANNERS[name]
            walk, run = (gaits._middles(one) for one in (how.walk, how.run))
            together = sum((walk[leg] / run[leg]).real for leg in walk)
            # Later by any other tenth, its feet are not more with those of the walk.
            for by in range(1, 10):
                other = gaits._middles(gaits.begun(how.run, by / 10))
                self.assertGreaterEqual(together + 1e-9, sum((walk[leg] / other[leg]).real for leg in walk), name)

    def test_a_weight_has_no_corner(self):
        how = behaviors.MANNERS["bear"]
        said_ = body_motion.rounds(how.run, how.runs, 0.7, 14.0)
        high = np.array([said_(k / 240)["y"] for k in range(240)])
        push = np.roll(high, -1) - 2 * high + np.roll(high, 1)
        self.assertLess(np.abs(np.roll(push, -1) - push).max(), 0.15 * np.abs(push).max())

    def test_what_is_played_once_is_not_asked_to_loop(self):
        m = {"deep": 0.0, "what": "", "slides": 0.0, "seconds": 0.3, "spin": 10.0, "spins": "", "air": 0.0, "contacts": {}, "paths": {}, "ends": 40.0}
        self.assertEqual(validation.faults("jump_start", m), [])
        self.assertTrue(validation.faults("graze", m))


if __name__ == "__main__":
    unittest.main()
