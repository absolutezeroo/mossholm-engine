"""What is drawn by parts is where it is said, and the same each time."""
import json
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

import craft
import profiles
import studio
from art.archery import ANTLER, DRAWS, WOODEN, bow
from art.forge import HEADS, SHAPES, hammer
from drawing import light, tidy
from drawing.canvas import Canvas
from drawing.paths import Limb, arc, bezier, smooth, spun, straight, traced
from drawing.shape import Shape, Sheet, far_from
from validation import crafted, faults

SHEET = Sheet(32)


class Shapes(unittest.TestCase):
    def test_a_polygon_holds_its_points_and_not_its_hollow(self):
        concave = SHEET.polygon((2, 2), (20, 2), (20, 20), (11, 8), (2, 20))
        for at in ((2, 2), (20, 2), (20, 20), (2, 20), (11, 8)):
            self.assertIn(at, concave)
        self.assertNotIn((11, 15), concave)
        self.assertEqual(len(SHEET.polygon((3, 3), (7, 3), (7, 6), (3, 6))), 20)

    def test_ovals_are_even_on_both_sides(self):
        for middle, wide in ((15, 9), (15.5, 10), (15, 3)):
            disc = SHEET.oval(middle, middle, wide)
            left, top, right, bottom = disc.box
            self.assertEqual((right - left + 1, bottom - top + 1), (wide, wide))
            self.assertEqual(disc, disc.mirrored().moved(round(2 * middle) - 31, 0))
            self.assertTrue(np.array_equal(disc.mask, disc.mask.T))

    def test_shapes_are_cut_crossed_and_hollowed(self):
        plate, hole = SHEET.box(4, 4, 15, 15), SHEET.oval(10, 10, 5)
        self.assertEqual(len(plate - hole), len(plate) - len(hole))
        self.assertEqual((plate - hole).holes(), hole)
        self.assertEqual((plate - hole).filled(), plate)
        self.assertEqual(plate ^ hole, plate - hole)
        self.assertEqual(plate & ~hole, plate - hole)
        self.assertEqual(plate.grown(2, corners=True).shrunk(2, corners=True), plate)
        self.assertEqual(len(plate.rim()), 44)
        self.assertTrue(plate.halo().mask[3, 8] and not (plate.halo() & plate))

    def test_nothing_comes_back_by_the_other_side(self):
        self.assertEqual(SHEET.box(28, 0, 31, 3).moved(3, 0), SHEET.box(31, 0, 31, 3))
        self.assertFalse(SHEET.box(0, 0, 3, 3).moved(-40, 0))

    def test_two_sheets_do_not_mix(self):
        with self.assertRaisesRegex(ValueError, "two sheets"):
            _ = SHEET.box(0, 0, 3, 3) | Sheet(16).box(0, 0, 3, 3)

    def test_pieces_ends_and_depth(self):
        two = SHEET.box(0, 0, 9, 9) | SHEET.box(20, 20, 24, 24)
        self.assertEqual([len(part) for part in two.parts()], [100, 25])
        self.assertEqual(SHEET.line((3, 3), (12, 7)).ends(), SHEET.pixels((3, 3), (12, 7)))
        self.assertEqual(two.deep()[22, 22], 3)
        self.assertEqual(far_from(SHEET.pixels((0, 0)))[4, 3], 5)

    def test_a_shape_is_never_changed(self):
        with self.assertRaises(ValueError):
            SHEET.box(0, 0, 3, 3).mask[0, 0] = False


