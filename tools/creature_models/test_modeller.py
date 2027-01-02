"""Run: python3 -m unittest discover tools/creature_models"""
import sys
import unittest
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atelier  # noqa: E402
import creations  # noqa: E402
import creatures as C  # noqa: E402
import modeller as M  # noqa: E402
from fur import Lay  # noqa: E402
from test_sculpt import faces, pieces  # noqa: E402

HEIGHTS = (11, 40)     # those of `creations.py` are in between
PLAIN = [M.Creature(f"{like}_{tall}", like, tall) for like in M.LIKE for tall in HEIGHTS]
LADEN = [M.Creature(f"laden_{like}", like, 21, horns=M.Horns(tines=0.2), tusks=M.Tusks(), humps=(M.Hump(0.25, kind="withers"), M.Hump(0.7)), spines=M.Spines(3), mane=M.Mane(lock=0.1), beard=0.12)
         for like in M.LIKE]
# A skirt, a mane that hangs and a crown, on any build.
SKIRTED = [M.Creature(f"skirted_{like}", like, tall, coat=M.coats.Coat("#8a6242", mane="#6e482e", mane_hair=Lay(4, 1.2, 0.4, 0.15, 0, 0.2), mane_back=0.35, crown=0.2, marks=(M.coats.Skirt("#573b29"),)))
           for like, tall in (("dog", 16), ("horse", 24), ("ox", 26), ("bear", 22), ("elephant", 40))]
ALL = {one.name: one for one in [*creations.CREATIONS.values(), *PLAIN, *LADEN, *SKIRTED]}


def tried(name):
    """What is wrong with a description once it is an animal: what the sheets measure, and how many pieces it falls into."""
    creations.CREATIONS[name] = ALL[name]
    beast, _, _, wrong, _ = atelier.built(name)
    return name, wrong, len(pieces(faces(beast))), [b.name for b in beast.boxes if any(size != round(size) for size in (b.w, b.h, b.d)) and not b.name.startswith("shut")]


class Described(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with ProcessPoolExecutor(6) as pool:
            cls.seen = list(pool.map(tried, ALL))

    def test_what_is_described_is_an_animal_without_a_fault(self):
        self.assertEqual({name: wrong for name, wrong, *_ in self.seen if wrong}, {})

    def test_it_is_all_of_one_piece(self):
        self.assertEqual({name: many for name, _, many, _ in self.seen if many > 1}, {})

    def test_texels_are_square(self):
        self.assertEqual({name: boxes for name, *_, boxes in self.seen if boxes}, {})

    def test_a_skirt_hangs_over_the_legs_below_where_it_grows(self):
        *_, worn = C.build(atelier.made("mammoth"))
        legs = worn.region == "leg"
        over = legs & (worn.owner >= 0) & (worn.region[worn.owner] == "trunk") & (worn.ramp == "skirt")
        self.assertGreater(over.sum(), 50)
        self.assertTrue((worn.ramp[legs & (worn.place[:, 1] < 4)] != "skirt").all())

    def test_what_is_not_said_is_as_in_its_build(self):
        one = M.settled(M.Creature("one", "bear", neck=M.Neck(0.2)))
        self.assertEqual((one.neck, one.trunk, one.goes), (M.Neck(0.2), M.LIKE["bear"].trunk, "bear"))

    def test_a_build_that_is_not_there_is_refused(self):
        with self.assertRaisesRegex(ValueError, "there is no build 'dragon'; there are dog, cat"):
            M.modelled(M.Creature("one", "dragon"))

    def test_a_coat_names_only_what_there_is(self):
        with self.assertRaises(TypeError):
            M.modelled(M.Creature("one", coat=M.coats.Coat(others={"pale": dict(stripe="#ffffff")})))

    def test_a_body_is_shape_alone(self):
        for said in (dict(coat=M.coats.Coat()), dict(grain=M.coats.GRAINS["dog"]), dict(goes="wolf"), dict(strikes=("bite",))):
            with self.assertRaisesRegex(ValueError, "one: a body is shape alone"):
                creations.joined([M.Creature("one", **said)], {}, {})
        with self.assertRaisesRegex(ValueError, "no body is named other"):
            creations.joined([M.Creature("one")], {}, {"other": {}})

    def test_it_is_in_no_pack_by_being_described(self):
        self.assertFalse({b.name for b in C.every_beast()} & {c.name for c in creations.CREATIONS.values()})


if __name__ == "__main__":
    unittest.main()
