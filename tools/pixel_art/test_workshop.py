"""The workshop's own tools: matters, faces that go round, several of one picture (`python -m unittest test_workshop`)."""
import unittest

import numpy as np
from PIL import Image

import craft
import materials
import studio
import variants
import views
from art import boulders, lodes, masonry
from art.forge import HEADS
from drawing.face import Face, merged, patches, shaded, strokes
from palette import to_oklch


def grey(field):
    return Image.fromarray(np.dstack([field.astype(np.uint8)] * 3 + [np.full((32, 32), 255, np.uint8)]), "RGBA")


def jump(at):
    """How much more a face changes over its edge than it does inside."""
    inside = [np.abs(np.diff(at.astype(float), axis=axis)).mean() for axis in (0, 1)]
    over = [np.abs(at[0].astype(float) - at[-1]).mean(), np.abs(at[:, 0].astype(float) - at[:, -1]).mean()]
    return max(a / b for a, b in zip(over, inside))


class Matters(unittest.TestCase):
    def test_tones_climb_from_edge_to_glint(self):
        for name, matter in materials.ALL.items():
            lights = [to_oklch(tone)[0] for tone in matter.tones]
            self.assertEqual(lights, sorted(lights), name)
            self.assertEqual(7, len(set(matter.tones)), name)

    def test_a_tool_and_a_block_are_one_matter(self):
        self.assertEqual(HEADS["iron"], materials.IRON.tones)
        plain = to_oklch(materials.IRON.plain)
        middle = to_oklch(materials.IRON.calm(2, 2)[2])
        self.assertAlmostEqual(plain[0], middle[0], delta=0.01)

    def test_calm_tones_are_as_far_apart_as_asked(self):
        for name, matter in materials.ALL.items():
            lights = [to_oklch(tone)[0] for tone in matter.calm(2, 2, 0.04)]
            self.assertTrue(all(0.03 < step < 0.05 for step in np.diff(lights)), (name, lights))

    def test_worn_by_nothing_is_itself_and_by_all_is_the_other(self):
        for share, like in ((0, materials.STONE), (1, materials.MOSS)):
            for one, two in zip(materials.STONE.worn_by(materials.MOSS, share).tones, like.tones):
                self.assertLess(max(abs(int(one[k:k + 2], 16) - int(two[k:k + 2], 16)) for k in (1, 3, 5)), 3)


class Faces(unittest.TestCase):
    def test_every_body_goes_round(self):
        for what in ("masses", "courses", "ridges"):
            for seed in (1, 2, 3):
                at = getattr(Face(seed), what)().rough().toned((15, 20, 30, 25, 10))
                # A joint may lie on the edge: three times is a seam, not a joint.
                self.assertLess(jump(at), 3, (what, seed))

    def test_the_same_seed_is_the_same_face(self):
        a, b, c = (Face(seed).masses().breaks().toned((20, 30, 30, 20)) for seed in (4, 4, 5))
        self.assertTrue((a == b).all())
        self.assertFalse((a == c).all())

    def test_no_patch_is_under_what_was_asked(self):
        at = Face(3).masses().rough(0.6, 0.5).toned((15, 20, 30, 25, 10), least=4)
        self.assertGreaterEqual(len(patches(at)[0]), 4)

    def test_merged_leaves_what_is_held(self):
        at = np.zeros((32, 32), int)
        at[5, 5] = at[20, 20] = 3
        held = np.zeros((32, 32), bool)
        held[5, 5] = True
        out = merged(at, 3, held)
        self.assertEqual((3, 0), (out[5, 5], out[20, 20]))

    def test_a_patch_over_the_edge_is_one(self):
        at = np.zeros((32, 32), int)
        at[0, 4] = at[31, 4] = at[30, 4] = 1
        self.assertEqual(3, len(patches(at)[0]))

    def test_marks_keep_off_each_other_and_off_what_rests(self):
        rest = np.zeros((32, 32), bool)
        rest[:16] = True
        # A mark takes a tone the face has: here 3, which one pixel shows.
        before = np.full((32, 32), 2)
        before[0, 0] = 3
        after = strokes(before, 1, 12, (3, 3), rest=rest)
        self.assertTrue((after[:16] == before[:16]).all())
        marks = [group for group in patches(after) if after[group[0]] == 3]
        self.assertGreater(len(marks), 3)
        self.assertLessEqual(max(map(len, marks)), 3)

    def test_shade_falls_outside_what_throws_it(self):
        mask = np.zeros((32, 32), bool)
        mask[10:14, 10:14] = True
        at = shaded(np.full((32, 32), 3), mask)
        self.assertTrue((at[mask] == 3).all())
        self.assertEqual((2, 2, 3), (at[14, 12], at[12, 14], at[9, 12]))


class Several(unittest.TestCase):
    def make(self, seed=1, tall=1, wide=1, many=0):
        return seed, tall, wide, many

    def test_what_is_held_never_changes_and_no_two_are_alike(self):
        told = variants.several(self.make, 6, range(1, 20), {"wide": 9}, tall=(1, 2, 3), wide=(1, 2), many=(4, 5))
        self.assertEqual({9}, {one["wide"] for one in told})
        self.assertEqual(6, len({tuple(sorted(one.items())) for one in told}))
        self.assertEqual({1, 2, 3}, {one["tall"] for one in told})
        self.assertEqual(told, variants.several(self.make, 6, range(1, 20), {"wide": 9}, tall=(1, 2, 3), wide=(1, 2), many=(4, 5)))

    def test_a_word_nobody_knows_is_refused(self):
        with self.assertRaises(ValueError):
            variants.several(self.make, 2, range(3), None, colour=(1, 2))

    def test_the_quietest_come_first(self):
        self.assertEqual([(0.0, 7), (1.0, 6)], variants.quietest(lambda seed, many: seed, lambda seed: abs(seed - 7), range(1, 8), 2, many=3))


