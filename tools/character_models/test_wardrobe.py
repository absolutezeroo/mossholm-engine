"""The layers of the player's skin: what an eye would miss on a sheet. `python -m unittest test_wardrobe` from this folder."""
import unittest

import blocky as B
import wardrobe as W

BOXES = B.boxes()
PLACE, SIZE = B.layout(BOXES)


def pixels(kind, over=False, face=None):
    for box in BOXES:
        if box.kind == kind and box.overlay == over:
            for name in B.FACES if face is None else (face,):
                wide, high = B.fine(box.face_size(name))
                yield from (W.Pixel(box, name, i, j) for j in range(high) for i in range(wide))


class Wardrobe(unittest.TestCase):
    def test_every_layer_says_a_colour_there_is_and_a_tone_of_its_ramp(self):
        for name, (category, paint) in W.LAYERS.items():
            self.assertIn(category, B.CATEGORIES)
            said = [paint(x) for box in BOXES for over in (box.overlay,) for x in pixels(box.kind, over)]
            self.assertTrue(any(said), name)
            for channel, tone in filter(None, said):
                self.assertIn(channel, B.CODES, name)
                self.assertTrue(0 <= tone < B.RAMP_LEN, (name, channel, tone))

    def test_the_body_is_whole_with_nothing_on(self):
        for kind in {box.kind for box in BOXES}:
            self.assertTrue(all(W.body(x) for x in pixels(kind)), kind)

    def test_no_hair_falls_over_the_eyes(self):
        eyes = {(x.i, x.j) for x in pixels("head", face="north") if (W.LAYERS["face/default"][1](x) or " ")[0] in ("eyes", "eye_white")}
        self.assertGreater(len(eyes), 20)
        for name in ("hair/short", "hair/long"):
            for over in (False, True):
                hair = {(x.i, x.j) for x in pixels("head", over, "north") if W.LAYERS[name][1](x)}
                self.assertFalse(eyes & hair, (name, over, sorted(eyes & hair)))

    def test_locks_go_on_from_a_side_of_the_head_to_the_next(self):
        for cut in (W.SHORT, W.LONG):
            self.assertEqual(sum(lock[1] for lock in cut.locks), 64)
            self.assertTrue(all(lock[1] >= 3 for lock in cut.locks))

    def test_what_is_drawn_is_drawn_twice_the_same(self):
        for name, (_, paint) in W.LAYERS.items():
            self.assertEqual(B.encode(paint, BOXES, PLACE, SIZE).tobytes(), B.encode(paint, BOXES, PLACE, SIZE).tobytes(), name)


if __name__ == "__main__":
    unittest.main()