class Curves(unittest.TestCase):
    def test_a_curve_goes_through_its_points(self):
        points = [(4, 29), (8, 23), (15, 16), (20, 9), (21, 1)]
        curve = smooth(points)
        for point in points:
            self.assertLess(np.hypot(*(curve - point).T).min(), 1e-6)
        for bend in (bezier(*points[:3]), straight(points)):
            self.assertTrue(np.allclose(bend[0], points[0]))
        self.assertTrue(np.allclose(np.hypot(*(arc(10, 10, 6, 0, 270) - 10).T), 6))

    def test_a_line_touches_itself_and_doubles_no_corner(self):
        rng = np.random.default_rng(7)
        for _ in range(60):
            places = traced(smooth(rng.uniform(2, 29, (4, 2))))
            steps = np.abs(np.diff(places, axis=0))
            self.assertEqual(steps.max(), 1)
            for (x0, y0), (x1, y1), (x2, y2) in zip(places, places[1:], places[2:]):
                self.assertFalse(abs(x0 - x2) == 1 and abs(y0 - y2) == 1 and (x1 == x0 or y1 == y0), places)

    def test_a_width_is_so_many_pixels(self):
        for wide in (1, 2, 3, 4, 5, 6):
            for ends in ([(15, 5), (15, 26)], [(5, 15), (26, 15)]):
                mask = Limb(ends, [wide, wide]).drawn(SHEET).shape.mask
                self.assertEqual(mask[15].sum() if ends[0][0] == 15 else mask[:, 15].sum(), wide)

    def test_a_limb_that_tapers_to_nothing_stays_whole(self):
        rng = np.random.default_rng(3)
        for _ in range(40):
            drawn = Limb(rng.uniform(4, 27, (3, 2)), [5, 3, 0.5]).drawn(SHEET)
            self.assertEqual(len(drawn.shape.parts()), 1)

    def test_where_a_pixel_is_on_its_limb(self):
        grain = Limb([(15, 28), (15, 4)], [7, 7]).drawn(SHEET)
        # Going up, the right is the right.
        self.assertGreater(grain.across[16, 17], 0.5)
        self.assertLess(grain.across[16, 13], -0.5)
        self.assertAlmostEqual(grain.along[16, 15], 0.5)
        self.assertAlmostEqual(grain.far[10, 15], 18)
        self.assertTrue(np.allclose(grain.way[16, 15], (0, -1)))

    def test_a_fork_is_part_of_it(self):
        beam = Limb([(15, 28), (15, 4)], [5, 3])
        beam.fork(0.5, [(22, 12)], [3, 1]).fork(0.5, [(26, 16)], [2, 1])
        grain = beam.drawn(SHEET, crotch=1)
        self.assertEqual(len(beam.limbs()), 3)
        self.assertEqual(set(np.unique(grain.limb[grain.shape.mask])), {0, 1, 2})
        self.assertEqual(len(grain.shape.parts()), 1)

    def test_a_sawn_end_is_cut_across(self):
        round_, sawn = (Limb([(15, 25), (15, 8)], [6, 6], sawn=sawn).drawn(SHEET).shape.box for sawn in (False, True))
        self.assertEqual((sawn[1], sawn[3]), (8, 25))
        self.assertGreater(round_[3], 25)

    def test_a_shape_drawn_another_way_has_a_grain_too(self):
        blade = SHEET.polygon((10, 28), (20, 28), (15, 4))
        grain = spun(SHEET, blade, (15, 28), (15, 4))
        self.assertLess(grain.across[24, 12], 0)
        self.assertGreater(grain.across[24, 18], 0)
        self.assertGreater(grain.half[26, 15], grain.half[10, 15])


    def test_a_limb_thin_at_both_ends_is_not_a_bow_with_its_string(self):
        shape = Limb([(4, 20), (16, 8), (28, 20)], [1, 5, 1]).drawn(Sheet(32)).shape
        self.assertFalse(shape.holes())
        self.assertNotIn((16, 20), shape)


class Light(unittest.TestCase):
    def test_it_comes_from_the_upper_left(self):
        for ends, lit, dark in (([(15, 28), (15, 4)], (12, 16), (18, 16)), ([(4, 15), (28, 15)], (16, 12), (16, 18))):
            on = light.rounded(Limb(ends, [8, 8]).drawn(SHEET))
            self.assertGreater(on[lit[1], lit[0]], on[dark[1], dark[0]])
        on = light.bevelled(SHEET.box(6, 6, 25, 25))
        self.assertGreater(on[6, 15], on[15, 15])
        self.assertGreater(on[15, 15], on[25, 15])

    def test_few_cuts_make_few_tones(self):
        self.assertEqual(light.banded(np.array([-1, 0.1, 0.5, 1]), (0.1, 0.6), first=2).tolist(), [2, 3, 3, 4])


