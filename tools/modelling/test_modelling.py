"""Run: python3 -m unittest discover tools/modelling"""
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modelling import charts, checks, curves, forms, sections  # noqa: E402
from modelling.sections import Square  # noqa: E402

LINE = [(0, 0, 0), (0, 1, 5), (0, 3, 10)]


def body(holds=None):
    return forms.loft(forms.rings(LINE, [Square(3, 3, 3), Square(4, 4, 4, 0.8), Square(2, 2, 2)]), holds=holds)


MADE = {
    "body": body,
    "block": lambda: forms.block(-4, 4, 0, 8, -3, 3, taper=(0.8, 0.7)),
    "cut_block": lambda: forms.block(-4, 4, 0, 8, -3, 3, 1),
    "prism": lambda: forms.prism(3, 6, [(0, 0, 0), (0, 8, 0)]),
    "tube": lambda: forms.tube(curves.spline([(0, 0, 0), (2, 5, 0), (0, 9, 3)], 3), [2, 1, 0.5]),
    "slab_that_goes_in": lambda: forms.slab([(0, 0), (4, 0), (4, 1), (1, 1), (1, 4), (0, 4)], 1),
    "sharp_slab": lambda: forms.slab([(0, 0), (4, 0), (5, 6), (0, 8)], 1, rim=1),
}


class Forms(unittest.TestCase):
    def test_every_form_is_whole_looks_outwards_and_lies_flat_on_its_picture(self):
        for name, make in MADE.items():
            with self.subTest(name):
                self.assertEqual([], checks.faults(make()))

    def test_it_is_the_same_twice(self):
        for name, make in MADE.items():
            self.assertTrue((make().points == make().points).all() and make().facets == make().facets, name)

    def test_turned_or_seen_in_a_mirror_it_is_still_whole(self):
        for other in (body().turned((1, 2, 0), 40), body().mirrored(), body().moved(3, 4, 5)):
            self.assertEqual([], checks.faults(other))
            self.assertAlmostEqual(checks.volume(other), checks.volume(body()), 6)

    def test_a_box_has_the_volume_of_a_box(self):
        self.assertAlmostEqual(checks.volume(forms.block(-4, 4, 0, 8, -3, 3)), 8 * 8 * 6)

    def test_a_branch_has_all_its_forks(self):
        fork = forms.Branch(((0, 0, 0), (2, 2, 0)), (0.4, 0.1), steps=1)
        made = forms.branched(forms.Branch(((0, 0, 0), (0, 5, 0), (0, 10, 2)), (1, 0.5, 0), ((0.3, fork), (0.6, fork))))
        self.assertEqual(3, len(checks.bodies(made)))
        self.assertEqual([], checks.faults(made))

    def test_sections_of_different_corners_are_refused(self):
        with self.assertRaises(ValueError):
            forms.loft([sections.round_(1, 4).tolist(), sections.round_(1, 6).tolist()])

    def test_an_outline_that_crosses_itself_is_refused(self):
        with self.assertRaises(ValueError):
            sections.triangles([(0, 0), (4, 4), (4, 0), (0, 4), (-1, 2)])


class Strips(unittest.TestCase):
    def test_a_form_that_bends_keeps_the_size_of_its_texels(self):
        least, most = charts.stretched(body())
        self.assertGreater(least, 0.97)
        self.assertLess(most, 1.03)

    def test_a_texel_knows_its_place_on_the_body(self):
        box = forms.block(-4, 4, 0, 8, -3, 3)
        east = charts.texels(box, 2)["east"]
        places = east.of(box.points)[east.inside]
        self.assertTrue(np.allclose(places[:, 0], 4))
        self.assertEqual((6 * 2) * (8 * 2), int((east.facet[1:-1, 1:-1] >= 0).sum()))

    def test_nothing_lies_over_another_on_the_picture(self):
        items = [(name, *size) for name, size in charts.sizes(body(), 2).items()]
        place, tall = charts.shelves(items, 64)
        taken = np.zeros((tall, 64), int)
        for name, w, h in items:
            x, y = place[name]
            taken[y:y + h, x:x + w] += 1
        self.assertEqual(1, taken.max())


class Bones(unittest.TestCase):
    def test_weights_are_a_whole_and_four_at_most(self):
        made = body([{"a": 1}, {"a": 2, "b": 2}, "b"])
        made = made.held(lambda p: {"a": 1, "b": 1, "c": 1, "d": 1, "e": 0.5})
        self.assertTrue(all(len(h) == 4 and abs(sum(h.values()) - 1) < 1e-9 for h in made.holds))

    def test_what_is_held_by_nothing_is_refused(self):
        with self.assertRaises(ValueError):
            body().held(lambda p: {"a": 0.0})

    def test_a_bend_shared_by_two_bones_keeps_its_volume(self):
        made = body(["a", {"a": 0.5, "b": 0.5}, "b"])
        turn = np.eye(4)
        turn[1:3, 1:3] = [[0.94, -0.34], [0.34, 0.94]]
        bent = checks.bent(made, checks.posed(made, {"a": np.eye(4), "b": turn}))
        self.assertGreater(bent["volume"], 0.8)


class Faults(unittest.TestCase):
    """Each fault is made on purpose, and told."""

    def told(self, mesh, rule):
        return rule in [name for name, _ in checks.faults(mesh)]

    def test_a_hole_a_facet_turned_and_a_body_inside_out_are_told(self):
        from dataclasses import replace
        box = forms.block(-4, 4, 0, 8, -3, 3)
        self.assertTrue(self.told(replace(box, facets=box.facets[1:]), "open"))
        first = box.facets[0]
        self.assertTrue(self.told(replace(box, facets=(replace(first, corners=first.corners[::-1], uv=first.uv[::-1]), *box.facets[1:])), "winding"))
        self.assertTrue(self.told(box.at(box.points * (-1, 1, 1)), "inside_out"))

    def test_texels_out_of_shape_and_strips_laid_twice_are_told(self):
        box = forms.block(-4, 4, 0, 8, -3, 3)
        self.assertTrue(self.told(box.at(box.points * (1, 2, 1)), "stretched"))
        shared = box + box.moved(20)
        self.assertTrue(self.told(shared, "overlap"))
        self.assertEqual([], checks.faults(shared, shared=box.strips))


class Places(unittest.TestCase):
    def test_what_is_inside_is_known(self):
        self.assertEqual([True, False, False], checks.inside([(0, 1, 5), (0, 9, 5), (30, 1, 5)], body()).tolist())

    def test_a_line_meets_the_skin_where_it_is(self):
        at, way = checks.struck(forms.block(-4, 4, 0, 8, -3, 3), (40, 5, 1), (-1, 0, 0))
        self.assertTrue(np.allclose(at, (4, 5, 1)) and np.allclose(way, (1, 0, 0)))
        self.assertIsNone(checks.struck(body(), (40, 99, 1), (-1, 0, 0)))


if __name__ == "__main__":
    unittest.main()
