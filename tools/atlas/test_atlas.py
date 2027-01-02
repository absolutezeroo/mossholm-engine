"""Run from the root with python -m unittest discover -s tools/atlas."""
from io import BytesIO
import os
from pathlib import Path
import struct
import subprocess
from types import SimpleNamespace
import unittest

from atlas import (COST, CUT_CELLS, Engine, FORMAT, LIVES, MOST_CUT, MOST_FINDS, MOST_MOUTHS, MOUTH,
                   PLACE, REACH, ROOT, SPOT_BYTES, TILE_BYTES, parse, workers)

HELLO = (f"{FORMAT}\t3\t0\t-512\t512\tbase:forest,base:sea\tbase:chalk\tbase:tin,base:lead\t"
         "base:elder|1|1024|1,base:bat|0|0|2\n").encode()


def saying(*answers):
    """An engine whose worker says these, each in its frame."""
    source = HELLO + b"".join(struct.pack("<I", len(answer)) + answer for answer in answers)
    return Engine(SimpleNamespace(stdin=BytesIO(), stdout=BytesIO(source)), [])


class Requests(unittest.TestCase):
    def test_signed_world_and_unsigned_seed(self):
        self.assertEqual(parse("/map/0/tile/18446744073709551615/-128/0/2"),
                         (0, ("tile", 2**64 - 1, -128, 0, 2)))
        self.assertEqual(parse("/map/1/mouths/0/-1/19"), (1, ("mouths", 0, -1, 19)))
        self.assertEqual(parse("/map/0/cut/7/-1/-512/19/1"), (0, ("cut", 7, -1, -512, 19, 1)))
        self.assertEqual(parse("/map/0/sheds/7"), (0, ("sheds", 7)))
        self.assertEqual(parse("/map/1/finds/7"), (1, ("finds", 7)))
        self.assertEqual(parse("/map/0/lives/7/12"), (0, ("lives", 7, 12)))

    def test_rejects_what_the_worker_would_stop_on(self):
        for part in ["tile/1/1/1/1", "tile/-1/0/0/1", "tile/18446744073709551616/0/0/1",
                     "tile/4/0/0/3", "tile/0/0/0/0", "tile/0/0/0/2048", "spot/1/16000001/0",
                     "spot/1/0", "spot/1/0/0/0", "spot/1/0/1_0", "spot/1/0/ 1", "spot/1/0/\u0661",
                     "cut/1/0/0/0/2", "region/1/0/0%0A", "sheds/1/0",
                     "finds/1/0", "lives/1", "lives/1/-1", "other/1/0/0", "spot", ""]:
            with self.subTest(part=part), self.assertRaises(ValueError):
                parse("/map/0/" + part)
        for path in ("/map/2/spot/1/0/0", "/map/-1/spot/1/0/0", "/map/spot/1/0/0"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                parse(path)

    def test_cached_reads_and_frame_boundaries(self):
        data = bytes(TILE_BYTES)
        engine = saying(data, b"")
        for _ in range(2):
            self.assertEqual(engine.fetch("tile", 42, -64, 64, 1), data)
        self.assertEqual(engine.fetch("mouths", 42, -1, 13), b"")
        self.assertEqual(engine.process.stdin.getvalue(), b"tile 42 -64 64 1\nmouths 42 -1 13\n")

    def test_a_scan_holds_more_mouths_than_chunks(self):
        data = bytes(40 * MOUTH.size)
        self.assertEqual(saying(data).fetch("mouths", 42, 0, 0), data)

    def test_refuses_an_answer_of_another_size(self):
        for kind, size in [("mouths", 8), ("mouths", (MOST_MOUTHS + 1) * MOUTH.size),
                           ("cut", CUT_CELLS), ("cut", MOST_CUT + 1), ("spot", SPOT_BYTES - 1),
                           ("region", COST.size), ("sheds", 4), ("sheds", 9), ("tile", 0),
                           ("finds", MOST_FINDS + 1), ("lives", LIVES.size - 1)]:
            with self.subTest(kind=kind, size=size), self.assertRaises(RuntimeError):
                saying(bytes(size)).fetch(kind, 42, 0, 0)

    def test_a_region_says_each_ore_by_layer(self):
        data = bytes(COST.size + 2 * 32 * 4)
        self.assertEqual(saying(data).ask("region", 42, 0, 0), data)

    def test_creatures_that_are_not_there_are_not_asked_for(self):
        engine = saying()
        self.assertTrue(engine.has("lives", 42, 1))
        self.assertFalse(engine.has("lives", 42, 2))

    def test_the_places_of_creatures_are_whole(self):
        answer = LIVES.pack(0, 2) + b"\0\1" + PLACE.pack(-5, 7)
        self.assertEqual(saying(answer).fetch("lives", 42, 0), answer)
        with self.assertRaises(RuntimeError):
            saying(answer[:-1]).fetch("lives", 42, 0)

    def test_refuses_a_truncated_frame(self):
        source = BytesIO(HELLO + struct.pack("<I", SPOT_BYTES) + b"x")
        engine = Engine(SimpleNamespace(stdin=BytesIO(), stdout=source), [])
        with self.assertRaises(EOFError):
            engine.fetch("spot", 42, 0, 0)

    def test_refuses_a_worker_of_another_version(self):
        for line in (b"3\t0\tbase:forest\n", b""):
            with self.subTest(line=line), self.assertRaises(RuntimeError):
                Engine(SimpleNamespace(stdin=BytesIO(), stdout=BytesIO(line)), [])

    def test_a_world_without_provinces(self):
        line = f"{FORMAT}\t3\t0\t-512\t512\tbase:forest\t\t\t\n".encode()
        engine = Engine(SimpleNamespace(stdin=BytesIO(), stdout=BytesIO(line)), [])
        self.assertEqual([engine.meta[of] for of in ("provinces", "ores", "creatures")], [[], [], []])

    def test_the_creatures_say_how_many_share_a_region(self):
        self.assertEqual(saying().meta["creatures"],
                         [dict(name="base:elder", most=1, region=1024, least=1), dict(name="base:bat", most=0, region=0, least=2)])


class Lands(unittest.TestCase):
    """What is run for each way to compare, nothing being built."""

    def asked(self, **given):
        args = dict(binary=Path("a"), against=None, against_binary=None, packs=["p"])
        return workers(SimpleNamespace(**{**args, **given}), "nowhere")

    def test_alone(self):
        self.assertEqual(self.asked(), [("This land", [Path("a"), "p"], ROOT)])

    def test_other_settings_run_in_the_same_worker(self):
        _, (name, command, cwd) = self.asked(against=Path("trial.ron"))
        self.assertEqual((name, cwd), ("trial.ron", ROOT))
        self.assertEqual(command, [Path("a"), "--worldgen", Path("trial.ron"), "p"])

    def test_another_checkout_reads_its_own_content(self):
        _, other = self.asked(against=ROOT / "tools", against_binary=Path("b"))
        self.assertEqual(other, ("tools", [Path("b"), "p"], ROOT / "tools"))

    def test_another_worker_on_the_same_content(self):
        _, other = self.asked(against_binary=Path("b"))
        self.assertEqual(other, ("b", [Path("b"), "p"], ROOT))


def cells(data):
    """The names of a cut's cells, row by row."""
    count, = struct.unpack_from("<H", data)
    at, names = 2, []
    for _ in range(count):
        size, = struct.unpack_from("<H", data, at + 3)
        names.append(data[at + 5:at + 5 + size].decode())
        at += 5 + size
    return [names[i] for i, in struct.iter_unpack("<H", data[at:])]


@unittest.skipUnless(os.getenv("ATLAS_BINARY"), "Set ATLAS_BINARY for the Rust integration test")
class Worldgen(unittest.TestCase):
    def setUp(self):
        worker = subprocess.Popen([os.environ["ATLAS_BINARY"]], cwd=ROOT, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE)
        self.addCleanup(worker.__exit__, None, None, None)
        self.addCleanup(worker.terminate)
        self.engine = Engine(worker, [])

    def test_neighbours_and_exact_biome(self):
        west = self.engine.fetch("tile", 42, -64, 0, 1)
        east = self.engine.fetch("tile", 42, 0, 0, 1)
        row, cell = 66 * 13, 13
        for start in range(0, 66 * row, row):
            self.assertEqual(west[start + 64 * cell:start + row], east[start:start + 2 * cell])
        exact = self.engine.fetch("spot", 42, -1, 0)
        sample = west[row + 64 * cell:][:cell]
        self.assertEqual((exact[0], exact[11]), (sample[0], sample[12]))
        provinces = self.engine.meta["provinces"]
        self.assertTrue(exact[11] < len(provinces) or exact[11] == 255)

    def test_a_mouth_is_open(self):
        found = list(MOUTH.iter_unpack(self.engine.fetch("mouths", 42, -1, 0)))
        self.assertEqual(len({(x, z) for x, z, _, _ in found}), len(found))
        for x, z, count, _ in found:
            self.assertEqual(self.engine.fetch("spot", 42, x, z)[10], 1)
            self.assertGreater(count, 0)

    def test_the_two_planes_of_a_cut_meet(self):
        for x, y, z in [(5, 40, -7), (-33, -200, 12)]:
            along_x = cells(self.engine.fetch("cut", 42, x, y, z, 0))
            along_z = cells(self.engine.fetch("cut", 42, x, y, z, 1))
            self.assertEqual((len(along_x), len(along_z)), (1024, 1024))
            self.assertEqual(along_x[x % 32::32], along_z[z % 32::32])

    def test_a_region_is_the_same_twice(self):
        first, again = (self.engine.ask("region", 42, 10, -300) for _ in range(2))
        self.assertEqual(first[4:], again[4:])
        self.assertGreater(COST.unpack_from(first)[1], 0)
        self.assertGreater(sum(struct.unpack(f"<{len(first) // 4 - 6}I", first[COST.size:])), 0)

    def test_the_watersheds_hold_the_watercourses(self):
        data = self.engine.fetch("sheds", 42)
        grid, count = struct.unpack_from("<2I", data)
        side = 65536 // grid
        self.assertEqual(count, side * side)
        nodes = struct.unpack_from(f"<{count}I", data, 8)
        self.assertGreater(len(set(nodes)), 2)
        # The two ends of a piece drain to one place, but for the last one, which ends in the sea.
        node = lambda x, z: nodes[(z + 32768) // grid * side + (x + 32768) // grid]
        for x, z, to_x, to_z, width in REACH.iter_unpack(data[8 + 4 * count:]):
            self.assertIn(node(to_x, to_z), (node(x, z), 2**32 - 1))
            self.assertGreater(width, 0)

    def test_what_is_rare_is_where_it_says(self):
        lines = [line.split("\t") for line in self.engine.fetch("finds", 42).decode().splitlines()]
        self.assertTrue(all(len(line) == 4 for line in lines))
        ground = lambda line: struct.unpack_from("<i", self.engine.fetch("spot", 42, *map(int, line[2:])), 2)[0]
        high, deep = (next(line for line in lines if line[0] == sought)
                      for sought in ("Highest land", "Deepest sea"))
        self.assertGreater(ground(high), self.engine.meta["sea"])
        self.assertLess(ground(deep), self.engine.meta["sea"])

    def test_creatures_come_to_their_own_biomes(self):
        given = 0
        for which, creature in enumerate(self.engine.meta["creatures"]):
            data = self.engine.fetch("lives", 42, which)
            known, count = LIVES.unpack_from(data)
            home = data[LIVES.size:LIVES.size + count]
            places = list(PLACE.iter_unpack(data[LIVES.size + count:]))
            with self.subTest(creature=creature["name"]):
                self.assertTrue(known == 0 or not places)
                # One at most for each piece of land.
                self.assertEqual(len({(x // 64, z // 64) for x, z in places}), len(places))
                for x, z in places[:5]:
                    self.assertIn(self.engine.fetch("spot", 42, x, z)[0], home)
            given += len(places)
        self.assertGreater(given, 0)


class Clairiere(unittest.TestCase):
    def test_every_theme_url_is_allowlisted(self):
        import re
        import atlas

        source = "\n".join((atlas.HERE / name).read_text(encoding="utf-8")
                           for name in ("index.html", "atlas.css"))
        routes = set(re.findall(r'"/gui/[^"]+"', source))
        self.assertEqual({route.strip('"') for route in routes},
                         set(atlas.pack_assets(atlas.GUI, atlas.FONT)))
        for key in ("mh_soft", "mh_action"):
            for state in ("", "_hover", "_pressed", "_disabled"):
                self.assertIn(f"/gui/{key}{state}.png", atlas.ASSETS)
        self.assertNotIn("/gui/../atlas.py", atlas.ASSETS)