class Inflated(unittest.TestCase):
    def test_a_body_is_light_towards_the_light_and_each_lobe_has_its_own_swell(self):
        sheet = Sheet(32)
        ball = light.inflated(sheet.oval(15.5, 15.5, 24))
        self.assertGreater(ball[9, 9], ball[15, 15])
        self.assertGreater(ball[15, 15], ball[22, 22])
        two = light.inflated(sheet.oval(8, 16, 13) | sheet.oval(23, 16, 13))
        self.assertGreater(two[13, 20], two[19, 11])
        self.assertAlmostEqual(two[13, 5], two[13, 20], places=2)


class Layers(unittest.TestCase):
    RED, BLUE = ("#200000", "#800000", "#ff0000"), ("#000020", "#000080", "#0000ff")

    def canvas(self):
        canvas = Canvas(8)
        canvas.layer("red", self.RED).paint(canvas.box(1, 1, 5, 5), 1)
        canvas.layer("blue", self.BLUE).paint(canvas.box(4, 4, 7, 7), 2)
        return canvas

    def test_the_last_is_in_front_and_has_only_the_colours_of_its_ramp(self):
        image = self.canvas().image()
        self.assertEqual(image.getpixel((5, 5)), (0, 0, 255, 255))
        self.assertEqual(image.getpixel((0, 0)), (0, 0, 0, 0))
        canvas = self.canvas()
        canvas["blue"].shown = False
        self.assertEqual(canvas.image().getpixel((5, 5)), (128, 0, 0, 255))
        self.assertEqual(self.canvas().image(only={"red"}), canvas.image())

    def test_shade_moves_tones_and_mixes_nothing(self):
        canvas = self.canvas()
        canvas.veil("shade").shift(canvas.box(0, 0, 7, 7), -1)
        self.assertEqual(canvas.image().getpixel((1, 1)), (32, 0, 0, 255))
        self.assertEqual(canvas.image().getpixel((7, 7)), (0, 0, 128, 255))
        self.assertEqual(canvas.image().getpixel((0, 0))[3], 0, "no shade on nothing")
        canvas["shade"].shift(canvas.box(0, 0, 7, 7), -9)
        self.assertEqual(canvas.image().getpixel((7, 7)), (0, 0, 32, 255), "no darker than its ramp")

    def test_what_is_held_does_not_change(self):
        canvas = self.canvas()
        red = canvas["red"].hold(canvas.pixels((2, 2)))
        red.paint(canvas.box(0, 0, 7, 7), 2).shift(canvas.box(0, 0, 7, 7), -2).clear(canvas.box(0, 0, 3, 3))
        self.assertEqual(red.tone[2, 2], 1)
        self.assertTrue(np.isnan(red.tone[1, 1]))

    def test_a_layer_within_another_shows_nowhere_else(self):
        canvas = self.canvas()
        canvas.layer("rust", self.BLUE, within="red").paint(canvas.box(0, 0, 7, 7), 1)
        self.assertEqual(canvas["rust"].shape, canvas["red"].shape)

    def test_a_grid_goes_over_what_was_computed(self):
        canvas = self.canvas()
        canvas["red"].letters("a.\nxb", {"a": 2, "b": 0}, (2, 2))
        self.assertEqual([canvas["red"].tone[2, 2], canvas["red"].tone[2, 3], canvas["red"].tone[3, 3]], [2, 1, 0])
        self.assertNotIn((2, 3), canvas["red"].shape)

    def test_names(self):
        canvas = self.canvas()
        with self.assertRaisesRegex(ValueError, "two layers named red"):
            canvas.layer("red", self.RED)
        with self.assertRaisesRegex(KeyError, "red, blue"):
            canvas["green"]
        canvas.layer("under", self.BLUE, under="red")
        self.assertEqual([name for name, *_ in canvas.steps()], ["under", "red", "blue"])


