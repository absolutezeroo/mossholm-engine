"""What the look of an animal says of its model: `python3 -m unittest test_looks` in this folder."""
import unittest
from types import SimpleNamespace

import looks

OWN = """(
    model: "assets/models/creatures/one.glb",
    plays: {
        idle: (clip: "idle"),
        walk: (clip: "walk", stride: 1),
        run: (clip: "run", stride: 2),
        climb: (clip: "climb"),
    },
    head: (bone: "head"),
)
"""
YOUNG = """(
    based_on: "one",
    model: "assets/models/creatures/young.glb",
    plays: {
        walk: (clip: "walk", stride: 0.5),
        run: (clip: "run", stride: 1),
    },
)
"""


def one(leaps, walk=1.5):
    return SimpleNamespace(moves=SimpleNamespace(strides={"walk": walk, "run": 2.0}, gaits={"walk": None, "run": None}, fidgets={}, leaps=leaps))


class Leaps(unittest.TestCase):
    def test_the_clips_of_a_leap_are_named_once(self):
        said = looks.written(one(True), OWN, None)
        self.assertIn('stride: 2),\n        // Up each step of the land, and where it stops there.\n        jump_start: (clip: "jump_start"),\n        fall: (clip: "fall"),\n        land: (clip: "land"),\n        climb:', said)
        self.assertEqual(looks.written(one(True), said, None), said)

    def test_one_without_them_names_none(self):
        self.assertNotIn("jump_start", looks.written(one(False), OWN, None))

    def test_the_young_have_them_by_the_look_of_their_elder(self):
        self.assertNotIn("jump_start", looks.written(one(True), YOUNG, one(True)))
        self.assertIn("jump_start", looks.written(one(True), YOUNG, one(False)))


if __name__ == "__main__":
    unittest.main()
