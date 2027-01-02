"""The player's skin at 32 pixels to a block, as the blocks are: the body, the face, the hair and the clothes, each a painter of `Pixel`.

A painter says for a pixel `(channel, tone)`, `tone` a number of the channel's ramp (0 dark, 4 its own colour, 7 light), or None for what is under it. What goes round the body is
drawn on `a`, the way round a box from its east side through the front, so that a fold, a seam or a lock of hair goes on over an edge. Nothing is left to chance but what is named
by a seed: folds and locks are placed, as a tailor and a barber place them."""
import math
import random

FINE = 2  # pixels to a unit of the model


class Pixel:
    """(i, j) from the top left of a face, `r` the row from its bottom, `ci` how far from its middle column, `a` the way round, `x` the side of the body (1 its right)."""

    def __init__(self, box, face, i, j):
        self.box, self.kind, self.over, self.face = box, box.kind, box.overlay, face
        w, h = (n * FINE for n in box.face_size(face))
        self.i, self.j, self.w, self.h, self.r = i, j, w, h, h - 1 - j
        self.ci = i - w // 2 if i >= w // 2 else w // 2 - 1 - i
        self.front, self.back, self.up, self.down = (face == name for name in ("north", "south", "up", "down"))
        self.side = face in ("east", "west")
        self.level = not (self.up or self.down)
        self.x = 1 if box.b["x0"] + box.b["x1"] > 0 else -1
        # The side away from the body, of a limb.
        self.outer = face == ("east" if self.x > 0 else "west")
        wide, deep = box.w * FINE, box.d * FINE
        self.round = 2 * (wide + deep)
        self.a = {"east": 0, "north": deep, "west": deep + wide, "south": 2 * deep + wide}.get(face, 0) + i

    def edge(self):
        return self.i in (0, self.w - 1)


class Folds:
    """Folds of a cloth round a box, each (a, top row, steps): a stroke that goes down from there by runs, a step to the side between two of them: `"3r2r2"` is three pixels, one
    to the right, two, one to the right, two. Dark, and pale on the side the light comes from."""

    def __init__(self, around, *strokes):
        self.dark, self.pale = set(), set()
        for a, r, steps in strokes:
            for step in steps:
                if step.isdigit():
                    for k in range(int(step)):
                        self.dark.add((a % around, r - k))
                        self.pale.add(((a - 1) % around, r - k))
                    r -= int(step)
                else:
                    a += 1 if step == "r" else -1
        self.pale -= self.dark

    def __call__(self, x):
        at = (x.a, x.r)
        return (-1 if at in self.dark else 1 if at in self.pale else 0) if x.level else 0


# ------------------------------------------------------------------ the body
def body(x):
    """Skin over every inner box: ears, collar bones, elbows, hands with their fingers, and underwear."""
    if x.over:
        return None
    tone = 4
    if x.kind == "head":
        if x.down or x.level and x.r == 0:
            tone = 3
        if x.side and 5 <= x.r <= 9:
            # An ear, a little behind the middle; `back` counts from the face.
            back = (x.w - 1 - x.i if x.face == "east" else x.i) - 7
            ear = {9: " 55 ", 8: "5345", 7: "5324", 6: "4534", 5: " 43 "}[x.r]
            if 0 <= back < 4 and ear[back] != " ":
                return "skin", int(ear[back])
            if back == 4 and 5 <= x.r <= 8:
                return "skin", 3
        return "skin", tone
    if x.kind == "torso":
        if x.r < 4 and x.level or x.down:
            return "cloth_b", 3 if x.r == 3 and x.level else 2
        if x.front and x.r in (17, 16) and 2 <= x.ci <= 5:
            tone = 5 if x.r == 17 else 3
        if x.front and x.r == 12 and 1 <= x.ci <= 5:
            tone = 3
        if x.back and x.ci == 0 and x.r < 17:
            tone = 3
        return "skin", tone
    if x.kind == "thigh":
        if x.r >= 8 or x.up:
            return "cloth_b", 3 if x.r == 8 and x.level else 2
        return "skin", tone
    if x.kind == "lower_arm":
        if x.down:
            return "skin", 3
        if x.level and x.r <= 4:
            if x.side:
                # Four fingers side by side, folded at their middle.
                if x.r <= 2:
                    tone = 3 if x.i % 2 else 5 if x.r == 2 else 4
                elif x.r == 3:
                    tone = 5
            elif x.front:
                # The thumb, before them.
                inner = x.i if x.x < 0 else x.w - 1 - x.i
                tone = (5 if inner < 4 else 4) if x.r == 4 else 3 if inner == 4 and x.r >= 1 else 4
                if x.r == 0:
                    tone = 3
            elif x.r == 0:
                tone = 3
        elif x.back and x.r == 9:
            tone = 3  # the elbow
    if x.kind == "shin" and x.front and x.r in (10, 9) and x.ci < 2:
        tone = 5 if x.r == 10 else 3
    return "skin", tone