class Tidy(unittest.TestCase):
    def test_a_corner_that_only_fills_is_told(self):
        stairs = SHEET.pixels((5, 5), (6, 5), (6, 6), (7, 6), (7, 7))
        self.assertEqual(len(tidy.doubled(stairs)), 3)
        self.assertFalse(tidy.doubled(SHEET.line((5, 5), (12, 9))))
        self.assertFalse(tidy.doubled(SHEET.box(5, 5, 9, 9)))

    def test_a_step_that_breaks_the_run_is_told(self):
        rows = {x: y for y, (start, end) in enumerate(((0, 2), (2, 4), (4, 9), (9, 11), (11, 13))) for x in range(start, end)}
        broken = SHEET.where(SHEET.y >= np.array([8 - rows.get(x, 4) for x in range(32)])[None, :]) & SHEET.box(0, 0, 12, 20)
        self.assertTrue(any(long == 5 for _, _, long, _, _ in tidy.uneven(broken)))
        self.assertEqual(tidy.uneven(SHEET.polygon((0, 20), (20, 10), (20, 20))), [])

    def test_a_lone_pixel_is_gathered_only_when_asked(self):
        canvas = Canvas(8)
        layer = canvas.layer("one", Layers.RED).paint(canvas.box(0, 0, 7, 7), 1).paint(canvas.pixels((3, 3), (6, 6)), 2)
        self.assertEqual(tidy.lone(layer), canvas.pixels((3, 3), (6, 6)))
        self.assertEqual(tidy.gathered(layer, but=canvas.pixels((6, 6))), canvas.pixels((3, 3)))
        self.assertEqual((layer.tone[3, 3], layer.tone[6, 6]), (1, 2))


class Craft(unittest.TestCase):
    def picture(self, rows, **tones):
        px = np.zeros((32, 32, 4), np.uint8)
        for y, row in enumerate(rows):
            for x, letter in enumerate(row):
                if letter in tones:
                    px[y + 4, x + 4] = (*(tones[letter],) * 3, 255)
        return Image.fromarray(px)

    def test_runs_that_end_together_are_told_and_shifted_ones_are_not(self):
        self.assertGreater(craft.stacked(self.picture(["aaaaa", "bbbbb"], a=60, b=120)), 0)
        self.assertEqual(craft.stacked(self.picture(["aaaaa.", ".bbbbb"], a=60, b=120)), 0)

    def test_a_curve_that_stutters_is_told_and_an_even_one_is_not(self):
        def stairs(*longs):
            canvas, x = Sheet(32), 2
            shape = canvas.none()
            for k, long in enumerate(longs):
                shape = shape | canvas.box(x, 4 + k, x + long - 1, 30)
                x += long
            return Image.fromarray(np.dstack([np.full((32, 32, 3), 90, np.uint8), shape.mask * np.uint8(255)]))
        self.assertEqual(craft.jagged(stairs(1, 2, 3, 4, 5, 6)), 0)
        self.assertGreater(craft.jagged(stairs(3, 1, 4, 1, 4, 1, 3)), 0.1)

    def test_crumbs_are_swept_into_what_they_touch(self):
        canvas = Canvas(16)
        layer = canvas.layer("one", ("#101010", "#808080", "#f0f0f0")).paint(canvas.box(2, 2, 12, 12), 1).paint(canvas.pixels((5, 5), (6, 5), (9, 9)), 2)
        self.assertGreater(craft.crumbs(canvas.image()), 0)
        self.assertEqual(len(tidy.swept(layer, but=canvas.pixels((9, 9)))), 2)
        self.assertEqual(layer.tone[9, 9], 2)
        tidy.swept(layer)
        self.assertEqual(craft.crumbs(canvas.image()), 0)

    def test_a_part_throws_its_shadow_away_from_the_light_alone(self):
        canvas = Canvas(16)
        canvas.layer("under", ("#101010", "#505050", "#a0a0a0")).paint(canvas.box(0, 0, 15, 15), 2)
        canvas.layer("over", ("#ff0000",)).paint(canvas.box(5, 5, 8, 8), 0)
        canvas.shaded_by("over", by=-1)
        tone = canvas["under"].tone
        self.assertEqual((tone[9, 7], tone[7, 9], tone[4, 7], tone[7, 4]), (1, 1, 2, 2))

    def test_the_tools_are_as_clean_as_what_they_are_measured_by(self):
        told = {f"{of} {name}": [fault.rule for fault in crafted(make(of).image())] for of in HEADS for name, make in SHAPES.items()} | {"hammer": [f.rule for f in crafted(hammer().image())]}
        self.assertEqual({name: rules for name, rules in told.items() if "crumbled" in rules}, {})


