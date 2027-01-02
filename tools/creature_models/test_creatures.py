"""Run: python3 -m unittest discover tools/creature_models"""
import sys
import unittest
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import creatures as C  # noqa: E402  (it adds the two libraries to the path)
import covering  # noqa: E402
import creature_preview as preview  # noqa: E402
import creature_validation as validation  # noqa: E402
import fur  # noqa: E402
import gallery  # noqa: E402
import markings  # noqa: E402
import palette  # noqa: E402
import tufts  # noqa: E402
from beasts import Beast, cow  # noqa: E402
from modelling import checks  # noqa: E402


def body(paint=lambda t: ("coat", 0.55), grain=None):
    """One box as large as a sheep, laid out and covered."""
    a = Beast("box", {"coat": "#8a6a4a", "white": "#e8e0d0"}, grain or fur.fur())
    a.bone("body", "root", (0, 8, 0))
    a.box("trunk", "body", (-5, 5, 4, 14, -8, 8), paint)
    return C.spread_out(a, a.boxes, {"trunk": (0, 0)}, {"body": np.array((0, 8.0, 0)), "root": np.zeros(3)})


def told_of(name):
    """What is measured of an animal in the coat it wears or tries."""
    return gallery.drawn(name, (gallery.pelts.PELTS | gallery.pelts.TRIED)[name])[2]


class Surface(unittest.TestCase):
    def test_the_same_animal_is_drawn_the_same_twice(self):
        one, two = body(), body()
        self.assertTrue((one.tone == two.tone).all() and (one.ramp == two.ramp).all())

    def test_seeds_are_apart(self):
        surface = body()
        kept = tufts.spread(surface, ~surface.drawn, 3.0, "x")
        places = surface.place[kept]
        far = np.linalg.norm(places[:, None] - places[None], axis=2) + 99 * np.eye(len(kept))
        self.assertGreaterEqual(far.min(), 3.0 - 1e-4)

    def test_hair_grows_over_the_edge_of_a_box(self):
        surface = body()
        faces = np.array(surface.face)
        owned = surface.owner >= 0
        self.assertTrue((faces[owned] != faces[surface.owner[owned]]).any())

    def test_a_border_moves_by_locks_and_no_colour_is_lost(self):
        surface = body(lambda t: ("white" if t.y < 7 else "coat", 0.55))
        under = surface.place[:, 1] < 7
        self.assertTrue((surface.ramp[under] == "coat").any())
        self.assertGreater((surface.ramp[under] == "white").mean(), 0.7)

    def test_a_narrow_stripe_stays_whole(self):
        surface = body(lambda t: ("white" if t.face == "up" and abs(t.x) < 0.5 else "coat", 0.55))
        stripe = (np.array(surface.face) == "up") & (abs(surface.place[:, 0]) < 0.5)
        self.assertTrue((surface.ramp[stripe] == "white").all())
        self.assertTrue((surface.ramp[~stripe] == "coat").all())

    def test_a_mask_is_a_detail_on_a_head_and_not_on_a_flank(self):
        said = [[("white" if 4 <= c < 8 else "coat", 0.5) for c in range(16)] for _ in range(16)]
        self.assertTrue(covering.details(said, "head")[8, 5])
        self.assertFalse(covering.details(said, "trunk")[8, 5])

    def test_what_is_inside_another_box_grows_nothing(self):
        a = cow()
        boxes = a.boxes + [limb[0] for limb in a.limbs]
        surface = C.spread_out(a, boxes, {b.name: (0, 0) for b in boxes}, {b: np.array(p, float) for b, _, p in a.bones})
        self.assertTrue(surface.hidden.any())
        self.assertFalse(surface.hidden[surface.owner[surface.owner >= 0]].any())


class Pelt(unittest.TestCase):
    def test_hair_turns_over_the_shoulder_and_the_rump_and_lies_along_its_face(self):
        surface = body()
        way = fur.combed(surface, sway=0)
        side = (np.array(surface.face) == "east") | (np.array(surface.face) == "west")
        z = surface.place[:, 2]
        fall = lambda which: float((-way[which, 1] / np.linalg.norm(way[which], axis=1)).mean())
        flank = fall(side & (abs(z) < 1.5))
        self.assertGreater(fall(side & (z < -6)), flank + 0.2)
        self.assertGreater(fall(side & (z > 6)), flank + 0.2)
        self.assertLess(float(abs(np.einsum("ij,ij->i", way, surface.normal)).max()), 1e-4)

    def test_it_is_the_same_twice_and_leaves_the_surface_as_it_was(self):
        one, two = body(grain=fur.pelt()), body(grain=fur.pelt())
        self.assertTrue((one.tone == two.tone).all() and (one.ramp == two.ramp).all())
        self.assertTrue((one.flow == body().flow).all())

    def test_what_shows_is_what_was_asked(self):
        still, full = (body(grain=fur.pelt({"trunk": fur.Lay(show=show, strand=0, own=0)})) for show in (0.0, 1.0))
        self.assertFalse(still.mark.any())
        self.assertGreater((full.mark == -1).mean(), 0.05)

    def test_no_crumb_of_a_colour_is_left_inside_another(self):
        surface = body(lambda t: ("white" if t.y < 7 else "coat", 0.55), fur.pelt())
        at = {(f, r, c): name for f, (r, c), name in zip(surface.face, surface.texel, surface.ramp)}
        for (f, r, c), name in at.items():
            beside = [at.get(near) for near in ((f, r - 1, c), (f, r + 1, c), (f, r, c - 1), (f, r, c + 1))]
            self.assertFalse(None not in beside and name not in beside, (f, r, c))

    def test_every_trial_is_of_an_animal_and_clean(self):
        names = sorted(gallery.pelts.PELTS | gallery.pelts.TRIED)
        with ProcessPoolExecutor(gallery.WORKERS) as pool:
            self.assertEqual({}, {name: wrong for name, wrong in zip(names, pool.map(told_of, names)) if wrong})