# ------------------------------------------------------------------ the face
# From the top row to the bottom one; the light comes from the left, in both eyes.
FACE = {
    "default": ("                ",
                "                ",
                "                ",
                "                ",
                "  bbbb    bbbb  ",
                "                ",
                " LLLLL    LLLLL ",
                " LwDPD    DPDwL ",
                "  WgPd    gPdW  ",
                "  WdPd    dPdW  ",
                "  wiid    diiw  ",
                "   sss n  sss   ",
                " cc    nn    cc ",
                "      tmmt      ",
                "       ss       ",
                "3              3"),
}
WORDS = {"b": ("hair", 2), "L": ("lash", 3), "w": ("eye_white", 2), "W": ("eye_white", 5), "D": ("eyes", 1), "d": ("eyes", 3), "i": ("eyes", 6), "P": ("lash", 0), "g": ("eye_white", 7),
         "c": ("blush", 3), "s": ("skin", 3), "n": ("skin", 3), "m": ("mouth", 4), "t": ("mouth", 2), "3": ("skin", 3)}


def face(rows):
    def paint(x):
        if x.over or x.kind != "head" or not x.front:
            return None
        return WORDS.get(rows[x.j][x.i])
    return paint


# ------------------------------------------------------------------ the legs
def buckle(x, row):
    """A belt three pixels high from `row`, its buckle a frame of metal with its tongue."""
    k = x.r - row
    if x.front and x.ci < 2:
        return ("leather", 2) if k == 1 and x.ci == 0 and x.i < x.w // 2 else ("metal", (3, 4, 6)[k])
    if x.front and x.ci == 2 or x.back and x.ci in (4, 5) or x.front and x.ci == 6:
        return "cloth_b", (2, 4, 5)[k]  # a loop of the trousers
    return "leather", (2, 4, 5)[k]


LEG = Folds(24, (3, 8, "2r3"), (10, 5, "3l2"), (21, 7, "3r2"))
KNEE = Folds(24, (9, 10, "1r1"), (13, 8, "2l1"), (2, 9, "2r1"), (19, 9, "1l2"))


def trousers(x):
    if x.over:
        return None
    if x.kind == "torso" and (x.r < 4 and x.level or x.down):
        if x.down or x.r == 0:
            return "cloth_b", 3
        return buckle(x, 1)
    if x.kind == "thigh":
        if not x.level:
            return "cloth_b", 4
        tone = 4 + LEG(x)
        if x.front:
            far = x.i if x.x > 0 else x.w - 1 - x.i  # from the outer side
            if far in (1, 2, 3) and x.r == 11 - far:
                return "cloth_b", 2  # the mouth of a pocket
            if far == 7:
                tone = 3
        if x.outer and x.i == x.w // 2:
            tone = 3
        if x.back and 2 <= x.i <= 5 and 5 <= x.r <= 9:
            # A pocket sewn on, open at its top.
            tone = 2 if x.r == 9 else 5 if x.r == 8 else 3 if x.i in (2, 5) or x.r == 5 else 4
        return "cloth_b", tone
    if x.kind == "shin" and (x.up or x.level and x.r >= 4):
        tone = 4 + (KNEE(x) if x.level else 0)
        if x.outer and x.i == x.w // 2:
            tone = 3
        return "cloth_b", tone
    return None


