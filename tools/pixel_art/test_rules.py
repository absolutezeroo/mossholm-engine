"""What is measured finds what is wrong, and lets go what only looks so."""
import dataclasses
import json
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

import alike
import block_sheet
import catalogue
import matters
import reviews
import ron
import stone
import studio
import voxels
from palette import ramp
from rules import RULES, Excuse, Fault, judge
from validation import faults, warnings

GREY = ramp("#808080", 3, 3, 0.05)


def face(tones):
    """A face of these lights, 32 by 32."""
    grey = np.clip(np.asarray(tones), 0, 255).astype(np.uint8)
    return Image.fromarray(np.dstack([grey] * 3 + [np.full_like(grey, 255)]), "RGBA")


def names(image, kind="block"):
    return {fault.rule for fault in faults(image, kind)}


class Faults(unittest.TestCase):
    def test_each_rule_of_a_block_finds_what_it_is_for(self):
        y, x = np.mgrid[:32, :32]
        noise = np.random.default_rng(1).choice((70, 100, 130, 160), (32, 32))
        spot = np.where((x - 16) ** 2 + (y - 16) ** 2 < 60, 190, 90)
        for rule, image in (("isolated_pixels", face(noise)), ("visible_seam", face(40 + 5 * x)), ("repeated_landmark", face(spot)),
                            ("excessive_palette", face(60 + 3 * x))):
            self.assertIn(rule, names(image), rule)
        self.assertEqual(names(Image.new("RGBA", (32, 32))), {"nothing_drawn"})

    def test_what_only_looks_wrong_is_let_go(self):
        y, x = np.mgrid[:32, :32]
        # Planks have a joint on the edge; bricks too; a drawn face has a stain in its middle, and a frame.
        planks = np.where(y % 8 == 7, 70, 110)
        frame = np.where((x < 3) | (x > 28) | (y < 3) | (y > 28), 60, 150)
        self.assertEqual(names(face(planks)), set())
        self.assertEqual(names(face(frame), "face"), set())
        # A joint on the edge, darker than the others, is how planks are laid; on raw stone it is a seam. Holes are no stains.
        joint = face(np.select([y == 31, y == 0, y % 8 == 7], [60, 128, 76], 110))
        self.assertEqual([[f.rule for f in faults(joint, "block", name)] for name in ("oak_planks", "a_rock")], [[], ["visible_seam"]])
        leaves = face(np.full((32, 32), 120))
        leaves.paste((0, 0, 0, 0), (4, 4, 14, 14))
        self.assertEqual(names(leaves), set())

    def test_a_warning_is_of_a_matter(self):
        plain, loud = face(np.full((32, 32), 120)), face(np.where(np.mgrid[:32, :32][0] // 4 % 2, 30, 220))
        self.assertIn("insufficient_contrast", {f.rule for f in warnings(plain, "some_ore")})
        self.assertIn("excessive_contrast", {f.rule for f in warnings(loud, "some_sand")})
        # A plain cloth is right, and nothing is asked of a matter nobody knows.
        self.assertNotIn("insufficient_contrast", {f.rule for f in warnings(plain, "white_wool")})
        self.assertEqual(warnings(loud, "a_thing"), [])

    def test_a_slope_is_told_and_a_dark_bed_of_rock_is_not(self):
        y, _ = np.mgrid[:32, :32]
        self.assertIn("artificial_gradient", {f.rule for f in warnings(face(60 + 4 * y), "some_rock")})
        self.assertNotIn("artificial_gradient", {f.rule for f in warnings(stone.strata(GREY[:4], 5).image(), "some_rock")})


class Judged(unittest.TestCase):
    def test_an_excuse_covers_its_rule_as_far_as_it_says_and_no_other(self):
        told = [Fault("excessive_palette", "18 colours", 18), Fault("isolated_pixels", "noise", 0.2)]
        kept = Excuse("excessive_palette", "four matters at once", most=18)
        self.assertEqual([f.rule for f in judge(told, (kept,))[0]], ["isolated_pixels"])
        self.assertEqual(len(judge([Fault("excessive_palette", "19 colours", 19)], (kept,))[0]), 1)
        self.assertEqual(judge([], (kept,))[2], [kept])

    def test_an_excuse_of_one_part_hides_no_other(self):
        beard = Excuse("into_the_ground", "it goes in the grass", most=0.1, at="beard")
        told = [Fault("into_the_ground", "the beard", 0.05, "beard"), Fault("into_the_ground", "a hoof", 0.05, "front_r")]
        self.assertEqual([f.at for f in judge(told, (beard,))[0]], ["front_r"])

    def test_a_rule_that_is_not_there_and_an_excuse_without_a_reason_are_refused(self):
        for wrong in (lambda: Fault("ugly", "it is"), lambda: Excuse("ugly", "it is meant so"), lambda: Excuse("isolated_pixels", "meant")):
            self.assertRaises(ValueError, wrong)

    def test_a_warning_lets_in_and_a_fault_does_not(self):
        blocks, warns, _ = judge([Fault("too_alike", "the same", 0.9), Fault("visible_seam", "a seam", 2)])
        self.assertEqual(([f.rule for f in blocks], [f.rule for f in warns]), (["visible_seam"], ["too_alike"]))

    def test_each_rule_says_why(self):
        self.assertFalse([name for name, rule in RULES.items() if len(rule.why.split()) < 4 or not rule.of])


class Alike(unittest.TestCase):
    def test_another_colour_or_another_place_is_the_same_drawing_and_another_seed_is_not(self):
        one = stone.strata(GREY[:4], 5)
        same = stone.strata(ramp("#8a5a30", 3, 3, 0.05)[:4], 5).image()
        moved = Image.fromarray(np.roll(np.array(one.image()), (7, 11), (0, 1)))
        made = alike.pattern(one.image())
        self.assertGreater(alike.alike(made, alike.pattern(same)), 0.95)
        self.assertGreater(alike.alike(made, alike.pattern(moved)), 0.99)
        self.assertLess(alike.alike(made, alike.pattern(stone.strata(GREY[:4], 6).image())), 0.5)

    def test_the_woods_are_eight_drawings(self):
        """They were one in eight colours."""
        from art.woods import PICTURES
        made = {name: alike.pattern(picture.draw(), name) for name, picture in PICTURES.items()}
        names = list(made)
        close = [(one, other) for k, one in enumerate(names) for other in names[k + 1:] if alike.alike(made[one], made[other]) >= alike.SAME]
        self.assertEqual(close, [])

    def test_an_ore_has_a_drawing_of_its_own_in_each_rock(self):
        """Each was one in six colours."""
        from art.rocks import PICTURES
        made = {name: alike.pattern(picture.draw(), name) for name, picture in PICTURES.items()}
        names = list(made)
        close = [(one, other) for k, one in enumerate(names) for other in names[k + 1:] if alike.alike(made[one], made[other]) >= alike.SAME]
        self.assertEqual(close, [])

    def test_a_relief_joins_itself_and_goes_from_light_to_dark_by_a_tone(self):
        import relief
        hump, _, joint = relief.lumps(relief.seeds(3, 4))
        light = relief.lit(relief.soft(np.minimum(joint, 1.5) + 4 * hump, 0.5))
        across = np.abs(light - np.roll(light, 1, 1)).mean(axis=0)
        self.assertLess(across[0], 1.6 * across.mean())
        at = np.array(relief.toned(light, GREY[:5], (10, 20, 40, 20, 10)).cells)
        steps = np.abs(at - np.roll(at, 1, 1))
        self.assertLess((steps > 2).mean(), 0.06)
        self.assertEqual(sorted(np.unique(at)), [0, 1, 2, 3, 4])

    def test_the_grass_of_a_side_is_that_of_its_top_and_hangs_from_all_of_its_edge(self):
        from art.soils import GRASS, PICTURES
        side = np.asarray(PICTURES["grass_block_side_overlay"].draw())
        self.assertTrue((side[:4, :, 3] == 255).all())
        self.assertEqual(set(np.unique(side[..., 3])), {0, 255})
        seen = {"#%02x%02x%02x" % tuple(pixel[:3]) for pixel in side[side[..., 3] > 0]}
        self.assertLessEqual(seen, set(GRASS))
        # Nothing floats: what is under a hole is a hole.
        self.assertTrue((np.diff(side[..., 3].astype(int), axis=0) <= 0).all())

    def test_the_ground_keeps_the_colour_of_what_lies_beside_it(self):
        """The tint of the biomes was made for the grass that was there before."""
        from art.soils import PICTURES
        for name, was in {"dirt": (132, 95, 66), "coarse_dirt": (122, 87, 61), "podzol_top": (91, 63, 24), "podzol_side": (121, 87, 57),
                          "grass_block_top": (148, 148, 148), "sand": (219, 207, 163), "gravel": (131, 126, 125)}.items():
            mean = np.asarray(PICTURES[name].draw())[..., :3].reshape(-1, 3).mean(axis=0)
            self.assertLess(np.abs(mean - was).max(), 6, name)

    def test_earth_is_always_the_same_and_its_shade_never_covers_a_clod(self):
        import soil
        tones = {"#": "#000000", ".": "#808080", "o": "#ffffff"}
        clods, none = (("oo", "oo", "##"),), ((("o",),), 0)
        one, again = (np.asarray(soil.lettered(soil.strewn(clods, (((("##",),), 9),), none, 3), tones)) for _ in range(2))
        self.assertTrue((one == again).all())
        bare = np.asarray(soil.lettered(soil.strewn((("oo", "oo"),), (), none, 3), tones))
        self.assertTrue((one[bare[..., 0] == 255][:, 0] == 255).all())

    def test_the_side_of_podzol_is_its_top_then_earth(self):
        from art.soils import PICTURES
        side, top, earth = (np.asarray(PICTURES[name].draw()) for name in ("podzol_side", "podzol_top", "dirt"))
        self.assertTrue((side[:5] == top[:5]).all())
        self.assertTrue((side[12:] == earth[12:]).all())

    def test_a_crown_has_holes_and_its_leaves_are_parted_by_the_dark(self):
        from art.leaves import CROWNS, PICTURES
        for tree in CROWNS:
            picture = np.asarray(PICTURES[f"{tree}_leaves"].draw())
            full = picture[..., 3] > 0
            self.assertTrue(0.05 < 1 - full.mean() < 0.45, tree)
            self.assertEqual(set(np.unique(picture[..., 3])), {0, 255})
            self.assertTrue((picture[full][:, 0] == picture[full][:, 1]).all(), "grey, for the block tints it")
            # None of its edges is bare: laid again and again it would be a grid.
            self.assertTrue(all(line.any() for line in (full[0], full[-1], full[:, 0], full[:, -1])), tree)

    def test_a_tree_grows_as_its_program_says(self):
        import trees
        self.assertEqual([cell for cell, _ in trees.cells_of("u[e]u")], [(0, 0, 0), (0, 1, 0), (1, 1, 0), (0, 2, 0)])
        kind = {"taper": 1, "limb_radius": 7, "cover": {"around": 1, "radius": 1, "height": 0, "skip": 0.0}}
        wood, leaves = trees.grown(kind, "u[e]u")
        self.assertEqual(wood, {(0, 0, 0): 2, (0, 1, 0): 2, (1, 1, 0): 1, (0, 2, 0): 1})
        self.assertIn((2, 1, 0), leaves)
        self.assertNotIn((0, 1, 0), leaves)
        self.assertNotIn((0, 3, 0), leaves)

    def test_a_gleam_touches_the_metal_alone_and_leaves_it_as_it_was(self):
        import film
        from art.lodes import PICTURES
        from art.rocks import GLEAMS, ROCKS
        for mineral, gleam in GLEAMS.items():
            picture = PICTURES[f"{mineral}_ore"]
            strip, rock = np.asarray(picture.draw()).reshape(-1, 32, 32, 4).astype(int), np.asarray(ROCKS["stone"]().image())
            self.assertEqual(len(strip), gleam.frames + 1)
            played = film.steps(picture.meta)
            self.assertEqual({frame for frame, _ in played}, set(range(len(strip))))
            # The rest does not fade: it goes from the first frame to itself.
            self.assertEqual(played[:2], [(0, gleam.rest_ms), (0, gleam.frame_ms)])
            bare = (strip[0] == rock).all(axis=-1)
            for frame in strip[1:]:
                changed = (frame != strip[0]).any(axis=-1)
                self.assertTrue(changed.any(), mineral)
                # But for the arms of a spark, which go two pixels out.
                self.assertLess((changed & bare).sum(), 20, mineral)

    def test_a_vein_runs_on_through_the_next_block(self):
        from art.rocks import VEINS
        for rock, veins in VEINS.items():
            ends = [path[k][:2] for path in veins for k in (0, -1)]
            left, right = (sorted(y for x, y in ends if x == side) for side in (0, 32))
            top, under = (sorted(x for x, y in ends if y == side) for side in (0, 32))
            self.assertTrue(left == right and top == under and left + top, rock)

    def test_two_faces_of_one_frame_are_not_one_drawing(self):
        y, x = np.mgrid[:32, :32]
        edge = (x < 4) | (x > 27) | (y < 4) | (y > 27)
        level, upright = (face(np.where(edge, 20, np.where(way // 3 % 2, 110, 140))) for way in (y, x))
        self.assertGreater(alike.alike(alike.pattern(level), alike.pattern(upright)), 0.8)
        self.assertLess(alike.alike(alike.pattern(level, "a_log_top"), alike.pattern(upright, "a_log_top")), 0.4)

    def test_a_lamp_lit_is_the_lamp_and_a_plain_face_has_no_drawing(self):
        self.assertEqual(alike.root("redstone_lamp_on"), alike.root("redstone_lamp"))
        self.assertIsNone(alike.pattern(face(np.full((32, 32), 90))))


class Ron(unittest.TestCase):
    def test_what_the_packs_write_is_read(self):
        said = ron.read('// a word\n(a: all("x"), b: {"k": [1, -2.5, true]}, c: (1, 2), d: Some(up), e: None, f: r#"a "b""#, g: (p: 1,),)')
        self.assertEqual(said, {"a": ("all", ["x"]), "b": {"k": [1, -2.5, True]}, "c": [1, 2], "d": "up", "e": None, "f": 'a "b"', "g": {"p": 1}})
        for wrong in ("(a: 1", "(a 1)", "[1 2]", "(a: 1) 2", "§"):
            self.assertRaises(ValueError, ron.read, wrong)

    def test_every_look_of_a_block_of_the_pack_is_read(self):
        looks = catalogue.looks()
        self.assertEqual(len(looks), len(list((studio.REPO / catalogue.PACK / "assets/blocks").glob("*.ron"))))
        grass = looks["grass_block"]
        self.assertEqual((grass.faces["up"], grass.over["north"][0]), ("grass_block_top", "grass_block_side_overlay"))
        self.assertEqual(catalogue.uses("dirt")[0].block, "dirt")


class Voxels(unittest.TestCase):
    def test_blocks_turn_as_in_the_game(self):
        """The values the shader and the mesher are pinned to."""
        import re
        text = (studio.REPO / "crates/game_client/src/terrain/block_uv.wesl").read_text(encoding="utf-8")
        pinned = re.findall(r"pinned: \((-?\d+), (-?\d+), (-?\d+)\) -> (\d)", text)
        self.assertGreater(len(pinned), 10)
        for x, y, z, turns in pinned:
            self.assertEqual(int(voxels.quarter_turns(int(x), int(y), int(z))), int(turns))

    def test_the_light_is_that_of_the_game(self):
        import re
        text = (studio.REPO / "crates/game_client/src/shading.rs").read_text(encoding="utf-8")
        said = {name: float(value) for name, value in re.findall(r"^\s+(\w+): ([\d.]+),$", text, re.M)}
        self.assertEqual([said[k] for k in ("east_west", "top", "bottom", "north_south", "ao_min", "ao_exponent")],
                         [*voxels.BRIGHT[[0, 2, 3, 4]], voxels.AO_LEAST, voxels.AO_POWER])

    def test_a_mip_keeps_the_light_and_the_holes(self):
        chequer = np.indices((32, 32)).sum(0) % 2
        half = voxels.mips(face(255 * chequer))[1]
        self.assertAlmostEqual(float(half[..., 0].mean()), 0.5, delta=0.01)
        kept = [(level[..., 3] >= voxels.CUTOFF).mean() for level in voxels.mips(block_sheet.texture("oak_leaves"))[:4]]
        self.assertLess(max(kept) - min(kept), 0.15)

    def test_what_is_seen_is_the_face_that_is_looked_at(self):
        red, blue = face(np.zeros((32, 32))), face(np.zeros((32, 32)))
        red.paste((255, 0, 0, 255), (0, 0, 32, 32))
        blue.paste((0, 0, 255, 255), (0, 0, 32, 32))
        scene = voxels.Scene(np.ones((1, 1, 1), int), [({**dict.fromkeys(voxels.NAMES, red), "up": blue}, ())])
        above, south = scene.look((0.5, 3, 0.5), (0.5, 0, 0.5), (9, 9)), scene.look((0.5, 0.5, 4), (0.5, 0.5, 0), (9, 9))
        self.assertEqual(above.getpixel((4, 4))[:3], (0, 0, 255))
        self.assertEqual(south.getpixel((4, 4))[:3], tuple(voxels.encoded(np.array([0.8, 0, 0]))))

    def test_a_cover_is_tinted_and_what_is_under_it_is_not(self):
        over = face(np.full((32, 32), 255))
        over.paste((0, 0, 0, 0), (0, 16, 32, 32))
        worn = voxels.worn(face(np.full((32, 32), 255)), None, over, "#00ff00")
        self.assertEqual((worn.getpixel((3, 3))[:3], worn.getpixel((3, 20))[:3]), ((0, 255, 0), (255, 255, 255)))


class Kept(unittest.TestCase):
    def test_reviews_of_before_are_read_and_those_of_later_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "reviews.json"
            self.assertEqual(reviews.load(path), {})
            old = {"bow": {"picture": "00", "notes": "what was seen"}}
            path.write_text(json.dumps(old))
            self.assertEqual(reviews.load(path), old)
            reviews.keep(path, old)
            self.assertEqual(reviews.load(path), old)
            path.write_text(json.dumps({"format": reviews.FORMAT + 1, "pictures": {}}))
            self.assertRaises(SystemExit, reviews.load, path)

    def test_a_round_is_another_picture_and_those_since_the_pack_are_counted(self):
        with tempfile.TemporaryDirectory() as folder:
            rounds = reviews.Rounds(folder)
            for letter in "aabba":
                rounds.add("bow", face(np.zeros((32, 32))), letter * 64)
            self.assertEqual(len(rounds.all("bow")), 3)
            self.assertEqual(len(rounds.since("bow", "b" * 64)), 1)
            self.assertEqual(len(rounds.since("bow")), 3)

    def test_several_go_in_together_with_their_own_code_or_not_at_all(self):
        names = ["oak_planks", "birch_planks"]
        held = [studio.digest(studio.held_by(studio.pictures()[name])) for name in names]
        for code in ("AAAA", "TPRN"):
            self.assertRaises(SystemExit, studio.install_all, names, code, "one two three four five six")
        self.assertEqual(held, [studio.digest(studio.held_by(studio.pictures()[name])) for name in names])

    def test_items_are_seen_together_and_never_with_a_block(self):
        import preview
        image = studio.pictures()["bow"].draw()
        one = preview.together([("bow", image, "item", [], None, [])] * 6, "AAAA")
        self.assertGreater(one.height, preview.together([("bow", image, "item", [], image, [])] * 5, "AAAA").height)
        self.assertRaises(SystemExit, studio.draw_together, ["bow", "oak_planks"])
        self.assertRaises(SystemExit, studio.draw_together, ["oak_planks", "bow"])

    def test_a_tool_has_a_shape_of_its_own_in_each_matter_and_is_held_at_one_place(self):
        from art.forge import HEADS, SHAPES
        for shape, make in SHAPES.items():
            drawn = [np.asarray(make(matter).image())[..., 3] > 0 for matter in HEADS]
            self.assertEqual(len({one.tobytes() for one in drawn}), len(HEADS), shape)
            # Its foot, which the hand holds: the lower left corner.
            feet = [np.argwhere(one[22:, :12]).mean(0) for one in drawn]
            self.assertLess(np.ptp(feet, axis=0).max(), 1.5, shape)

    def test_what_waits_for_a_block_is_not_in_the_pack(self):
        name, kept = "andesite_copper_ore", studio.reviews()
        picture = studio.pictures()[name]
        self.assertEqual(studio.state(name, picture, kept)[0], "waits")
        early = dataclasses.replace(studio.pictures()["copper_ore"], waits="no block wears it")
        self.assertEqual(studio.state("copper_ore", early, kept)[0], "technical_failed")

    def test_no_texture_moves_that_no_block_draws(self):
        folder = studio.REPO / catalogue.PACK / "assets"
        looks = "".join(path.read_text(encoding="utf-8") for path in (folder / "blocks").glob("*.ron"))
        moving = {path.stem.removesuffix("_glow") for path in (folder / "textures/blocks").glob("*.mossmeta")}
        self.assertEqual({name for name in moving if f'"{name}"' not in looks}, set())

    def test_a_state_is_worked_out(self):
        picture, name = studio.pictures()["bow"], "bow"
        kept = studio.reviews()
        self.assertEqual(studio.state(name, picture, kept)[0], "installed")
        self.assertEqual(studio.state(name, picture, {})[0], "draft")
        self.assertEqual(studio.state(name, picture, {name: {"picture": "0"}})[0], "review_required")
        self.assertEqual(studio.state("study", studio.pictures()["study_moss"], {})[0], "study")


class Workshop(unittest.TestCase):
    def test_a_side_of_a_piston_is_turned_and_its_light_is_not(self):
        from art.machines import PICTURES, TURNS
        sides = {way: np.asarray(PICTURES[f"piston_side{way}"].draw().convert("L"), int) for way in TURNS}
        plate = {"": (slice(0, 8), slice(None)), "_down": (slice(24, 32), slice(None)), "_left": (slice(None), slice(0, 8)), "_right": (slice(None), slice(24, 32))}
        for way, side in sides.items():
            # The shade between the plate and the body is where the front is, and the iron at the corners is lit from the upper left.
            line = {"": side[8], "_down": side[23], "_left": side[:, 8], "_right": side[:, 23]}[way]
            self.assertLess(line.mean(), side[plate[way]].mean() - 40, way)
            self.assertFalse(np.array_equal(side, np.rot90(sides[""], TURNS[way])) and TURNS[way], way)

    def test_the_plate_is_the_same_on_the_body_and_on_the_head(self):
        from art.machines import PICTURES
        body, head = (np.asarray(PICTURES[name].draw())[:7] for name in ("piston_side", "piston_arm"))
        self.assertTrue(np.array_equal(body, head))

    def test_the_wire_goes_on_from_block_to_block(self):
        from art.machines import PICTURES
        for name in ("redstone_dust_line0", "redstone_dust_line1"):
            wire = np.asarray(PICTURES[name].draw())
            self.assertTrue(np.array_equal(wire[:8], wire[24:]), name)
            self.assertTrue(wire[..., 3].any(axis=1).all(), name)

    def test_what_is_on_has_the_shape_of_what_is_off_and_more_light(self):
        from art.machines import PICTURES
        for off, on in (("redstone_lamp", "redstone_lamp_on"), ("repeater", "repeater_on"), ("comparator", "comparator_on"), ("observer_back", "observer_back_on"),
                        ("redstone_torch_off", "redstone_torch"), ("furnace_front", "furnace_front_on")):
            dark, lit = (np.asarray(PICTURES[name].draw().convert("RGBA"), int) for name in (off, on))
            self.assertGreater(lit[..., 0][lit[..., 3] > 0].mean(), dark[..., 0][dark[..., 3] > 0].mean() + 8, on)

    def test_glass_goes_on_where_it_is_said_to(self):
        from art.home import JOINED, PICTURES
        strip = np.asarray(PICTURES["glass"].draw())[..., 3] > 0
        self.assertEqual((len(JOINED), len(set(JOINED)), strip.shape), (47, 47, (47 * 32, 32)))
        for k, joined in enumerate(JOINED):
            tile = strip[32 * k:32 * k + 32]
            for side, line in (("n", tile[0]), ("s", tile[31]), ("w", tile[:, 0]), ("e", tile[:, 31])):
                self.assertEqual(line[1:-1].all(), side not in joined.split(), joined)

    def test_a_door_seen_from_behind_has_its_holes_mirrored(self):
        from art.home import PICTURES
        front, back = (np.asarray(PICTURES[name].draw())[..., 3] for name in ("oak_door_top", "oak_door_top_back"))
        self.assertTrue(np.array_equal(front[:, ::-1], back))
        self.assertTrue((front == 0).any())

    def test_books_go_on_in_the_next_block(self):
        from art.home import PICTURES
        strip = np.asarray(PICTURES["bookshelf"].draw().convert("RGB"), int)
        left, middle, right, alone = (strip[32 * k:32 * k + 32] for k in range(4))
        self.assertTrue(np.array_equal(left[:, 3:], middle[:, 3:]))
        self.assertTrue(np.array_equal(right[:, :29], middle[:, :29]))
        self.assertTrue(np.array_equal(alone[:, :29], left[:, :29]))

    def test_a_belt_goes_on_through_its_bend(self):
        from art.movers import PICTURES
        straights, bends = (np.asarray(PICTURES[name].draw().convert("RGB"), int).reshape(16, 32, 32, 3) for name in ("conveyor_belt_top", "conveyor_belt_top_bend"))
        for k, (straight, bend) in enumerate(zip(straights, bends)):
            # It comes in by the left, where the belt before it ends, and leaves by the bottom, where the next begins.
            for end, other in ((bend[::-1, 0], straight[0]), (bend[31], straight[31])):
                self.assertLess(abs(end[3:29] - other[3:29]).mean(), 30, k)
                self.assertTrue((end[2] == other[2]).all() and (end[29] == other[29]).all(), k)
            # Each picture is the one before, two pixels on, and the last leads to the first.
            self.assertTrue(np.array_equal(straight[:, 3:29], np.roll(straights[k - 1][:, 3:29], 2, 0)), k)

    def test_a_ledge_is_at_the_top_of_a_wall_of_sandstone_alone(self):
        from art.quarry import PICTURES
        for name in ("sandstone", "red_sandstone"):
            strip = np.asarray(PICTURES[name].draw().convert("RGB"), int)
            low, middle, top, alone = (strip[32 * k:32 * k + 32] for k in range(4))
            self.assertTrue(np.array_equal(low, middle) and np.array_equal(top, alone), name)
            self.assertTrue(np.array_equal(top[6:], middle[6:]), name)
            self.assertLess(top[5].mean(), top[:5].mean() - 20, name)

    def test_what_is_seen_through_says_how_much(self):
        from art.quarry import PICTURES
        self.assertEqual(set(np.unique(np.asarray(PICTURES["slime_block"].draw())[..., 3])), {180})

    def test_what_moves_comes_back_to_where_it_was(self):
        from art.sea import MOVING, PICTURES
        for name in ("water_still", "lava_still", "kelp_plant"):
            strip = np.asarray(PICTURES[name].draw().convert("RGB"), int)
            frames = strip.reshape(MOVING[name][2], 32, 32, 3)
            steps = [abs(frames[k] - frames[k - 1]).mean() for k in range(len(frames))]
            # `steps[0]` is that from the last to the first: no larger than the others.
            self.assertLess(steps[0], 1.3 * max(steps[1:]), name)

    def test_weeds_go_on_from_block_to_block(self):
        from art.sea import PICTURES
        kelp = np.asarray(PICTURES["kelp_plant"].draw())[..., 3].reshape(-1, 32, 32) > 0
        low, top = (np.asarray(PICTURES[f"tall_seagrass_{part}"].draw())[..., 3].reshape(-1, 32, 32) > 0 for part in ("bottom", "top"))
        for k in range(len(kelp)):
            self.assertGreaterEqual((kelp[k][0] & kelp[k][31]).sum(), 2, k)
            self.assertGreater((top[k][31] & low[k][0]).sum(), 0.6 * top[k][31].sum(), k)

    def test_water_is_grey_and_seen_through(self):
        from art.sea import PICTURES
        for name in ("water_still", "water_flow"):
            water = np.asarray(PICTURES[name].draw())
            self.assertTrue((water[..., 0] == water[..., 2]).all() and (water[..., 3] == 180).all(), name)

    def test_fewer_colours_keep_those_seen_most(self):
        import workshop
        pixels = np.zeros((4, 4, 4), np.uint8)
        pixels[..., 3] = 255
        pixels[0, 0, :3], pixels[3, :, :3] = 9, 200
        out = workshop.fewer(pixels, 2)
        self.assertEqual({tuple(c) for c in out.reshape(-1, 4)}, {(0, 0, 0, 255), (200, 200, 200, 255)})


class Sheets(unittest.TestCase):
    def test_the_code_changes_with_how_a_block_wears_it(self):
        from preview import code
        image = block_sheet.texture("stone")
        self.assertNotEqual(code(image, "stone", block_sheet.shown("stone")), code(image, "stone"))

    def test_a_sheet_is_made_of_a_block_of_a_face_and_of_a_thing_unknown(self):
        image = block_sheet.texture("stone")
        for name, kind in (("grass_block_top", "block"), ("furnace_front", "face"), ("never_seen", "block")):
            self.assertEqual(block_sheet.sheet(name, image, kind, []).size, (block_sheet.WIDE, block_sheet.HIGH))

    def test_every_texture_of_the_pack_has_a_matter(self):
        names = {path.stem for path in (studio.REPO / catalogue.PACK / "assets/textures/blocks").glob("*.png")}
        self.assertEqual({name for name in names if not matters.matter(name)}, set())


if __name__ == "__main__":
    unittest.main()
