"""What the library of motion promises, on a made-up animal and on real ones: `python3 -m unittest discover tools/animation`."""
import math
import os
import sys
import unittest
from types import SimpleNamespace

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.dirname(HERE), os.path.join(HERE, "..", "creature_models"), os.path.join(HERE, "..", "character_models")]
from animation import behaviors, body_motion, breathing, clearance, clips, foot_ik, foot_lock, gaits, secondary_motion, skeleton, validation  # noqa: E402
import creatures as C  # noqa: E402

KINDS = ("cow", "wolf", "rabbit", "hen", "mouse", "frog")


def rigs():
    return {b.name: skeleton.Rig(b) for b in C.every_beast() if b.name in KINDS}


RIGS = rigs()


def legs():
    for name, rig in RIGS.items():
        for leg in foot_ik.prepared(rig):
            yield name, rig, leg


class Joints(unittest.TestCase):
    def test_a_turn_and_its_quaternion_are_one(self):
        for angles in ((30, 0, 0), (0, -170, 10), (179, 20, -95), (-120, 89, 60)):
            m = skeleton.turn(*angles)
            x, y, z, w = skeleton.quaternion(m)
            back = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                             [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                             [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
            np.testing.assert_allclose(back, m, atol=1e-9)

    def test_no_animal_moves_more_bones_than_the_game_does(self):
        for beast in C.every_beast():
            self.assertLess(len(beast.bones), skeleton.MOST_BONES + 6, beast.name)   # `root` and some that no clip moves


class Feet(unittest.TestCase):
    def test_a_leg_puts_its_foot_where_it_is_asked(self):
        for name, rig, leg in legs():
            places = rig.places({})
            for ahead, up in ((0, 0), (0.3, 0), (-0.3, 0), (0.2, 0.3)):
                ankle = leg.ankle + np.array((0, up * leg.long, -ahead * leg.long)) - (0, 0.12 * leg.long, 0)
                turned, missed = foot_ik.reach(leg, places[leg.parent], ankle, np.eye(3))
                pose = {b: (r, None) for b, r in turned.items()}
                at = rig.places(pose)[leg.foot]
                if missed == 0 and not foot_ik._tight(leg, places[leg.parent], ankle, np.zeros(3)):
                    np.testing.assert_allclose(at[:3, 3], ankle, atol=0.03 * leg.long + 0.02, err_msg=f"{name} {leg.name}")
                np.testing.assert_allclose(at[:3, :3], np.eye(3), atol=1e-6)

    def test_a_knee_bends_the_way_it_does(self):
        for name, rig, leg in legs():
            places = rig.places({})
            turned, _ = foot_ik.reach(leg, places[leg.parent], leg.ankle + (0, 0.25 * leg.long, 0), np.eye(3))
            knee = rig.places({b: (r, None) for b, r in turned.items()})[leg.bones()[2]][:3, 3]
            # Forward is towards -Z.
            self.assertGreater(-leg.bends * (knee[2] - leg.knee[2]), 0, f"{name} {leg.name}")

    def test_the_hind_knee_of_one_that_kneels_is_forward(self):
        beast = RIGS["cow"].beast
        before = beast.gait
        beast.gait = {**before, "kneels": True}
        try:
            self.assertEqual({leg.bends for leg in skeleton.Rig(beast).legs}, {1})
        finally:
            beast.gait = before
        self.assertEqual({leg.bends for leg in skeleton.Rig(beast).legs if leg.back}, {-1})

    def test_a_foot_that_is_down_goes_back_as_fast_as_the_body_goes_on(self):
        for name, _, leg in legs():
            stride, duty = 1.6 * leg.long, 0.6
            places = []
            for k in range(30):
                u = 0.7 * duty * k / 30   # before its heel leaves
                ankle, sole, down = foot_lock.step(leg, 0.25 + u, 0.25, duty, stride, 1.0)
                self.assertTrue(down)
                places.append(ankle - (0, 0, stride * u))
            np.testing.assert_allclose(np.ptp(places, axis=0), 0, atol=1e-9, err_msg=name)

    def test_no_part_of_a_foot_goes_into_the_ground_nor_jumps(self):
        for name, _, leg in legs():
            before = None
            for k in range(401):
                ankle, sole, _ = foot_lock.step(leg, k / 400, 0.1, 0.4, 2.2 * leg.long, 0.2 * leg.long, 36, tuck=40)
                self.assertGreater(ankle[1] + float((leg.hoof @ sole[1]).min()), -1e-6, name)
                if before is not None:
                    self.assertLess(np.abs(ankle - before).max(), 0.06 * leg.long, f"{name} at {k}")
                before = ankle

    def test_a_hip_goes_up_rather_than_a_knee_into_the_ground(self):
        for name, rig, leg in legs():
            low = rig.places({"body": (None, np.array((0, -0.5 * leg.long, 0)))})
            ankle, sole, _ = foot_lock.planted(leg)
            turned, missed, slid = foot_ik.folded(leg, low[leg.parent], ankle, sole)
            self.assertLess(missed, 0.01)
            self.assertGreater(foot_ik.knee(leg, low[leg.parent], turned, slid), -1e-3, name)


class Gaits(unittest.TestCase):
    def test_a_walk_has_always_two_feet_down_and_a_gallop_sometimes_none(self):
        down = lambda gait, t: sum((t - c) % 1.0 < gait.duty for c in gait.lands.values())
        moments = [k / 200 for k in range(200)]
        self.assertGreaterEqual(min(down(gaits.WALK, t) for t in moments), 2)
        for gait in (gaits.GALLOP, gaits.ROTARY, gaits.BOUND, gaits.HOP, gaits.DASH):
            self.assertEqual(min(down(gait, t) for t in moments), 0, gait.name)

    def test_what_walks_in_haste_never_leaves_the_ground(self):
        down = lambda gait, t: sum((t - c) % 1.0 < gait.duty for c in gait.lands.values())
        for long in (3.0, 10.0, 25.0):
            for speed in (1.5, 4.0, 9.0):
                gait, _ = gaits.paced(gaits.HASTENS, long, speed, True)
                self.assertGreaterEqual(min(down(gait, k / 200) for k in range(200)), 2, f"legs of {long} at {speed}")

    def test_a_trot_is_by_diagonals(self):
        lands = gaits.TROT.lands
        self.assertEqual(lands[True, "r"], lands[False, "l"])
        self.assertEqual(lands[True, "l"], lands[False, "r"])

    def test_the_small_step_more_often(self):
        often = lambda long: 1 / (gaits.paced(gaits.WALK, long, 0.1 * long, False)[1] / (16 * 0.1 * long))
        self.assertGreater(often(3), often(12))

    def test_a_leap_is_a_loop_without_a_step(self):
        for gait in (gaits.BOUND, gaits.LEAP, gaits.GALLOP):
            heights = [body_motion.aloft(k / 500, gait) for k in range(501)]
            self.assertEqual(heights[0], heights[-1])
            self.assertLess(max(abs(a - b) for a, b in zip(heights, heights[1:])), 0.08, gait.name)


class After(unittest.TestCase):
    def test_what_follows_is_a_loop_and_comes_late(self):
        n = 64
        shaken = np.array([math.sin(2 * math.pi * k / n) for k in range(n)])
        out = secondary_motion.follows(shaken, 1.0, 2.0)
        self.assertLess(abs(out[0] - out[-1]), 0.3)
        self.assertGreater(int(np.argmax(out)), int(np.argmax(shaken)))

    def test_a_breath_begins_where_it_ends(self):
        self.assertAlmostEqual(breathing.chest(0.0), breathing.chest(1.0), places=6)

    def test_what_is_eased_is_never_less_than_it_takes(self):
        need = np.zeros(64)
        need[10:13] = 1.0
        out = clips._eased(need)
        self.assertGreater(out[11], 0.9)
        self.assertLess(np.abs(np.diff(out)).max(), 0.5)


class Kinds(unittest.TestCase):
    def test_every_kind_with_legs_has_a_manner_or_is_known_to_go_otherwise(self):
        otherwise = {"crab", "spider", "sea_turtle", "seal", "bat", "bee", "salmon", "trout", "sardine", "cave_fish", "jellyfish"}
        for beast in C.every_beast():
            self.assertEqual(behaviors.manner(beast.name) is None, beast.name in otherwise, beast.name)

    def test_no_two_fidgets_of_a_kind_come_as_often(self):
        rig = RIGS["cow"]
        small = behaviors.fidgets(rig, behaviors.manner("cow"), ("neck", -60, 40, 0))
        every = [one.every for one in small.values()]
        self.assertEqual(len(set(every)), len(every))
        self.assertTrue(all(least < most for least, most in every))

    def test_a_fidget_begins_and_ends_at_rest(self):
        rig = RIGS["wolf"]
        for name, one in behaviors.fidgets(rig, behaviors.manner("wolf"), ("neck", -60, 40, 0)).items():
            for bone, said in one.tracks.items():
                for path in ("rotation", "position"):
                    if path in said and bone not in {b for leg in rig.legs for b in leg.bones()}:
                        for t, v in (said[path][0], said[path][-1]):
                            self.assertLess(max(map(abs, v)), 0.6, f"{name} {bone} {path} at {t}")


class Clearance(unittest.TestCase):
    def test_a_tail_in_the_ground_is_carried_over_it(self):
        rig = RIGS["wolf"]
        tracks = {"body": {"position": [(0, (0, -8, 0)), (1, (0, -8, 0))]}}
        boxes = clearance.corners(rig, ["tail", "tail_high", "tail_end"])
        self.assertLess(clearance.lowest(rig.places(clearance.posed(tracks, 0)), boxes), 0)
        self.assertGreater(clearance.lowest(rig.places(clearance.posed(clearance.tails(rig, tracks, 1.0), 0)), boxes), 0)


class Validation(unittest.TestCase):
    """That each measure finds the fault it is for, and leaves alone what is right."""
    fine = {"deep": 0.001, "what": "", "slides": 0.001, "seconds": 0.8, "spin": 300.0, "spins": "knee", "air": 0.0, "contacts": {}, "paths": {}, "ends": 0.0}

    def faults(self, name="walk", stride=1.2, **more):
        return " ".join(validation.faults(name, {**self.fine, **more}, stride, name == "run", 10.0, "walk"))

    def test_what_is_right_is_left_alone(self):
        self.assertEqual(self.faults(), "")

    def test_each_fault_is_found(self):
        for more, word in (({"deep": 0.03}, "into the ground"), ({"slides": 0.05}, "slides"), ({"seconds": 0.1}, "strides a second"),
                           ({"spin": 9000.0}, "jumps"), ({"air": 0.2}, "no foot is down"), ({"ends": 4.0}, "its beginning")):
            self.assertIn(word, self.faults(**more))

    def test_an_act_that_snaps_is_found(self):
        self.assertIn("snaps", self.faults("ram", None, spin=2500.0))

    def test_one_that_rests_over_the_ground_is_found(self):
        self.assertIn("over the ground", self.faults("lie", None, high=0.11))
        self.assertEqual(self.faults("pounce", None, high=0.4), "")

    def test_an_act_a_half_turn_from_how_it_stands_is_found(self):
        self.assertIn("by the other", self.faults("lie", None, turned=179.0, turns="hind_low_r"))
        self.assertEqual(self.faults("lie", None, turned=160.0, turns="hind_low_r"), "")

    def test_the_farthest_is_looked_for_in_all_the_ways_it_stands(self):
        about = lambda *deg: np.array([[math.sin(math.radians(d / 2)), 0, 0, math.cos(math.radians(d / 2))] for d in deg])
        model = SimpleNamespace(nodes=[{"name": "knee"}], clips={
            "idle": (2.0, {(0, "rotation"): (np.array([0.0, 1.0, 2.0]), about(0, 14, 0))}),
            "lie": (4.0, {(0, "rotation"): (np.array([0.0]), about(-160))})})
        far, joint = validation.turned(model, "lie")
        self.assertEqual(joint, "knee")
        self.assertAlmostEqual(far, 174, delta=0.5)
        self.assertEqual(validation.turned(model, "idle"), (0.0, ""))

    def test_what_has_no_ground_under_it_is_not_judged_on_it(self):
        self.assertEqual(self.faults("fly", None, deep=0.5, slides=0.5), "")

    def test_runs_of_contact_are_found_to_the_end(self):
        self.assertEqual(validation.spans([True, True, False, True]), [(0, 1), (3, 3)])


if __name__ == "__main__":
    unittest.main()