class Measures(unittest.TestCase):
    def test_a_dot_on_a_plain_ground_is_counted_and_a_fine_grain_is_not(self):
        x, y = np.meshgrid(np.arange(32), np.arange(32))
        dot, grain = grey(100 + 60 * (np.hypot(x - 16, y - 16) < 4)), grey(100 + 60 * ((x + y) % 2))
        self.assertGreater(craft.counted(dot), craft.counted(grain) + 0.3)

    def test_a_line_runs_on_and_a_dot_does_not(self):
        x, y = np.meshgrid(np.arange(32), np.arange(32))
        self.assertGreater(craft.running(grey(100 + 60 * (y % 8 == 0))), craft.running(grey(100 + 60 * ((x * 7 + y * 13) % 11 == 0))) * 1.5)


class Boulders(unittest.TestCase):
    def test_each_study_is_whole_and_drawn_twice_the_same(self):
        for name, picture in boulders.PICTURES.items():
            with self.subTest(name):
                one = np.asarray(picture.draw())
                self.assertEqual((32, 32, 4), one.shape)
                self.assertTrue((one[..., 3] == 255).all())
                self.assertLessEqual(len({tuple(p) for row in one for p in row}), 16)


class Lodes(unittest.TestCase):
    def test_a_lode_is_met_again_in_the_next_block_and_is_not_one_drawing_in_every_rock(self):
        for rock in lodes.ROCKS:
            inside = lodes.along(lodes.moved(lodes.COPPER, rock), 1, 0) > 0
            self.assertTrue((inside[:, 0] & inside[:, -1]).any(), rock)
        for mineral in lodes.MINERALS:
            one, two = ((np.asarray(lodes.lode(mineral, rock))[:32] != np.asarray(lodes.ROCKS[rock]().image())).any(-1) for rock in ("stone", "tuff"))
            self.assertLess((one & two).sum() / (one | two).sum(), 0.7, mineral)

    def test_as_much_of_each_shows_as_of_an_ore(self):
        for mineral in lodes.MINERALS:
            rock = np.asarray(lodes.ROCKS["stone"]().image())
            share = (np.asarray(lodes.lode(mineral))[:32] != rock).any(-1).mean()
            self.assertTrue(0.15 < share < 0.45, (mineral, share))


class Masonry(unittest.TestCase):
    def test_bricks_are_met_again_in_the_next_block(self):
        for rock in masonry.ROCKS:
            at = masonry.laid(rock).numbers()
            # Every other course has a joint at the edge, and the brick of the others goes on over it.
            self.assertEqual([True, False, True, False], [bool((at[8 * row + 1:8 * row + 6, 31] == 0).all()) for row in range(4)], rock)

    def test_a_joint_is_darker_than_its_rock_by_as_much_in_all(self):
        for rock in masonry.ROCKS:
            tones = [to_oklch(tone)[0] for tone in masonry.Dressed(rock).tones]
            self.assertEqual(tones, sorted(tones), rock)
            self.assertGreater(tones[1] - tones[0], 0.05, rock)

    def test_every_form_of_every_rock_is_its_own_picture(self):
        drawn = {name: np.asarray(picture.draw()).tobytes() for name, picture in masonry.PICTURES.items()}
        self.assertEqual(len(drawn), len(set(drawn.values())))

    def test_cracks_and_figures_are_not_swept_away(self):
        for rock in masonry.ROCKS:
            self.assertGreater((masonry.cracked(rock).numbers() == 0).sum(), (masonry.laid(rock).numbers() == 0).sum() + 40, rock)
            face = masonry.chiseled(rock)
            self.assertLessEqual(int(face.numbers()[face.held].max()), 3, rock)


class Views(unittest.TestCase):
    def test_a_patch_cut_by_the_edge_of_a_block_is_not_called_one_of_two(self):
        field = np.full((32, 32), 90)
        field[[0, 1, 31, 30], 5] = 200
        field[10, 10:12] = 200
        self.assertEqual(2, views.faulty(grey(field), "block")[1]["a patch of two"])

    def test_every_view_of_an_item_a_block_and_a_strip(self):
        for name, asked in (("iron_sword", "held"), ("copper_ore", "eight")):
            picture = studio.chosen(name)
            image = picture.draw()
            tiles = views.every(image, picture.kind, studio.block_sheet.faces(name, {name: views.frame(image)})[0] if picture.kind == "block" else None)
            self.assertTrue(any(title.startswith(asked) for title, _ in tiles), name)
            self.assertEqual(1560, views.board(tiles).width)
        still, strip = grey(np.full((32, 32), 90)), Image.new("RGBA", (32, 64), (90, 90, 90, 255))
        strip.putpixel((3, 40), (255, 255, 255, 255))
        self.assertEqual(["frame 0: 0% moves", "frame 1: 0% moves"], [title for title, _ in views.onion(strip)])
        self.assertEqual(views.MIDDLE[3], views.onion(strip)[1][1].getpixel((18, 48))[3])
        self.assertEqual({}, {what: many for what, many in views.faulty(still, "block")[1].items() if many})

    def test_what_a_picture_says_may_change_is_what_its_maker_takes(self):
        for name, picture in studio.pictures().items():
            if picture.varies:
                with self.subTest(name):
                    self.assertEqual(3, len(variants.several(picture.varies[0], 3, range(1, 9), None, **picture.varies[1])))


if __name__ == "__main__":
    unittest.main()
