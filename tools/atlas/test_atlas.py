"""Run from the root with python -m unittest discover -s tools/atlas."""
from io import BytesIO
import os
import struct
import subprocess
from types import SimpleNamespace
import unittest

from atlas import Engine, MOST_MOUTHS, MOUTH, ROOT, TILE_BYTES, parse


class Requests(unittest.TestCase):
    def test_signed_world_and_unsigned_seed(self):
        self.assertEqual(parse("/map/18446744073709551615/-128/0/2"),
                         (2**64 - 1, -128, 0, 2))
        self.assertEqual(parse("/map/0/-1/19/-1"), (0, -1, 19, -1))

    def test_rejects_misaligned_tiles_and_out_of_bound_values(self):
        for part in ["1/1/1/1", "-1/0/0/1", "18446744073709551616/0/0/1",
                     "4/0/0/3", "0/0/0/-2", "0/0/0/2048", "1/16000001/0/0"]:
            with self.subTest(part=part), self.assertRaises(ValueError):
                parse("/map/" + part)

    def test_cached_reads_and_frame_boundaries(self):
        data = bytes(TILE_BYTES)
        source = BytesIO(b"3\t0\tbase:forest\n" + struct.pack("<I", len(data)) + data
                         + struct.pack("<I", 0))
        process = SimpleNamespace(stdin=BytesIO(), stdout=source)
        engine = Engine(process, [])
        for _ in range(2):
            self.assertEqual(engine.fetch(42, -64, 64, 1), data)
        self.assertEqual(engine.fetch(42, -1, 13, -1), b"")
        self.assertEqual(process.stdin.getvalue(), b"42 -64 64 1\n42 -1 13 -1\n")

    def scan(self, size):
        source = BytesIO(b"3\t0\tbase:forest\n" + struct.pack("<I", size) + bytes(size))
        return Engine(SimpleNamespace(stdin=BytesIO(), stdout=source), []).fetch(42, 0, 0, -1)

    def test_a_scan_holds_more_mouths_than_chunks(self):
        self.assertEqual(len(self.scan(40 * MOUTH.size)), 40 * MOUTH.size)

    def test_refuses_a_scan_cut_in_a_mouth_or_too_long(self):
        for size in (8, MOUTH.size + 1, (MOST_MOUTHS + 1) * MOUTH.size):
            with self.subTest(size=size), self.assertRaises(RuntimeError):
                self.scan(size)

    def test_refuses_a_truncated_frame(self):
        source = BytesIO(b"3\t0\tbase:forest\n" + struct.pack("<I", 11) + b"x")
        engine = Engine(SimpleNamespace(stdin=BytesIO(), stdout=source), [])
        with self.assertRaises(EOFError):
            engine.fetch(42, 0, 0, 0)


@unittest.skipUnless(os.getenv("ATLAS_BINARY"), "Set ATLAS_BINARY for the Rust integration test")
class Worldgen(unittest.TestCase):
    def test_neighbours_and_exact_biome(self):
        with subprocess.Popen([os.environ["ATLAS_BINARY"]], cwd=ROOT, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as worker:
            try:
                engine = Engine(worker, [])
                west = engine.fetch(42, -64, 0, 1)
                east = engine.fetch(42, 0, 0, 1)
                for row in range(66):
                    start = row * 66 * 12
                    self.assertEqual(west[start + 64 * 12:start + 66 * 12],
                                     east[start:start + 24])
                exact = engine.fetch(42, -1, 0, 0)
                self.assertEqual(exact[0], west[(66 + 64) * 12])
                entrances = engine.fetch(42, -1, 0, -1)
                found = list(MOUTH.iter_unpack(entrances))
                self.assertEqual(len({(x, z) for x, z, _, _ in found}), len(found))
                for x, z, cells, _ in found:
                    self.assertEqual(engine.fetch(42, x, z, 0)[10], 1)
                    self.assertGreater(cells, 0)
            finally:
                worker.terminate()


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