class Colours(unittest.TestCase):
    def test_a_coat_goes_from_dark_to_light_in_tones_all_different(self):
        for base in ("#f2cf56", "#efeade", "#1c191b", "#7b5338", "#4f7f96"):
            light = [palette.to_oklch(c)[0] for c in palette.coat(base)]
            self.assertTrue(all(a < b for a, b in zip(light, light[1:])), base)

    def test_a_yellow_darkens_towards_orange(self):
        tones = palette.coat("#f2cf56")
        self.assertLess(palette.to_oklch(tones[0])[2], palette.to_oklch(tones[4])[2])

    def test_spots_are_strewn_through_the_body_as_dense_as_said(self):
        found = [markings.spots((x / 2, y / 2, 3.0), 2.1, 1.4, 5) for x in range(60) for y in range(60)]
        self.assertTrue(0.03 < np.mean(found) < 0.35)


class Faults(unittest.TestCase):
    def accused(self, surface, word):
        return any(word in fault for fault in validation.faults(surface))

    def test_nothing_is_wrong_with_a_plain_coat(self):
        self.assertEqual(validation.faults(body()), [])

    def test_columns_are_bark(self):
        surface = body()
        surface.tone = np.array([3 + 2 * (c % 2) for _, c in surface.texel])
        self.assertTrue(self.accused(surface, "bark"))

    def test_a_marking_that_stops_at_an_edge_is_seen(self):
        surface = body(lambda t: ("white" if t.face in ("east", "west") else "coat", 0.55), tufts.flat)
        surface.ramp = np.where(np.isin(surface.face, ("east", "west")), "white", "coat").astype(object)
        surface.ramp[::90] = "white"
        self.assertTrue(self.accused(surface, "stop at the edges"))

    def test_noise_is_seen(self):
        surface = body()
        surface.tone = np.random.default_rng(1).integers(0, 8, len(surface.tone))
        self.assertTrue(self.accused(surface, "lone"))

    def test_flat_and_lit_from_one_side_are_seen(self):
        surface = body()
        surface.tone = np.where(surface.place[:, 0] > 0, 5, 3)
        self.assertTrue(self.accused(surface, "flat") and self.accused(surface, "two sides"))


class Sculpted(unittest.TestCase):
    """Animals made of sections."""

    def test_every_form_is_whole_and_goes_from_side_to_side_alike(self):
        for name, beast in C.studies().items():
            for form in beast.forms:
                with self.subTest(f"{name} {form.name}"):
                    self.assertEqual([], checks.faults(form.mesh))
            points = {tuple(p) for form in beast.forms for p in np.round(form.mesh.points, 3)}
            self.assertEqual(set(), {p for p in points if (round(-p[0], 3) + 0.0, p[1], p[2]) not in points}, name)

    def test_it_has_the_joints_of_the_one_it_is_a_study_of(self):
        packed = gallery.packed()
        for name, beast in C.studies().items():
            moved = {b for b, *_ in packed[beast.name].bones if not b.endswith(("_foot_r", "_foot_l"))}
            self.assertEqual(set(), moved - {b for b, *_ in beast.bones}, name)
            self.assertLessEqual(len([b for b in beast.bones if b[0] != "root"]), 32, name)

    def test_its_coat_is_clean_in_every_colour_and_its_skin_goes_with_its_bones(self):
        with ProcessPoolExecutor(3) as pool:
            for name, (glbs, skins, wrong, *_) in zip(C.studies(), pool.map(gallery.drawn, C.studies())):
                self.assertEqual([], wrong, name)
                self.assertEqual(set(skins), {"", *C.COATS.get(name.removesuffix("_study"), {})}, name)
                js, data = C.blocky.read_glb(glbs[""])
                hide = next(n for n in js["nodes"] if n["name"] == "hide")
                self.assertGreater(len(js["skins"][hide["skin"]]["joints"]), 5, name)

    def test_no_study_enters_a_pack(self):
        with self.assertRaisesRegex(SystemExit, "a study"):
            gallery.install(["wolf_study"], "XXXX", "looked at from every side, all is well")


class Gate(unittest.TestCase):
    def test_nothing_enters_without_the_code_of_its_sheet_nor_without_words(self):
        with self.assertRaisesRegex(SystemExit, "not the code"):
            gallery.install(["mouse"], "XXXX", "looked at from every side, all is well")
        with self.assertRaisesRegex(SystemExit, "say what you saw"):
            gallery.install(["mouse"], preview.code([gallery.drawn("mouse")[3]]), "fine")

    def test_an_excuse_names_an_animal(self):
        self.assertLessEqual(set(gallery.EXCUSED), set(gallery.named()))


if __name__ == "__main__":
    unittest.main()