def boots(x):
    """Laced at the front, a cuff turned down over the top, on the box round the calf."""
    if x.kind != "shin":
        return None
    if x.over:
        if not x.level or x.r not in (6, 7):
            return None
        if x.outer and x.i in (3, 4):
            return ("accent", 5 if x.r == 7 else 3)
        return "leather", 6 if x.r == 7 else 4
    if x.down:
        return "sole", 2 if x.j in (5, 10) else 3
    if x.up or x.r >= 7:
        return None
    if x.r == 0:
        return "sole", 3
    if x.r == 1:
        return "sole", 5
    tone = 4
    if x.front:
        if x.ci == 2 and x.r >= 3:
            return "leather", 2
        if x.ci < 2 and x.r >= 3:
            return ("metal", 3) if x.r % 2 else ("leather", 3)  # laces, across the tongue
        if x.r == 2:
            tone = 5  # the cap of the toes
    if x.back:
        tone = 3 if x.ci == 0 else 4
    if x.side and x.r == 4:
        tone = 3
    if x.r == 2 and not x.front:
        tone = 3
    return "leather", tone


# ------------------------------------------------------------------ the chest
CHEST = Folds(48, (11, 9, "2r2r2"), (20, 10, "3l2l2"), (3, 9, "3r2"), (27, 8, "2l3"), (34, 11, "3r2r3"), (44, 12, "3l3l2"), (39, 7, "4"))
SLEEVE = Folds(28, (3, 8, "2r3"), (10, 7, "3l1"), (17, 8, "3r2"), (25, 7, "2l2"))


def neck(x):
    """The skin between the shoulders, seen when the head and the chest part."""
    return x.up and x.ci < 5 and 1 <= x.j < x.h - 1


def shirt(x):
    """Linen: a laced opening under the collar, a yoke on the shoulders, sleeves rolled up over the elbow."""
    if x.kind == "torso":
        if x.over:
            # A collar that stands out of it, open at the front.
            if x.back and x.r == 19 and x.ci < 6 or x.side and x.r == 19 and abs(x.i - x.w / 2 + 0.5) < 3:
                return "cloth_a", 6
            if x.front and x.r in (19, 18, 17) and x.ci == 5 - (19 - x.r) - (1 if x.r < 19 else 0) + 0:
                return "cloth_a", 6
            if x.front and x.r == 19 and x.ci in (4, 5) or x.front and x.r == 18 and x.ci in (3, 4):
                return "cloth_a", 6 if x.r == 19 else 5
            return None
        if neck(x) or x.r < 4 and x.level or x.down:
            return None
        if x.up:
            return "cloth_a", 5
        if x.front and x.r >= 13:
            open_ = {19: 3, 18: 3, 17: 2, 16: 2, 15: 1, 14: 1}.get(x.r, 0)
            if x.ci < open_:
                if x.r in (17, 15) and x.ci < 2:
                    return "leather", 4 if x.r == 17 else 3  # the lace
                return "skin", 3 if x.ci == open_ - 1 or x.r == 14 else 4
            if x.ci == open_:
                return "cloth_a", 2
            if x.ci == open_ + 1:
                return "cloth_a", 5
        tone = 4 + CHEST(x)
        if x.front and x.ci == 0 and x.r < 13 and x.r % 3 == 1:
            return "cloth_a", 2  # stitches
        if x.back and x.r == 15:
            tone = 3
        if x.back and x.r == 16:
            tone = 5
        if x.r == 4:
            tone = 3  # gathered by the belt
        return "cloth_a", tone
    if x.kind == "upper_arm":
        if x.over:
            if x.level and x.r <= 2:
                return "cloth_a", (3, 5, 6)[x.r]
            return None
        if not x.level:
            return "cloth_a", 5 if x.up else 3
        tone = 4 + SLEEVE(x)
        if x.r == 9:
            tone = 5
        if x.r == 3:
            tone = 2
        return "cloth_a", tone
    return None


