"""Run: python3 -m unittest discover tools/creature_models"""
import sys
import unittest
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import creatures as C  # noqa: E402  (it adds the two libraries to the path)
import insects as I  # noqa: E402
import sculpt  # noqa: E402
from modelling import checks  # noqa: E402

TOUCHES = 0.06    # units between two parts that hold together


class Anywhere(dict):
    """Where a box is on the picture, when it does not matter."""

    def __missing__(self, name):
        return 0, 0


def faces(beast, carved=True):
    """{part: its quads}, where the animal stands."""
    joint, lids = {b: np.array(at, float) for b, _, at in beast.bones}, {id(lid) for lid, *_ in beast.lids}
    foot, above = {p: (b, at[1]) for b, p, at in beast.bones if b in beast.feet}, {b: p for b, p, _ in beast.bones}
    boxes = [b for b in beast.boxes if id(b) not in lids]
    kept = [b.__dict__.pop("carve", None) for b in boxes] if not carved else []
    out = {b.name: C.quads(b, Anywhere(), joint[b.bone]) for b in boxes}
    for box, carve in zip(boxes, kept):
        if carve:
            box.carve = carve
    for limb in beast.limbs:
        out[limb[0].name] = C.limb_quads(limb, Anywhere(), foot[limb[3]], above[limb[1]]) if carved else C.quads(limb[0], Anywhere(), joint[limb[1]])
    return out


def triangles(quads):
    return np.array([(q[0][0], q[0][i], q[0][i + 1]) for q in quads for i in (1, 2)], float)


def pieces(parts):
    """The parts that hold together, as sets of names."""
    parts = {name: triangles(quads) for name, quads in parts.items()}
    span = {name: (t.min((0, 1)) - TOUCHES, t.max((0, 1)) + TOUCHES) for name, t in parts.items()}
    left, out = set(parts), []
    while left:
        group, new = set(), {min(left)}
        while new:
            group, left = group | new, left - new
            new = {n for n in left if any((span[n][0] < span[m][1]).all() and (span[m][0] < span[n][1]).all() and checks.apart(parts[n], parts[m]) < TOUCHES for m in new)}
        out.append(frozenset(group))
    return set(out)


def loose(name):
    beast = BEASTS[name]
    return name, pieces(faces(beast)), pieces(faces(beast, carved=False))


BEASTS = {b.name: b for b in C.every_beast()}


class Carved(unittest.TestCase):
    def test_every_animal_has_a_family(self):
        self.assertEqual(set(BEASTS), set(sculpt.FAMILY))

    def test_every_face_keeps_its_whole_picture(self):
        """A box that is cut shows each texel it had once: none is lost, none is seen twice."""
        for name, beast in BEASTS.items():
            lids = {id(lid) for lid, *_ in beast.lids}
            for box in [b for b in beast.boxes if id(b) not in lids]:
                shown = {}
                for _, uv, face, _ in C.quads(box, Anywhere(), np.zeros(3)):
                    (u0, v0), (u1, v1) = np.min(uv, 0), np.max(uv, 0)
                    shown[face] = shown.get(face, 0) + (u1 - u0) * (v1 - v0)
                for face, area in shown.items():
                    w, h = C.face_size(box, face)
                    self.assertAlmostEqual(area, w * h, 6, f"{name} {box.name} {face}")

    def test_a_leg_shows_its_picture_from_its_top_to_its_sole(self):
        for name, beast in BEASTS.items():
            foot = {p: (b, at[1]) for b, p, at in beast.bones if b in beast.feet}
            for limb in beast.limbs:
                box = limb[0]
                haunch, box.haunch = box.haunch, None
                quads = C.limb_quads(limb, Anywhere(), foot[limb[3]], "body")
                box.haunch = haunch
                area = sum(np.ptp([u for u, _ in uv]) * np.ptp([v for _, v in uv]) for _, uv, *_ in quads)
                self.assertAlmostEqual(area, sum(np.prod(C.face_size(box, f)) for f in C.unfolded(box)), 6, f"{name} {box.name}")

    def test_a_haunch_wears_the_flank_and_nothing_else(self):
        seen = 0
        for name, beast in BEASTS.items():
            for limb in beast.limbs:
                if not limb[0].haunch:
                    continue
                seen += 1
                foot = {p: (b, at[1]) for b, p, at in beast.bones if b in beast.feet}
                place = {b.name: (1000 * k, 0) for k, b in enumerate([*beast.boxes, limb[0]])}
                flanks = {place[b.name][0]: b for b in beast.line.boxes}
                for _, uv, *_ in C.limb_quads(limb, place, foot[limb[3]], "body"):
                    at = 1000 * int(min(u for u, _ in uv) // 1000)
                    if at != place[limb[0].name][0]:
                        box = flanks[at]
                        face = "east" if limb[0].b[0] > 0 else "west"
                        (u, v), (w, h) = C.unfolded(box)[face], C.face_size(box, face)
                        self.assertTrue(all(0 <= a - at - u <= w and 0 <= b - v <= h for a, b in uv), f"{name} {limb[0].name}")
        self.assertGreater(seen, 40)

    def test_no_part_comes_off(self):
        with ProcessPoolExecutor(6) as pool:
            for name, now, was in pool.map(loose, BEASTS):
                self.assertEqual(set(), now - was, name)

    def test_left_is_as_right(self):
        alike = 0
        for name, beast in BEASTS.items():
            boxes = {(round(b.b[0], 3) + 0.0, round(b.b[1], 3) + 0.0) for b in beast.boxes}
            if any((-x1, -x0) not in boxes for x0, x1 in boxes):
                continue    # some are not alike themselves: a thorn here, a feather there
            alike += 1
            points = np.round([p for part, quads in faces(beast).items() if part.endswith(("_r", "_l")) for q in quads for p in q[0]], 2)
            right, left = ({(abs(x), y, z) for x, y, z in points if side * x > 0} for side in (1, -1))
            far = [p for p in right if np.abs(np.array(list(left)) - p).max(1).min() > 0.03]
            self.assertEqual([], far, name)
        self.assertGreater(alike, 60)

    def test_what_stands_on_the_ground_still_does(self):
        for name, beast in BEASTS.items():
            drawn = faces(beast)
            for limb in beast.limbs:
                low = min(p[1] for q in drawn[limb[0].name] for p in q[0])
                self.assertAlmostEqual(low, limb[0].b[2], 3, name)


class SmallOnes(unittest.TestCase):
    def test_every_face_keeps_its_whole_picture(self):
        for insect in I.all_insects():
            for part in insect.parts:
                for face in ("up", "down", "east", "west", "north", "south"):
                    size = I.size(part, face)
                    area = sum(np.ptp([u for u, _ in uv]) * np.ptp([v for _, v in uv]) for _, uv, *_ in C.cut(part, face, (0, 0), size, np.zeros(3)))
                    self.assertAlmostEqual(area, np.prod(size), 6, f"{insect.name} {part.name} {face}")

    def test_the_seam_of_a_back_stays_shut(self):
        for insect in I.all_insects():
            for part in insect.parts:
                if part.name.startswith(("low_", "ends_", "mid_", "top_", "cover_")):
                    nearest = [min(abs(p[0]) for p in ps) for face in ("up",) for ps, *_ in C.cut(part, face, (0, 0), I.size(part, face), np.zeros(3))]
                    self.assertLess(max(nearest), 0.01, part.name)


if __name__ == "__main__":
    unittest.main()
