"""python -m unittest discover tools/pixel_art"""
import unittest

from PIL import Image

import crystal
import items
import organic
import stone
import studio
from clusters import doubled_corners, lone_pixels
from palette import WOOD, from_oklch, ramp, to_oklch
from preview import code, cube, sheet
from validation import faults


def plain(tone=(90, 90, 90, 255)):
    return Image.new("RGBA", (32, 32), tone)


class Palette(unittest.TestCase):
    def test_a_colour_comes_back_from_oklch(self):
        for tone in WOOD:
            self.assertEqual(from_oklch(*to_oklch(tone)), tone)

    def test_a_ramp_goes_from_dark_to_light(self):
        lights = [to_oklch(tone)[0] for tone in ramp("#6f7fd8")]
        self.assertEqual(lights, sorted(lights))


class Faults(unittest.TestCase):
    def test_a_doubled_corner_is_found_and_a_clean_slope_is_not(self):
        clean = items.line(items.blank(), (20, 5), (2, 2, 2), (-1, 0), (0, 1), "#ffffff")
        self.assertEqual(doubled_corners(clean), [])
        clean.putpixel((19, 6), (255, 255, 255, 255))
        self.assertTrue(doubled_corners(clean))

    def test_a_pixel_alone_is_lone_but_not_one_that_goes_on_past_the_edge(self):
        image = plain()
        image.putpixel((0, 5), (255, 0, 0, 255))
        image.putpixel((31, 5), (255, 0, 0, 255))
        self.assertEqual(len(lone_pixels(image)), 2)
        self.assertEqual(lone_pixels(image, wrap=True), [])

    def test_a_block_that_gets_lighter_to_one_side_has_a_seam(self):
        image = plain()
        for y in range(32):
            for x in range(32):
                image.putpixel((x, y), (60 + 3 * x,) * 3 + (255,))
        self.assertTrue(any("seam" in fault for fault in faults(image, "block")))
        self.assertEqual(faults(plain(), "block"), [])

    def test_an_item_cut_by_the_edge_and_an_empty_one_are_told(self):
        self.assertTrue(any("edge of the picture" in fault for fault in faults(plain(), "item")))
        self.assertEqual(faults(items.blank(), "item"), ["nothing is drawn"])


    def test_a_faint_grain_is_no_noise_and_a_strong_one_is(self):
        for step, told in ((3, False), (60, True)):
            image = plain()
            for y in range(0, 32, 2):
                for x in range(0, 32, 2):
                    image.putpixel((x, y), (90 + step,) * 3 + (255,))
            self.assertEqual(any("noise" in fault for fault in faults(image, "block")), told)


class Materials(unittest.TestCase):
    def test_each_is_the_same_twice_and_has_no_seam(self):
        grey = ramp("#808080", 3, 3, 0.05)
        for made in (lambda: stone.strata(grey[:4], 9), lambda: organic.clumps(grey[:6], 9),
                     lambda: stone.cobbles(grey[:6], [(8, 8, 8, 7, 10), (24, 8, 8, 7, -10), (0, 24, 8, 7, 5), (16, 24, 8, 8, 0)]),
                     lambda: crystal.bed(grey, [(0, 0, 9, 9, 9, 9), (16, 16, 9, 9, 9, 9), (31, 31, 4, 4, 4, 4, 2)])):
            self.assertEqual(made().cells, made().cells)
            self.assertFalse([fault for fault in faults(made().image(), "block") if "seam" in fault])


class Drawing(unittest.TestCase):
    def test_a_letter_with_no_tone_and_a_pixel_outside_are_refused(self):
        with self.assertRaises(ValueError):
            items.draw("a?", {"a": "#ffffff"})
        with self.assertRaises(ValueError):
            items.draw("aa", {"a": "#ffffff"}, at=(31, 0))


class Looking(unittest.TestCase):
    def test_a_study_goes_in_no_pack(self):
        with self.assertRaises(SystemExit):
            studio.install("study_moss", "AAAA", "one two three four five six")

    def test_the_code_changes_with_one_pixel_and_with_the_name(self):
        image = plain()
        other = image.copy()
        other.putpixel((3, 3), (91, 90, 90, 255))
        self.assertEqual(len({code(image, "a"), code(other, "a"), code(image, "b")}), 3)

    def test_a_sheet_is_made_of_both_kinds(self):
        for kind in ("item", "block"):
            self.assertEqual(sheet("x", plain(), kind, []).size, (1560, 860))

    def test_the_cube_shows_its_three_faces_whole(self):
        shown = cube(plain(), plain(), 6)
        self.assertEqual({tone for _, tone in shown.getcolors() if tone[3]},
                         {(90, 90, 90, 255), (72, 72, 72, 255), (54, 54, 54, 255)})
        self.assertEqual(shown.getbbox()[3], shown.height)

    def test_every_picture_was_looked_at_and_is_in_its_pack(self):
        self.assertEqual(studio.check(), 0)


if __name__ == "__main__":
    unittest.main()