SKIRT = Folds(24, (10, 11, "3l3"), (14, 9, "3"), (3, 11, "2l4"), (7, 8, "2"), (19, 11, "3r3"), (23, 9, "3"))


def tunic(x):
    """Wool: a slit at the neck in a braid, long sleeves with the same braid, belted, its skirt over the thighs."""
    if x.kind == "torso" and not x.over and not x.down:
        if neck(x):
            return None
        if x.up:
            return "cloth_a", 5
        if x.front and x.r >= 13 and x.ci < 3:
            if x.ci == 0 and x.r >= 15:
                return "skin", 3
            if x.ci == 0 or x.ci == 1 or x.r == 13:
                return "accent", 4 if x.r % 2 else 3
        if x.front and x.r == 19 and x.ci < 6 or not x.front and x.r == 19:
            return "accent", 4 if x.a % 2 else 3
        if 3 <= x.r <= 5:
            return buckle_on(x, 3)
        if x.r == 6:
            return "cloth_a", 2
        return "cloth_a", 4 + CHEST(x)
    if x.kind == "upper_arm" and not x.over:
        return "cloth_a", 4 + SLEEVE(x) if x.level else 5 if x.up else 3
    if x.kind == "lower_arm" and not x.over and (x.up or x.level and x.r >= 8):
        if x.r == 8:
            return "accent", 4 if x.a % 2 else 3
        if x.r == 9:
            return "cloth_a", 3
        return "cloth_a", 4
    if x.kind == "thigh" and x.over and x.level and x.r >= 5:
        if x.r == 5:
            return "accent", 4 if x.a % 2 else 3
        if x.r == 6:
            return "cloth_a", 3
        return "cloth_a", 4 + SKIRT(x)
    return None


def buckle_on(x, row):
    said = buckle(x, row)
    return ("leather", said[1]) if said[0] == "cloth_b" else said


# ------------------------------------------------------------------ the hair
def swept(rows, least=4):
    """`rows` of tones, each patch of less than `least` pixels given the tone it touches most."""
    high, wide = len(rows), len(rows[0])
    for _ in range(200):
        seen = set()
        for start in ((i, j) for j in range(high) for i in range(wide)):
            if start in seen:
                continue
            patch, near = [start], []
            seen.add(start)
            for i, j in patch:
                for at in ((i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)):
                    if 0 <= at[0] < wide and 0 <= at[1] < high and at not in patch:
                        if rows[at[1]][at[0]] == rows[j][i]:
                            patch.append(at)
                            seen.add(at)
                        else:
                            near.append(rows[at[1]][at[0]])
            if len(patch) < least:
                for i, j in patch:
                    rows[j][i] = max(sorted(set(near)), key=near.count)
                break
        else:
            break
    return rows