class Studies(unittest.TestCase):
    def test_each_is_the_same_twice_and_keeps_to_its_sheet(self):
        drawn = {name: picture for name, picture in studio.pictures().items() if picture.parts}
        self.assertGreater(len(drawn), 8)
        for name, picture in drawn.items():
            image = picture.draw()
            self.assertEqual(studio.digest(image), studio.digest(picture.draw()), name)
            # A handful of seeds is a handful; everything else is one thing.
            self.assertEqual(len(profiles.outline(image).parts()), 6 if name.endswith("seeds") else 1, name)

    def test_kin_are_not_one_drawing(self):
        for family in ("study_antler_", "study_axe_"):
            shapes = [profiles.outline(picture.draw()) for name, picture in studio.pictures().items() if name.startswith(family)]
            for k, one in enumerate(shapes):
                for other in shapes[k + 1:]:
                    self.assertLess(profiles.overlap(one, other), profiles.SAME)


class Bows(unittest.TestCase):
    def test_a_drawn_bow_is_the_one_at_rest(self):
        for bow in (WOODEN, ANTLER):
            lengths, limbs, before = [], [], 0.0
            for draw in DRAWS:
                points, string = bow.held(draw)
                x, y = points[-1]
                lengths.append(np.hypot(x - string, y - string))
                limbs.append(np.hypot(*np.diff(np.array(points), axis=0).T).sum())
                self.assertEqual(points[0], (bow.grip, bow.grip))
                # Nearer the line of the arrow each time it is drawn farther.
                self.assertTrue(draw is None or x - y < before)
                before = x - y
            self.assertLess(max(lengths) - min(lengths), 0.05)
            self.assertLess(max(limbs) - min(limbs), 0.05)

    def test_its_grip_stays_in_the_hand(self):
        for horn in (False, True):
            grips = [bow(draw, horn)["grip"].shape for draw in DRAWS]
            for one in grips[1:]:
                self.assertGreater(profiles.overlap(grips[0], one), 0.85)


class Profiles(unittest.TestCase):
    def test_what_was_accepted_is_in_its_family_and_an_odd_one_is_told(self):
        held, _ = profiles.references()
        for name, image in held.items():
            if profiles.family(name) == "tool":
                self.assertEqual(profiles.apart(image, "tool"), [], name)
        told = {key for key, _ in profiles.apart(Image.fromarray(np.full((32, 32, 4), 255, np.uint8)), "tool")}
        self.assertIn("fill", told)

    def test_no_study_is_among_the_references(self):
        studies = {name for name, picture in studio.pictures().items() if not picture.path}
        self.assertFalse(studies & set(profiles.read(profiles.APPROVED)["items"]))

    def test_a_changed_picture_is_no_reference_any_more(self):
        kept, profiles.APPROVED = profiles.APPROVED, Path(tempfile.mkdtemp()) / "approved.json"
        try:
            profiles.APPROVED.write_text(json.dumps({"version": 1, "items": {"iron_axe": "another", "no_such": "x"}}))
            self.assertEqual(profiles.references(), ({}, ["iron_axe", "no_such"]))
        finally:
            profiles.APPROVED = kept

    def test_a_small_picture_enlarged_is_told(self):
        axe = profiles.references()[0]["iron_axe"]
        large = axe.resize((16, 16), Image.Resampling.NEAREST).resize((32, 32), Image.Resampling.NEAREST)
        self.assertIn("enlarged", {fault.rule for fault in faults(large, "item")})
        self.assertNotIn("enlarged", {fault.rule for fault in faults(axe, "item")})


if __name__ == "__main__":
    unittest.main()