class Hair:
    """Locks that fall from a crown, a little behind the top of the head. Each has a place on the way round, a width, how low it comes and how it leans; a lock is pale along its
    left edge and dark along its right one, and all of them shine at one height."""

    def __init__(self, seed, lengths, lean=0.12, shine=11.5):
        dice, self.locks, at = random.Random(f"hair {seed}"), [], 0
        while at < 64:
            wide = min(dice.choice((3, 4, 4, 5)), 64 - at)
            if 64 - at - wide in (1, 2):
                wide = 64 - at
            # Where its tip is seen: it has leant on the way.
            low = lengths((at + wide / 2 - lean * 5) % 64) + dice.choice((-1, 0, 0, 1))
            self.locks.append((at, wide, low, dice.choice((-2, -1, 0, 1)), dice.choice((0, 0, 1))))
            at += wide
        self.lean, self.shine = lean, shine
        self.top = swept([[self._crown(i, j) for i in range(16)] for j in range(16)])

    def at(self, around):
        around %= 64
        return next(lock for lock in self.locks if lock[0] <= around < lock[0] + lock[1])

    def fallen(self, x):
        """(the lock here, how far across it from 0 to 1, how far this is above its tip); None past its tip."""
        slip = self.lean * (15 - x.r)
        place = (x.a + 0.5 + slip) % 64
        start, wide, low, up, _ = lock = self.at(place)
        across, above = (place - start) / wide, x.r - low
        # A tip: each row nearer the end, a pixel less, from the side it leans from.
        if above < 0 or above < 2 and across * wide > wide - (2 - above) * 1.2:
            return None
        return lock, across, above

    def _crown(self, i, j):
        # From the crown, each pixel to the lock its way out leads to.
        dx, dy = i + 0.5 - 8, j + 0.5 - 10
        way = math.atan2(dy, dx)
        reach = max(abs(dx) / 8, dy / 6 if dy > 0 else -dy / 10, 1e-6)
        # Where that way leaves the top, on the way round the head.
        ex, ey = dx / reach + 8, dy / reach + 10
        if ey <= 0.01:
            around = 16 + (16 - ex)
        elif ey >= 15.99:
            around = 48 + ex
        elif ex >= 15.99:
            around = 16 - ey
        else:
            around = 32 + ey
        start, wide, _, up, _ = self.at(around)
        across = (around % 64 - start) / wide
        near = math.hypot(dx, dy)
        tone = 5 if across < 0.34 else 3 if across > 0.74 else 4
        if near < 2:
            return 3
        return tone

    def tone(self, x):
        if x.up:
            return self.top[x.j][x.i]
        said = self.fallen(x)
        if said is None:
            return None
        (start, wide, low, up, _), across, above = said
        tone = 5 if across < 0.3 else 3 if across > 0.72 else 4
        shine = self.shine + up
        if shine - 1 <= x.r <= shine + 1 and across <= 0.72:
            tone += 1
        if above < 2:
            tone -= 1
        return tone


def _short(a):
    """How low hair comes at `a`, in rows above the chin: the right side, the brow, the left side, the nape."""
    if 15.5 <= a < 32.5:
        mid = a - 24
        return 13 if -1 < mid < 2.5 else 12 if abs(mid) < 6 else 8
    if a < 48:
        back = 16 - a if a < 16 else a - 32  # from the face
        return 5 if back < 3.5 else 10 if back < 11 else 3
    return 2


def _long(a):
    """A parting before the middle, a lock down each cheek, the ears seen, and the rest down the back."""
    if 15.5 <= a < 32.5:
        mid = a - 23
        return 14 if abs(mid) < 1.5 else 12 if abs(mid) < 6 else 5
    if a < 48:
        back = 16 - a if a < 16 else a - 32
        return 0 if back < 4 else 8 if back < 10 else -4
    return -4


SHORT, LONG = Hair(3, _short), Hair(8, _long, 0.08)


def hair(cut, long=False):
    def paint(x):
        if x.kind == "head" and x.over:
            if x.down or x.front and x.r < 11 and x.ci < 6:
                return None  # never over the eyes
            tone = cut.tone(x)
            return None if tone is None else ("hair", tone)
        if x.kind == "head":
            if x.up:
                return "hair", 3
            said = x.level and cut.fallen(x)
            return ("hair", 2) if said and said[2] >= 1 and not (x.front and x.r < 12 and x.ci < 6) else None
        if long and x.kind == "torso" and x.over and x.back and x.r >= 11:
            # What falls on the back goes on with the locks of the nape.
            start, wide, *_ , more = cut.at(48 + x.i + 0.5)
            across = (x.i + 0.5 - (start - 48)) / wide
            low = 12 + more + (start // 3) % 3
            if x.r < low or x.r < low + 2 and across > 0.6:
                return None
            return "hair", (5 if across < 0.3 else 3 if across > 0.72 else 4) - (1 if x.r < low + 2 else 0)
        return None
    return paint


LAYERS = {
    "base/default": ("base", body), "face/default": ("face", face(FACE["default"])), "legs/trousers": ("legs", trousers), "feet/boots": ("feet", boots),
    "torso/shirt": ("torso", shirt), "torso/tunic": ("torso", tunic), "hair/short": ("hair", hair(SHORT)), "hair/long": ("hair", hair(LONG, True)),
}
